use crate::fragments;
use crate::modules::block::{expect_statement_terminator, Block};
use crate::modules::expression::expr::{Expr, ExprType};
use crate::modules::prelude::*;
use crate::modules::statement::comment::Comment;
use crate::utils::cc_flags::{get_ccflag_name, CCFlags};
use amber_meta::AutoKeyword;
use heraclitus_compiler::prelude::*;

use std::collections::HashMap;
use crate::modules::expression::BoolAnalysis;

#[derive(Debug, Clone)]
struct IfChainBranch {
    comments: Vec<Comment>,
    cond: Expr,
    cfa: BoolAnalysis,
    block: Block,
}

impl IfChainBranch {
    pub fn new(comments: Vec<Comment>, cond: Expr, block: Block) -> Self {
        IfChainBranch { comments, cond, cfa: BoolAnalysis::default(), block }
    }

    pub fn with_cfa(mut self, cfa: BoolAnalysis) -> Self {
        self.cfa = cfa;
        self
    }
}

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "if"]
#[kind = "stmt"]
pub struct IfChain {
    cond_blocks: Vec<IfChainBranch>,
    false_block: Option<IfChainBranch>,
}

crate::impl_documentation_noop!(IfChain);

impl IfChain {
    pub fn flow(&self) -> Flow {
        let mut flow = Flow::empty();
        for branch in &self.cond_blocks {
            if branch.cfa.known_value == Some(false) {
                continue;
            }
            flow |= branch.block.flow();
            if branch.cfa.known_value == Some(true) {
                return flow;
            }
        }
        flow | self.false_block.as_ref().map_or(Flow::NEXT, |b| b.block.flow())
    }

    fn warn_dead_code(meta: &mut ParserMetadata, pos: PositionInfo, reason: &str) {
        if meta.context.cc_flags.contains(CCFlags::ALLOW_DEAD_CODE) {
            return;
        }
        let flag_name = get_ccflag_name(CCFlags::ALLOW_DEAD_CODE);
        let message = Message::new_warn_at_position(meta, pos)
            .message(reason)
            .comment(format!(
                "To suppress this warning, use '{flag_name}' compiler flag"
            ));
        meta.add_message(message);
    }
}

impl SyntaxModule<ParserMetadata> for IfChain {
    syntax_name!("If Condition");

    fn new() -> Self {
        IfChain {
            cond_blocks: vec![],
            false_block: None,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        token(meta, "if")?;
        // Parse true block
        token(meta, "{")?;
        loop {
            let mut comments = vec![];
            let mut cond = Expr::new();
            let mut block = Block::new().with_needs_noop().with_condition();

            // Handle new lines
            if token_by(meta, |token| token.starts_with('\n')).is_ok() {
                continue;
            }

            // Handle comments
            loop {
                if meta
                    .get_current_token()
                    .is_some_and(|t| t.word.starts_with("//"))
                {
                    let mut comment = Comment::new();
                    syntax(meta, &mut comment)?;
                    comments.push(comment);

                    let _ = token_by(meta, |t| t.starts_with('\n'));
                } else {
                    break;
                }
            }

            // Handle else keyword
            if token(meta, "else").is_ok() {
                let mut else_block = Block::new().with_needs_noop().with_condition();
                syntax(meta, &mut else_block)?;
                self.false_block = Some(IfChainBranch::new(comments, cond, else_block));
                if token(meta, "}").is_err() {
                    error!(
                        meta,
                        meta.get_current_token(),
                        "Expected `else` condition to be the last in the if chain"
                    )?;
                }
                return Ok(());
            }
            // Handle end of the if chain
            if token(meta, "}").is_ok() {
                return Ok(());
            }
            syntax(meta, &mut cond)?;
            syntax(meta, &mut block)?;
            expect_statement_terminator(meta, true)?;

            self.cond_blocks.push(IfChainBranch::new(comments, cond, block));
        }
    }
}

impl TypeCheckModule for IfChain {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        let old_chain = std::mem::take(&mut self.cond_blocks);
        let mut new_chain = Vec::new();
        let mut chain_deadcode = false;
        // Used for warning about unreachable conditions
        let mut first_true_pos: Option<PositionInfo> = None;
        let mut first_true_depends_on_target = false;
        let mut accumulated_neg_facts = HashMap::new();

        for mut branch in old_chain {
            for comment in branch.comments.iter_mut() {
                comment.typecheck(meta)?;
            }
            // Typecheck condition with accumulated negative facts
            meta.with_narrowed_scope(accumulated_neg_facts.clone(), |meta| branch.cond.typecheck(meta))?;
            let pos = branch.cond.get_position();

            if chain_deadcode {
                if !first_true_depends_on_target {
                    Self::warn_dead_code(
                        meta,
                        pos,
                        "Condition is unreachable, previous condition is always true",
                    );
                }
                continue;
            }

            let cfa = branch.cond.analyze_control_flow();
            match cfa.known_value {
                Some(true) => {
                    let (facts, _) = branch.cond.extract_facts();
                    // Merge accumulated negative facts with current positive facts for the block
                    let mut block_facts = accumulated_neg_facts.clone();
                    block_facts.extend(facts);

                    meta.with_narrowed_scope(block_facts, |meta| branch.block.typecheck(meta))?;
                    new_chain.push(branch.with_cfa(cfa));
                    chain_deadcode = true;
                    first_true_pos = Some(pos);
                    first_true_depends_on_target = cfa.depends_on_target;
                }
                Some(false) => {
                    if !cfa.depends_on_target {
                        Self::warn_dead_code(
                            meta,
                            pos,
                            "Condition is always false, block will never execute",
                        );
                    }
                    if cfa.has_side_effects {
                        // Keep the condition in its original position, but discard the dead body.
                        branch.block = Block::new().with_needs_noop().with_condition();
                        new_chain.push(branch.with_cfa(cfa));
                    }
                }
                None => {
                    let (facts, neg_facts) = branch.cond.extract_facts();
                    // Merge accumulated negative facts with current positive facts for the block
                    let mut block_facts = accumulated_neg_facts.clone();
                    block_facts.extend(facts);

                    meta.with_narrowed_scope(block_facts, |meta| branch.block.typecheck(meta))?;
                    // Add current negative facts to the accumulated set for next branches
                    accumulated_neg_facts.extend(neg_facts);

                    new_chain.push(branch.with_cfa(cfa));
                }
            }
        }

        self.cond_blocks = new_chain;

        if chain_deadcode {
            if self.false_block.is_some() && !first_true_depends_on_target {
                if let Some(pos) = first_true_pos {
                    Self::warn_dead_code(
                        meta,
                        pos,
                        "Condition is always true, 'else' block will never execute",
                    );
                }
            }
            self.false_block = None;
        } else if let Some(branch) = &mut self.false_block {
            for comment in &mut branch.comments {
                comment.typecheck(meta)?;
            }
            meta.with_narrowed_scope(accumulated_neg_facts, |meta| branch.block.typecheck(meta))?;
        }

        Ok(())
    }
}

impl TranslateModule for IfChain {
  fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
      if self.cond_blocks.is_empty() {
          if let Some(false_branch) = &self.false_block {
              return false_branch.block.translate(meta);
          }
          return FragmentKind::Empty;
      }

      // In case of when only the first condition is true, we can just leave the truth block without any condition
      if let Some(first_branch) = self.cond_blocks.first() {
          let cfa = first_branch.cfa;
          if cfa.known_value == Some(true) && !cfa.has_side_effects {
              return first_branch.block.translate(meta);
          }
      }

      let mut result = vec![];
      // Statements and conditions that wait for the nested chain in their `else` block
      let mut outer = vec![];
      let mut is_first = true;
      let mut has_else = false;
      for branch in self.cond_blocks.iter() {
          // If a non-first branch is always true then it's an `else` clause
          if !is_first && branch.cfa.known_value == Some(true) && !branch.cfa.has_side_effects {
              result.push(fragments!("else"));
              result.push(branch.block.translate(meta));
              has_else = true;
              break;
          }

          let comments: Vec<_> = branch.comments.iter().map(|comment| comment.translate(meta)).collect();
          let is_text = branch.cond.value.as_ref().is_some_and(ExprType::is_text_literal);
          let (stmts, condition) = meta.capture_stmt_queue(|meta| branch.cond.translate(meta));
          let condition = condition.with_quotes(is_text).with_condition(true);

          if is_first {
              meta.stmt_queue.extend(stmts);
              result.extend(comments);
              result.push(fragments!("if ", condition, "; then"));
              is_first = false;
          } else if stmts.is_empty() {
              result.extend(comments);
              result.push(fragments!("elif ", condition, "; then"));
          } else {
              // `elif` can't hold the statements that this condition needs. Run them
              // in a nested `else` so that they are skipped when an earlier branch matches.
              result.push(fragments!("else"));
              outer.push(std::mem::take(&mut result));
              result.extend(comments);
              result.extend(stmts);
              result.push(fragments!("if ", condition, "; then"));
          }
          result.push(branch.block.translate(meta));
      }
      if let Some(false_branch) = self.false_block.as_ref().filter(|_| !has_else) {
          for comment in &false_branch.comments {
              result.push(comment.translate(meta));
          }
          result.push(fragments!("else"));
          result.push(false_branch.block.translate(meta));
      }
      result.push(fragments!("fi"));
      while let Some(mut chain) = outer.pop() {
          chain.push(BlockFragment::new(result, true).to_frag());
          chain.push(fragments!("fi"));
          result = chain;
      }
      BlockFragment::new(result, false).to_frag()
  }
}

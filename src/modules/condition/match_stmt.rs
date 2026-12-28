use crate::{fragments, raw_fragment};
use crate::modules::block::{expect_statement_terminator, Block};
use crate::modules::expression::expr::Expr;
use crate::modules::prelude::*;
use crate::modules::statement::comment::Comment;
use crate::modules::types::{Type, Typed};
use amber_meta::AutoKeyword;
use heraclitus_compiler::prelude::*;
use itertools::Itertools;

#[derive(Debug, Clone)]
struct MatchBranch {
    comments: Vec<Comment>,
    // Empty for the `else` branch
    patterns: Vec<Expr>,
    block: Block,
}

/// Runs the first branch with a pattern equal to the value. Compiles to `case`.
#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "match"]
#[kind = "stmt"]
pub struct Match {
    value: Expr,
    branches: Vec<MatchBranch>,
    trailing_comments: Vec<Comment>,
}

crate::impl_documentation_noop!(Match);

impl Match {
    fn has_else(&self) -> bool {
        self.branches.last().is_some_and(|branch| branch.patterns.is_empty())
    }

    pub fn flow(&self) -> Flow {
        let fallthrough = if self.has_else() { Flow::empty() } else { Flow::NEXT };
        self.branches
            .iter()
            .fold(fallthrough, |flow, branch| flow | branch.block.flow())
    }

    /// Parses the comments before the next branch or the closing brace
    fn parse_comments(meta: &mut ParserMetadata) -> Result<Vec<Comment>, Failure> {
        let mut comments = vec![];
        while let Some(tok) = meta.get_current_token() {
            if tok.word.starts_with("//") {
                let mut comment = Comment::new();
                syntax(meta, &mut comment)?;
                comments.push(comment);
            } else if token_by(meta, |word| word.starts_with('\n')).is_err() {
                break;
            }
        }
        Ok(comments)
    }

    fn typecheck_pattern(pattern: &mut Expr, kind: &Type, meta: &mut ParserMetadata) -> SyntaxResult {
        pattern.typecheck(meta)?;
        let pos = pattern.get_position();
        let pattern_kind = pattern.get_type();
        if pattern_kind != *kind {
            return error_pos!(meta, pos, format!("Expected a pattern of type '{kind}', got '{pattern_kind}'"));
        }
        // Code that a pattern needs would run before `case`, even if an earlier branch matches
        let is_simple = pattern.get_integer_value().is_some()
            || !pattern.analyze_control_flow().has_side_effects;
        if !is_simple {
            return error_pos!(meta, pos => {
                message: "Match patterns can only be literals or variables",
                comment: "Store the result in a variable and use it as the pattern"
            });
        }
        Ok(())
    }

    /// Translates the matched value or a pattern. `case` compares characters, so an integer is
    /// calculated first, because `-0` and `007` are the numbers `0` and `7`.
    fn translate_operand(expr: &Expr, meta: &mut TranslateMetadata) -> FragmentKind {
        if expr.get_type() != Type::Int {
            return expr.translate(meta).with_quotes(true);
        }
        match expr.get_integer_value() {
            Some(value) => raw_fragment!("{value}"),
            None => {
                let value = expr.translate(meta);
                ArithmeticFragment::new(raw_fragment!("0"), ArithOp::Add, value).to_frag()
            }
        }
    }
}

impl SyntaxModule<ParserMetadata> for Match {
    syntax_name!("Match");

    fn new() -> Self {
        Match {
            value: Expr::new(),
            branches: vec![],
            trailing_comments: vec![],
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        token(meta, "match")?;
        syntax(meta, &mut self.value)?;
        token(meta, "{")?;
        loop {
            let comments = Self::parse_comments(meta)?;

            if token(meta, "}").is_ok() {
                self.trailing_comments = comments;
                return Ok(());
            }

            let mut block = Block::new().with_needs_noop().with_condition();
            let mut patterns = vec![];
            let is_else = token(meta, "else").is_ok();
            if !is_else {
                loop {
                    let mut pattern = Expr::new();
                    syntax(meta, &mut pattern)?;
                    patterns.push(pattern);
                    if token(meta, ",").is_err() {
                        break;
                    }
                }
            }
            syntax(meta, &mut block)?;
            self.branches.push(MatchBranch { comments, patterns, block });

            if is_else {
                self.trailing_comments = Self::parse_comments(meta)?;
                if token(meta, "}").is_err() {
                    return error!(
                        meta,
                        meta.get_current_token(),
                        "Expected `else` to be the last branch of the match"
                    );
                }
                return Ok(());
            }
            expect_statement_terminator(meta, true)?;
        }
    }
}

impl TypeCheckModule for Match {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.value.typecheck(meta)?;
        let kind = self.value.get_type();
        // `case` compares characters, so `1.0` and `1` would be different numbers
        if !matches!(kind, Type::Text | Type::Int | Type::Bool) {
            let pos = self.value.get_position();
            return error_pos!(meta, pos, format!("Cannot match a value of type '{kind}', expected 'Text', 'Int' or 'Bool'"));
        }
        for branch in &mut self.branches {
            for comment in &mut branch.comments {
                comment.typecheck(meta)?;
            }
            for pattern in &mut branch.patterns {
                Self::typecheck_pattern(pattern, &kind, meta)?;
            }
            branch.block.typecheck(meta)?;
        }
        Ok(())
    }
}

impl TranslateModule for Match {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let value = Self::translate_operand(&self.value, meta);
        let mut branches = vec![];
        for branch in &self.branches {
            branches.extend(branch.comments.iter().map(|comment| comment.translate(meta)));
            let patterns = if branch.patterns.is_empty() {
                fragments!("*")
            } else {
                // Quotes keep `*`, `?` and `[` in a pattern from matching other texts
                let patterns = branch
                    .patterns
                    .iter()
                    .map(|pattern| Self::translate_operand(pattern, meta));
                ListFragment::new(Itertools::intersperse(patterns, fragments!(" | ")).collect()).to_frag()
            };
            // Bash 3.2 can't parse a pattern without the opening parenthesis inside of `$()`
            branches.push(fragments!("(", patterns, ")"));
            branches.push(branch.block.translate(meta));
            branches.push(BlockFragment::new(vec![fragments!(";;")], true).to_frag());
        }
        branches.extend(self.trailing_comments.iter().map(|comment| comment.translate(meta)));
        let branches = BlockFragment::new(branches, true).to_frag();
        BlockFragment::new(vec![fragments!("case ", value, " in"), branches, fragments!("esac")], false).to_frag()
    }
}

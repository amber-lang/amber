use std::ops::Index;

use super::statement::stmt::{Statement, StmtType};
use crate::modules::prelude::*;
use heraclitus_compiler::prelude::*;
use itertools::Itertools;

#[derive(Debug, Clone)]
pub struct Block {
    pub statements: Vec<Statement>,
    pub should_indent: bool,
    pub needs_noop: bool,
    pub parses_syntax: bool,
    pub is_conditional: bool,
}

impl Block {
    pub fn is_empty(&self) -> bool {
        self.statements.is_empty()
    }

    pub fn flow(&self) -> Flow {
        let mut flow = Flow::NEXT;
        for stmt in &self.statements {
            if !flow.contains(Flow::NEXT) {
                break;
            }
            flow = flow.then(stmt.flow());
        }
        flow
    }

    pub fn terminates_control_flow(&self) -> bool {
        !self.flow().contains(Flow::NEXT)
    }

    pub fn set_no_indent(&mut self) {
        self.should_indent = false;
    }

    pub fn with_condition(mut self) -> Self {
        self.is_conditional = true;
        self
    }

    pub fn with_needs_noop(mut self) -> Self {
        self.needs_noop = true;
        self
    }

    pub fn with_no_indent(mut self) -> Self {
        self.should_indent = false;
        self
    }

    pub fn with_no_syntax(mut self) -> Self {
        self.parses_syntax = false;
        self
    }
}

impl SyntaxModule<ParserMetadata> for Block {
    syntax_name!("Block");

    fn new() -> Self {
        Block {
            statements: vec![],
            should_indent: true,
            parses_syntax: true,
            needs_noop: false,
            is_conditional: false,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        let is_single_line = if self.parses_syntax {
            let parsed_word = token_by(meta, |word| [":", "{"].contains(&word.as_str()))?;
            parsed_word == ":"
        } else {
            false
        };

        while meta.get_current_token().is_some() {
            // Handle the end of line
            if token(meta, "\n").is_ok() {
                continue;
            }
            // Handle block end
            if !is_single_line && self.parses_syntax && token(meta, "}").is_ok() {
                break;
            }
            // A single line block can hold nothing but comments
            if is_single_line
                && meta
                    .get_current_token()
                    .is_some_and(|token| ["}", "else"].contains(&token.word.as_str()))
            {
                break;
            }
            let mut statement = Statement::new();
            if let Err(failure) = statement.parse(meta) {
                return match failure {
                    Failure::Quiet(pos) => error_pos!(meta, pos, "Unexpected token"),
                    Failure::Loud(err) => return Err(Failure::Loud(err)),
                };
            }
            let is_comment = matches!(
                statement.value,
                Some(StmtType::Comment(_) | StmtType::CommentDoc(_))
            );
            self.statements.push(statement);
            // Handle single line, where comments do not count as its statement
            if is_single_line && !is_comment {
                token(meta, ";").ok();
                break;
            }
            expect_statement_terminator(meta, self.parses_syntax)?;
        }
        Ok(())
    }
}

/// Parses statement terminator
pub fn expect_statement_terminator(
    meta: &mut ParserMetadata,
    allows_closing_brace: bool,
) -> SyntaxResult {
    if token(meta, ";").is_ok() {
        return Ok(());
    }
    let Some(current) = meta.get_current_token() else {
        return Ok(());
    };
    if allows_closing_brace && current.word == "}" {
        return Ok(());
    }
    // Trailing comments on the same line are allowed
    if current.word.starts_with("//") || current.word.starts_with('\n') {
        return Ok(());
    }
    let index = meta.get_index();
    // Check if the next token starts at new line
    if index > 0 {
        if let Some(previous) = meta.get_token_at(index - 1) {
            // Handle case where previous statement consumed separator
            if previous.word == ";" {
                return Ok(());
            }
            // Adjusts for regions (text or command) containing newline characters
            // TODO(parser):
            // - Heraclitus: implement `SeparatorMode::SemiAutomatic` so the lexer emits line
            //   breaks between tokens as `\n` tokens. Pattern helpers (`token`, `token_by`,
            //   `variable`, `syntax`, ...) skip leading `\n` tokens, but restore the index
            //   when the match fails.
            // - Amber: switch to `SemiAutomatic` and check the raw current token for `\n`
            //   or `;` here, removing `previous_end_row` and the comment/newline special
            //   cases above.
            let previous_end_row =
                previous.pos.0 + previous.word.trim_start_matches('\n').matches('\n').count();
            if current.pos.0 > previous_end_row {
                return Ok(());
            }
        }
    }
    error!(meta, Some(current) => {
        message: "Expected a new line or ';' after statement",
        comment: "Separate statements with a new line or a semicolon"
    })
}

impl TypeCheckModule for Block {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        meta.with_push_scope(self.parses_syntax, |meta| {
            // Type check all statements in the block
            for statement in &mut self.statements {
                statement.typecheck(meta)?;
            }
            // Exported functions are compiled without a call, once every function is declared
            for statement in &mut self.statements {
                if let Some(StmtType::FunctionDeclaration(function)) = &mut statement.value {
                    function.typecheck_export(meta)?;
                }
            }
            Ok(())
        })
    }
}

impl TranslateModule for Block {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let mut statements = vec![];
        for statement in &self.statements {
            let (stmts, translated) = meta.capture_stmt_queue(|meta| statement.translate(meta));
            statements.extend(stmts);
            statements.push(translated);
            if statement.terminates_control_flow() {
                break;
            }
        }
        BlockFragment::new(statements, self.should_indent)
            .with_needs_noop(self.needs_noop)
            .with_condition(self.is_conditional)
            .to_frag()
    }
}

impl DocumentationModule for Block {
    fn document(&self, meta: &ParserMetadata) -> String {
        let indices = self
            .statements
            .iter()
            .enumerate()
            .map(|(index, statement)| (index, statement.get_docs_item_name()))
            .filter_map(|(index, name)| name.map(|n| (n, index)))
            .sorted()
            .collect::<Vec<_>>();
        indices
            .iter()
            .map(|(_, index)| self.statements.index(*index))
            .map(|statement| statement.document(meta))
            .collect::<Vec<_>>()
            .join("")
    }
}

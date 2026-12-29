use crate::modules::expression::literal::status::STATUS_VARIABLE;
use crate::modules::prelude::*;
use crate::modules::types::Type;
use crate::translate::symbol_mangler::SymbolMangler;
use crate::utils::metadata::ParserMetadata;
use crate::{fragments, raw_fragment};
use heraclitus_compiler::prelude::*;

use super::failure_handler::{peek_handler_keyword, FailureHandler};

// Handles `?` failure propagation syntax
#[derive(Debug, Clone, PartialEq)]
pub enum FailurePropagation {
    None,
    /// The classic propagation
    Propagate { is_main: bool },
    /// A failure handler block detected
    Handled,
}

impl FailurePropagation {
    /// Parses `?` and errors when the failure is left unhandled
    pub fn parse(meta: &mut ParserMetadata) -> Result<Self, Failure> {
        let propagation = Self::parse_question_mark(meta)?;
        // Points at the last token of the operation
        let tok = meta.get_token_at(meta.get_index().saturating_sub(1));
        let pos = PositionInfo::from_token(meta, tok);
        propagation.check_handled(meta, pos, None)?;
        Ok(propagation)
    }

    /// Parses `?` and errors if used incorrectly
    pub fn parse_question_mark(meta: &mut ParserMetadata) -> Result<Self, Failure> {
        let tok = meta.get_current_token();
        if token(meta, "?").is_err() {
            return match peek_handler_keyword(meta) {
                Some(_) => Ok(FailurePropagation::Handled),
                None => Ok(FailurePropagation::None),
            };
        }
        if !meta.context.is_fun_ctx && !meta.context.is_main_ctx {
            return error!(
                meta,
                tok,
                "The '?' operator can only be used in the main block or inside a function body"
            );
        }
        if let Some(keyword) = peek_handler_keyword(meta) {
            return error!(meta, meta.get_current_token() => {
                message: format!("Cannot use both '?' and '{keyword}' for the same operation"),
                comment: "Use either '?' to propagate the failure or a handler block, but not both"
            });
        }
        Ok(FailurePropagation::Propagate { is_main: meta.context.is_main_ctx })
    }

    /// Whether `?` was parsed and the failure was propageted
    pub fn is_propagated(&self) -> bool {
        matches!(self, FailurePropagation::Propagate { .. })
    }

    /// Errors when the failure is left unhandled
    pub fn check_handled(&self, meta: &mut ParserMetadata, pos: PositionInfo, function_name: Option<&str>) -> SyntaxResult {
        if *self != FailurePropagation::None || meta.context.is_trust_ctx {
            return Ok(());
        }
        let message = match function_name {
            Some(name) => format!("Function '{name}' can potentially fail but is left unhandled."),
            None => "This expression can potentially fail but is left unhandled".to_string(),
        };
        error_pos!(meta, pos => {
            message: message,
            comment: "You can use '?' to propagate failure, 'failed', 'succeeded' and 'exited' block to handle it"
        })
    }

    /// Captures the status of the operation and propagates the failure with `?`
    pub fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        // Reading `$?` in the check's condition would clear the status code,
        // thus we need to store it in a variable first
        let capture = FailureHandler::status_variable_stmt().to_frag();
        match self.translate_check(meta) {
            FragmentKind::Empty => capture,
            check => BlockFragment::new(vec![capture, check], false).to_frag(),
        }
    }

    /// Returns the `?` check of the captured status
    pub fn translate_check(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let FailurePropagation::Propagate { is_main } = *self else {
            return FragmentKind::Empty;
        };
        let status = VarExprFragment::new(STATUS_VARIABLE, Type::Int);

        // Set default return value if failure happened in a function
        let clear_return_var = if is_main { FragmentKind::Empty } else {
            let fun_meta = meta.fun_frag_sig.as_ref().expect("Function name and return type not set");
            let var_name = SymbolMangler::return_name(
                &fun_meta.name,
                fun_meta.declaration_id,
                fun_meta.variant_id,
            );
            // TODO (performance): Copies the return type. Free once types are interned (see `Type`)
            VarStmtFragment::new(&var_name, fun_meta.return_type.clone(), fun_meta.default_return()).to_frag()
        };

        let ret = if is_main { "exit" } else { "return" };
        let ret = fragments!(raw_fragment!("{ret} "), status.clone().to_frag());
        BlockFragment::new(
            vec![
                fragments!("if [ ", status.to_frag(), " != 0 ]; then"),
                BlockFragment::new(vec![clear_return_var, ret], true).to_frag(),
                fragments!("fi"),
            ],
            false,
        ).to_frag()
    }
}

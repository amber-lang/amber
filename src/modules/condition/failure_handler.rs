use crate::modules::block::Block;
use crate::modules::expression::expr::{Expr, ExprType};
use crate::modules::expression::literal::status::STATUS_VARIABLE;
use crate::modules::prelude::*;
use crate::modules::statement::stmt::StmtType;
use crate::modules::types::Type;
use crate::modules::variable::{handle_identifier_name, variable_name_extensions};
use crate::utils::context::{VariableDecl, VariableDeclWarn};
use crate::utils::metadata::ParserMetadata;
use crate::{fragments, raw_fragment};
use heraclitus_compiler::compiling::failing::position_info::PositionInfo;
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone, PartialEq)]
pub enum FailureType {
    Failed,
    Succeeded,
    Exited,
}

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "exited"]
#[kind = "stmt"]
#[allow(dead_code)]
pub struct Exited;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "succeeded"]
#[kind = "stmt"]
#[allow(dead_code)]
pub struct Succeeded;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "failed"]
#[kind = "stmt"]
#[allow(dead_code)]
pub struct Failed;

/// Keywords that start a failure handler block
const HANDLER_KEYWORDS: [&str; 3] = ["failed", "succeeded", "exited"];

impl FailureType {
    pub fn to_string(&self) -> &'static str {
        match self {
            FailureType::Failed => "failed",
            FailureType::Succeeded => "succeeded",
            FailureType::Exited => "exited",
        }
    }
}

#[derive(Debug, Clone)]
pub struct FailureHandler {
    pub failure_type: FailureType,
    block: Box<Block>,
    param_name: String,
    param_name_tok: Option<Token>,
    param_global_id: Option<usize>,
}

impl FailureHandler {
    pub fn flow(&self) -> Flow {
        match self.failure_type {
            FailureType::Exited => self.block.flow(),
            FailureType::Failed | FailureType::Succeeded => self.block.flow() | Flow::NEXT,
        }
    }

    /// Classify whether a given statement can be handled by this handler and if is failable
    pub fn stmt_can_fail(value: &StmtType) -> Option<bool> {
        if Self::stmt_is_failable_builtin(value) {
            return Some(true);
        }
        match Self::value_expr(value)?.value.as_ref()? {
            // Whether a function can fail is only known after typecheck
            ExprType::FunctionCall(call) => Some(call.is_failable),
            ExprType::Command(_) | ExprType::LinesInvocation(_) | ExprType::Ls(_) => Some(true),
            _ => None,
        }
    }

    /// Whether the statement is a command or a builtin that can fail
    fn stmt_is_failable_builtin(value: &StmtType) -> bool {
        matches!(
            value,
            StmtType::Command(_) | StmtType::Cd(_) | StmtType::Cp(_) | StmtType::Mv(_)
            | StmtType::Rm(_) | StmtType::Touch(_) | StmtType::Sleep(_)
            | StmtType::Lock(_) | StmtType::Await(_)
        )
    }

    /// Get an expression of statement type that can be handled
    fn value_expr(value: &StmtType) -> Option<&Expr> {
        let expr: &Expr = match value {
            StmtType::Expr(expr) => expr,
            StmtType::VariableInit(stmt) => &stmt.expr,
            StmtType::VariableInitDestruct(stmt) => &stmt.expr,
            StmtType::VariableSet(stmt) => &stmt.expr,
            StmtType::VariableSetDestruct(stmt) => &stmt.expr,
            StmtType::ShorthandAdd(stmt) => &stmt.expr,
            StmtType::ShorthandSub(stmt) => &stmt.expr,
            StmtType::ShorthandMul(stmt) => &stmt.expr,
            StmtType::ShorthandDiv(stmt) => &stmt.expr,
            StmtType::ShorthandModulo(stmt) => &stmt.expr,
            StmtType::Return(stmt) => &stmt.expr,
            _ => return None,
        };
        Some(expr)
    }
}

/// Returns the handler block keyword at the current position without consuming it
pub fn peek_handler_keyword(meta: &ParserMetadata) -> Option<String> {
    meta.get_current_token()
        .map(|tok| tok.word)
        .filter(|word| HANDLER_KEYWORDS.contains(&word.as_str()))
}

impl SyntaxModule<ParserMetadata> for FailureHandler {
    syntax_name!("Failure Handler Expression");

    fn new() -> Self {
        FailureHandler {
            failure_type: FailureType::Failed,
            block: Box::new(Block::new().with_needs_noop().with_condition()),
            param_name: String::new(),
            param_name_tok: None,
            param_global_id: None,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        let keyword = HANDLER_KEYWORDS
            .iter()
            .fold(None, |acc, keyword| {
                acc.or_else(|| token(meta, keyword).ok().map(|_| *keyword))
            });

        match keyword {
            Some("failed") => {
                context!({
                    self.failure_type = FailureType::Failed;
                    // Check if there's a parameter in parentheses (only for failed)
                    if token(meta, "(").is_ok() {
                        let param_tok = meta.get_current_token();
                        // Check if we immediately hit a closing paren (empty parameter)
                        if token(meta, ")").is_ok() {
                            let pos = PositionInfo::from_between_tokens(
                                meta,
                                param_tok,
                                meta.get_current_token(),
                            );
                            return error_pos!(meta, pos, "Parameter name cannot be empty");
                        }
                        self.param_name_tok = meta.get_current_token();
                        self.param_name = variable(meta, variable_name_extensions())?;
                        token(meta, ")")?;
                        syntax(meta, &mut *self.block)
                    } else {
                        // No parameter, parse block normally
                        syntax(meta, &mut *self.block)
                    }
                }, |pos| error_pos!(meta, pos, "Failed to parse failed block"))?
            }

            Some("succeeded") => {
                context!({
                    self.failure_type = FailureType::Succeeded;
                    syntax(meta, &mut *self.block)
                }, |pos| error_pos!(meta, pos, "Failed to parse succeeded block"))?
            }

            Some("exited") => {
                context!({
                    self.failure_type = FailureType::Exited;
                    // Check if there's a parameter in parentheses (optional for exited)
                    if token(meta, "(").is_ok() {
                        let param_tok = meta.get_current_token();
                        // Check if we immediately hit a closing paren (empty parameter)
                        if token(meta, ")").is_ok() {
                            let pos = PositionInfo::from_between_tokens(
                                meta,
                                param_tok,
                                meta.get_current_token(),
                            );
                            return error_pos!(meta, pos, "Parameter name cannot be empty");
                        }
                        self.param_name_tok = meta.get_current_token();
                        self.param_name = variable(meta, variable_name_extensions())?;
                        token(meta, ")")?;
                        syntax(meta, &mut *self.block)
                    } else {
                        // No parameter, parse block normally
                        syntax(meta, &mut *self.block)
                    }
                }, |pos| error_pos!(meta, pos, "Failed to parse exited block"))?
            }

            Some(keyword) => {
                unimplemented!("Keyword '{keyword}' is not yet implemented")
            }
            None => {
                return Err(Failure::Quiet(PositionInfo::from_metadata(meta)));
            }
        }

        // Check for empty block once after parsing the appropriate variant
        if self.block.is_empty() {
            let message = Message::new_warn_at_token(meta, meta.get_current_token())
                .message(format!("Empty {} block", self.failure_type.to_string()))
                .comment(
                    "You should use 'trust' modifier to run commands without handling errors",
                );
            meta.add_message(message);
        }

        if let Some(keyword) = keyword {
            let next_tok = meta.get_current_token();
            let next_word = token_by(meta, |word| {
                HANDLER_KEYWORDS.contains(&word.as_str())
            });
            if let Ok(word) = next_word {
                return error!(meta, next_tok => {
                    message: format!("Cannot use both '{keyword}' and '{word}' blocks for the same command"),
                    comment: format!("Use either '{keyword}' to handle both success and failure, 'failed' or 'succeeded' blocks, but not both")
                });
            }
        }

        Ok(())
    }
}

impl TypeCheckModule for FailureHandler {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        // If we have a parameter (exit code for failed or exited), add it to scope and typecheck the block
        if !self.param_name.is_empty()
            && (self.failure_type == FailureType::Failed
                || self.failure_type == FailureType::Exited)
        {
            handle_identifier_name(meta, &self.param_name, &self.param_name_tok)?;
            meta.with_push_scope(true, |meta| {
                let var = VariableDecl::new(self.param_name.clone(), Type::Int).with_warn(
                    VariableDeclWarn::from_token(meta, self.param_name_tok.clone()),
                );
                self.param_global_id = meta.add_var(var);
                self.block.typecheck(meta)
            })
        } else {
            self.block.typecheck(meta)
        }
    }
}

impl FailureHandler {
    /// Creates a `__status=$?` variable statement fragment
    pub fn status_variable_stmt() -> VarStmtFragment {
        VarStmtFragment::new(STATUS_VARIABLE, Type::Int, fragments!("$?"))
    }

    /// Appends `&& __status=0 || __status=$?` to the command, so that the
    /// status is captured on the same line. This solves the following ShellCheck issues:
    /// - SC2164: Use a guard in case if `cd` command fails
    /// - SC2320: Exit status code refers to `echo` or `printf`
    pub fn translate_inline_capture(command: FragmentKind) -> FragmentKind {
        let status_suffix = raw_fragment!("&& {STATUS_VARIABLE}=0 || {STATUS_VARIABLE}=$?");
        ListFragment::new(vec![command, status_suffix])
            .with_spaces()
            .to_frag()
    }

    /// Runs the code only when the handled operation has succeeded
    pub fn translate_on_success(value: FragmentKind) -> FragmentKind {
        let status = VarExprFragment::new(STATUS_VARIABLE, Type::Int).to_frag();
        BlockFragment::new(vec![
            fragments!("if [ ", status, " = 0 ]; then"),
            BlockFragment::new(vec![value], true)
                .with_condition(true)
                .with_needs_noop(true)
                .to_frag(),
            fragments!("fi"),
        ], false).to_frag()
    }

    /// Returns only the code that reacts to the captured status variable
    /// It is empty when there is nothing to run
    pub fn translate_check(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let block = meta.with_expr_ctx(false, |meta| {
            self.block.translate(meta)
        });

        // The status is already captured by the caller, here we only read it
        let status = VarExprFragment::new(STATUS_VARIABLE, Type::Int);

        // Handle empty block
        match &block {
            FragmentKind::Empty => {
                return FragmentKind::Empty
            },
            FragmentKind::Block(block) if block.statements.is_empty() => {
                return FragmentKind::Empty
            },
            _ => {},
        };

        // If a parameter name is provided, assign the status to it
        let param_assignment = if self.param_name.is_empty() {
            FragmentKind::Empty
        } else {
            VarStmtFragment::new(&self.param_name, Type::Int, status.clone().to_frag())
                .with_global_id(self.param_global_id)
                .to_frag()
        };

        let statements = match self.failure_type {
            FailureType::Failed => vec![
                fragments!("if [ ", status.to_frag(), " != 0 ]; then"),
                param_assignment,
                block,
                fragments!("fi"),
            ],
            FailureType::Succeeded => vec![
                fragments!("if [ ", status.to_frag(), " = 0 ]; then"),
                block,
                fragments!("fi"),
            ],
            // Exited always runs, regardless of exit code
            FailureType::Exited => vec![param_assignment, block],
        };
        BlockFragment::new(statements, false).to_frag()
    }
}

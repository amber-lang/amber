use super::comment::Comment;
use super::comment_doc::CommentDoc;
use crate::docs::module::DocumentationModule;
use crate::modules::builtin::{
    cd::Cd, clear::Clear, cp::Cp, disown::Disown, echo::Echo, exit::Exit, lock::Lock, mv::Mv,
    rm::Rm, sleep::Sleep, touch::Touch, wait::Await,
};
use crate::modules::command::cmd::Command;
use crate::modules::command::modifier::CommandModifier;
use crate::modules::condition::failure_handler::{peek_handler_keyword, FailureHandler};
use crate::modules::condition::{ifchain::IfChain, ifcond::IfCondition};
use crate::modules::expression::expr::Expr;
use crate::modules::function::{declaration::FunctionDeclaration, fail::Fail, ret::Return};
use crate::modules::imports::import::Import;
use crate::modules::loops::{
    break_stmt::Break, continue_stmt::Continue, infinite_loop::InfiniteLoop, iter_loop::IterLoop,
    while_loop::WhileLoop,
};
use crate::modules::main::Main;
use crate::modules::prelude::*;
use crate::modules::shorthand::{
    add::ShorthandAdd, div::ShorthandDiv, modulo::ShorthandModulo, mul::ShorthandMul,
    sub::ShorthandSub,
};
use crate::modules::test::Test;
use crate::modules::variable::{
    init::VariableInit, init_destruct::VariableInitDestruct, set::VariableSet,
    set_destruct::VariableSetDestruct,
};
use crate::parse_statement;
use crate::translate::module::TranslateModule;
use crate::utils::cc_flags::{get_ccflag_by_name, CCFlags};
use crate::utils::context::Context;
use crate::utils::metadata::{ParserMetadata, TranslateMetadata};
use amber_meta::StatementDispatch;
use heraclitus_compiler::prelude::*;
use std::collections::HashSet;

#[derive(Debug, Clone, StatementDispatch)]
pub enum StmtType {
    #[dispatch(translate_discard)]
    Expr(Box<Expr>),
    VariableInit(VariableInit),
    #[dispatch(translate_handler)]
    VariableInitDestruct(VariableInitDestruct),
    VariableSet(VariableSet),
    VariableSetDestruct(VariableSetDestruct),
    IfCondition(IfCondition),
    IfChain(Box<IfChain>),
    ShorthandAdd(ShorthandAdd),
    ShorthandSub(ShorthandSub),
    ShorthandMul(ShorthandMul),
    ShorthandDiv(ShorthandDiv),
    ShorthandModulo(ShorthandModulo),
    InfiniteLoop(InfiniteLoop),
    IterLoop(Box<IterLoop>),
    WhileLoop(Box<WhileLoop>),
    Break(Break),
    Continue(Continue),
    FunctionDeclaration(Box<FunctionDeclaration>),
    #[dispatch(translate_handler)]
    Return(Box<Return>),
    Fail(Box<Fail>),
    Import(Box<Import>),
    Main(Box<Main>),
    Test(Test),
    Cd(Box<Cd>),
    Echo(Echo),
    Mv(Mv),
    Touch(Box<Touch>),
    Exit(Box<Exit>),
    Command(Command),
    CommandModifier(CommandModifier),
    Comment(Comment),
    CommentDoc(CommentDoc),
    Sleep(Box<Sleep>),
    Lock(Box<Lock>),
    Rm(Rm),
    Clear(Clear),
    Await(Box<Await>),
    Cp(Cp),
    Disown(Box<Disown>),
}

#[derive(Debug, Clone)]
pub struct Statement {
    pub value: Option<StmtType>,
    handler: Option<Box<FailureHandler>>,
    /// Compiler flags written before the statement. Boxed, because most statements have none
    #[allow(clippy::box_collection)]
    flags: Option<Box<HashSet<CCFlags>>>,
}

impl Statement {
    /// Parses the compiler flags that may precede the value
    fn parse_flags(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        let start_token = meta.get_current_token();
        let mut flags = HashSet::new();
        while let Ok(flag) = token_by(meta, |val| val.starts_with("#[")) {
            flags.insert(get_ccflag_by_name(&flag[2..flag.len() - 1]));
        }
        if flags.is_empty() {
            return Ok(());
        }
        match meta.get_current_token().as_ref().map(|tok| tok.word.as_str()) {
            None | Some("}") => return error!(meta, start_token, "Compiler flags must be followed by a statement"),
            // A comment is a statement too, and would take the flags of the one below it
            Some(word) if word.starts_with("//") => return error!(meta, start_token, "Compiler flags must be placed below the comments of a statement"),
            _ => {}
        }
        self.flags = Some(Box::new(flags));
        Ok(())
    }

    /// Runs the callback with the flags of this statement added to the ones that are already set
    fn with_flags(
        &mut self,
        meta: &mut ParserMetadata,
        mut callback: impl FnMut(&mut Self, &mut ParserMetadata) -> SyntaxResult,
    ) -> SyntaxResult {
        let Some(flags) = &self.flags else {
            return callback(self, meta);
        };
        let flags = meta.context.cc_flags.union(flags).copied().collect();
        meta.with_context_fn(Context::set_cc_flags, flags, |meta| callback(self, meta))
    }

    /// Parses the handler block that may follow the value
    fn parse_handler(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        let tok = meta.get_current_token();
        if peek_handler_keyword(meta).is_none() {
            return Ok(());
        }
        if self.value.as_ref().and_then(FailureHandler::stmt_can_fail).is_none() {
            return error!(meta, tok => {
                message: "Failure handler blocks can only follow a command, a function call or a builtin that can fail",
                comment: "The handler block must directly follow the operation that can fail"
            });
        }
        if matches!(&self.value, Some(StmtType::Command(command)) if command.ends_script()) {
            let message = Message::new_warn_at_token(meta, tok)
                .message("This block never runs, because the command `exit` ends the script")
                .comment("To run code before the script ends, place it above the command");
            meta.add_message(message);
        }
        let mut handler = FailureHandler::new();
        syntax(meta, &mut handler)?;
        self.handler = Some(Box::new(handler));
        Ok(())
    }

    pub fn get_docs_item_name(&self) -> Option<String> {
        match &self.value {
            Some(StmtType::FunctionDeclaration(inner)) => Some(inner.name.clone()),
            _ => None,
        }
    }
}

impl SyntaxModule<ParserMetadata> for Statement {
    syntax_name!("Statement");

    fn new() -> Self {
        Statement { value: None, handler: None, flags: None }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.parse_flags(meta)?;
        self.with_flags(meta, |this, meta| {
            this.parse_value(meta)?;
            this.parse_handler(meta)
        })
    }
}

impl Statement {
    #[allow(unused_assignments)]
    fn parse_value(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        // Order matters here
        parse_statement!(
            [
                // Imports
                Import,
                // Functions
                FunctionDeclaration,
                Main,
                Test,
                Return,
                Fail,
                // Loops
                InfiniteLoop,
                IterLoop,
                WhileLoop,
                Break,
                Continue,
                // Conditions
                IfChain,
                IfCondition,
                // Command
                Echo,
                Mv,
                Cd,
                Exit,
                CommandModifier,
                Command,
                Sleep,
                Lock,
                Rm,
                Clear,
                Await,
                Cp,
                Touch,
                Disown,
                // Variables
                VariableInitDestruct,
                VariableSetDestruct,
                VariableInit,
                VariableSet,
                // Short hand
                ShorthandAdd,
                ShorthandSub,
                ShorthandMul,
                ShorthandDiv,
                ShorthandModulo,
                // Comment doc
                CommentDoc,
                Comment,
                // Expression
                Expr
            ],
            |module, cons| {
                match syntax(meta, &mut module) {
                    Ok(()) => {
                        self.value = Some(cons(module));
                        Ok(())
                    }
                    Err(details) => Err(details),
                }
            }
        )
    }
}

impl TypeCheckModule for Statement {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.with_flags(meta, |this, meta| {
            this.value.as_mut().unwrap().typecheck(meta)?;
            if let Some(handler) = &mut this.handler {
                handler.typecheck(meta)?;
            }
            Ok(())
        })
    }
}

impl TranslateModule for Statement {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let value = self.value.as_ref().unwrap();
        let handler = self.active_handler(value);

        let value = match value {
            // Return has to handle failure before the actual return happens
            StmtType::Return(ret) => return ret.translate(meta, handler),
            // Declarations must happen even when the destructuring is skipped
            StmtType::VariableInitDestruct(init) => return init.translate(meta, handler),
            _ => value.translate(meta)
        };

        match handler {
            Some(handler) => {
                // A failed operation leaves nothing to assign
                // let existing variables keep their values
                let value = if self.reassigns_variable() {
                    FailureHandler::translate_on_success(value)
                } else {
                    value
                };
                let check = handler.translate_check(meta);
                BlockFragment::new(vec![value, check], false).to_frag()
            }
            None => value,
        }
    }
}

impl DocumentationModule for Statement {
    fn document(&self, meta: &ParserMetadata) -> String {
        self.value.as_ref().unwrap().document(meta)
    }
}

impl Statement {
    /// Whether the statement writes to an already existing variable
    fn reassigns_variable(&self) -> bool {
        matches!(self.value,
            Some(StmtType::VariableSet(_) | StmtType::VariableSetDestruct(_)
            | StmtType::ShorthandAdd(_) | StmtType::ShorthandSub(_) | StmtType::ShorthandMul(_)
            | StmtType::ShorthandDiv(_) | StmtType::ShorthandModulo(_)))
    }

    fn active_handler(&self, value: &StmtType) -> Option<&FailureHandler> {
        self.handler
            .as_deref()
            .filter(|_| FailureHandler::stmt_can_fail(value) == Some(true))
    }

    pub fn flow(&self) -> Flow {
        let value = self.value.as_ref().unwrap();
        let handler = self
            .active_handler(value)
            .map_or(Flow::NEXT, FailureHandler::flow);
        match value {
            // The handler runs before the pending return value is committed.
            StmtType::Return(_) => handler.then(Flow::RETURN),
            StmtType::Exit(_) | StmtType::Fail(_) => Flow::RETURN,
            StmtType::Break(_) => Flow::BREAK,
            StmtType::Continue(_) => Flow::CONTINUE,
            StmtType::IfCondition(cond) => cond.flow(),
            StmtType::IfChain(chain) => chain.flow(),
            StmtType::InfiniteLoop(stmt) => stmt.flow(),
            StmtType::WhileLoop(stmt) => stmt.flow(),
            StmtType::IterLoop(stmt) => stmt.block.flow().loop_outcomes(true),
            StmtType::CommandModifier(cmd) => cmd.block.as_ref().map_or(Flow::NEXT, |b| b.flow()),
            _ => handler,
        }
    }

    pub fn terminates_control_flow(&self) -> bool {
        !self.flow().contains(Flow::NEXT)
    }
}

// Size bounds below are calibrated for 64-bit pointer/usize layouts.
#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    use super::{Statement, StmtType};
    use crate::modules::command::modifier::CommandModifier;
    use crate::modules::expression::expr::{Expr, ExprType};
    use crate::modules::function::core::signature::FunctionParam;
    use std::mem::size_of;

    #[test]
    fn ast_struct_sizes_stay_bounded() {
        assert!(size_of::<CommandModifier>() <= 32, "CommandModifier = {}", size_of::<CommandModifier>());
        assert!(size_of::<FunctionParam>() <= 128, "FunctionParam = {}", size_of::<FunctionParam>());
        assert!(size_of::<ExprType>() <= 80, "ExprType = {}", size_of::<ExprType>());
        assert!(size_of::<Expr>() <= 192, "Expr = {}", size_of::<Expr>());
        assert!(size_of::<StmtType>() <= 176, "StmtType = {}", size_of::<StmtType>());
        assert!(size_of::<Statement>() <= 192, "Statement = {}", size_of::<Statement>());
    }
}

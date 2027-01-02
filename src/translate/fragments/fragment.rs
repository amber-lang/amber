use super::{
    block::BlockFragment, comment::CommentFragment, function_call::FunctionCallFragment,
    function_decl::FunctionDeclFragment, interpolable::InterpolableFragment, list::ListFragment,
    log::LogFragment, raw::RawFragment, subprocess::SubprocessFragment, var_expr::VarExprFragment,
    var_stmt::VarStmtFragment,
};
use crate::translate::compare::ComparisonOperator;
use crate::translate::fragments::{arithmetic::ArithmeticFragment, condition::ConditionFragment};
use crate::utils::TranslateMetadata;
use crate::fragments;

pub trait FragmentRenderable {
    fn to_string(self, meta: &mut TranslateMetadata) -> String;
    fn to_frag(self) -> FragmentKind;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum FragmentKind {
    Raw(RawFragment),
    VarExpr(VarExprFragment),
    VarStmt(VarStmtFragment),
    Block(BlockFragment),
    Interpolable(InterpolableFragment),
    List(ListFragment),
    Subprocess(SubprocessFragment),
    Arithmetic(ArithmeticFragment),
    Comment(CommentFragment),
    Condition(ConditionFragment),
    Log(LogFragment),
    FunDecl(FunctionDeclFragment),
    FunCall(FunctionCallFragment),
    #[default]
    Empty,
}

impl FragmentKind {
    pub fn with_quotes(self, value: bool) -> Self {
        match self {
            FragmentKind::VarExpr(var) => FragmentKind::VarExpr(var.with_quotes(value)),
            FragmentKind::Interpolable(inter) => {
                FragmentKind::Interpolable(inter.with_quotes(value))
            }
            FragmentKind::Subprocess(sub) => FragmentKind::Subprocess(sub.with_quotes(value)),
            FragmentKind::Arithmetic(arith) => FragmentKind::Arithmetic(arith.with_quotes(value)),
            _ => self,
        }
    }

    /// Text concatenation produces nested lists. Protect each boolean command
    /// substitution when the result is passed as a shell argument.
    pub fn quote_conditions(self) -> Self {
        match self {
            Self::Condition(ref c) if c.with_subprocess => fragments!("\"", self, "\""),
            Self::List(mut list) => {
                list.values = list.values.into_iter().map(Self::quote_conditions).collect();
                Self::List(list)
            }
            _ => self,
        }
    }

    pub fn is_empty_logic(&self) -> bool {
        match self {
            FragmentKind::Empty => true,
            FragmentKind::Comment(_) => true,
            FragmentKind::Block(block) => block.is_empty_logic(),
            FragmentKind::List(list) => list.is_empty_logic(),
            FragmentKind::Log(log) => log.value.is_empty_logic(),
            _ => false,
        }
    }

    pub fn with_math_var(self, is_math_var: bool) -> Self {
        match self {
            FragmentKind::VarExpr(var) => FragmentKind::VarExpr(var.with_math_var(is_math_var)),
            _ => self,
        }
    }

    pub fn with_condition(self, cond: bool) -> Self {
        match self {
            FragmentKind::Arithmetic(var) => FragmentKind::Arithmetic(var.with_condition(cond)),
            FragmentKind::VarExpr(var) => FragmentKind::VarExpr(var.with_condition(cond)),
            FragmentKind::Subprocess(var) => FragmentKind::Subprocess(var.with_condition(cond)),
            FragmentKind::Raw(var) => FragmentKind::Raw(var.with_condition(cond)),
            FragmentKind::Condition(var) => FragmentKind::Condition(var.with_subprocess(!cond)),
            FragmentKind::Interpolable(var) => FragmentKind::Interpolable(var.with_condition(cond)),
            // A list is a text made of several parts. As a condition it would run as a command.
            FragmentKind::List(_) if cond => {
                ConditionFragment::new(self, ComparisonOperator::Neq, RawFragment::new("''").to_frag())
                    .with_subprocess(false)
                    .to_frag()
            }
            _ => self,
        }
    }

    pub fn is_mutating(&self) -> bool {
        match self {
            FragmentKind::VarStmt(var_stmt) => var_stmt.value.is_mutating(),
            FragmentKind::Block(block) => block.statements.iter().any(|stmt| stmt.is_mutating()),
            FragmentKind::Interpolable(interpolable) => {
                interpolable.parts.iter().any(|item| item.is_mutating())
            }
            FragmentKind::List(list) => list.values.iter().any(|item| item.is_mutating()),
            FragmentKind::Arithmetic(arithmetic) => {
                arithmetic
                    .left
                    .as_ref()
                    .as_ref()
                    .is_some_and(|l| l.is_mutating())
                    || arithmetic
                        .right
                        .as_ref()
                        .as_ref()
                        .is_some_and(|r| r.is_mutating())
            }
            FragmentKind::Log(log) => log.value.is_mutating(),
            FragmentKind::Subprocess(_) => true,
            _ => false,
        }
    }

    pub fn is_running_command(&self) -> bool {
        match self {
            FragmentKind::VarStmt(var_stmt) => var_stmt.value.is_running_command(),
            FragmentKind::Block(block) => block
                .statements
                .iter()
                .any(|stmt| stmt.is_running_command()),
            FragmentKind::Interpolable(interpolable) => interpolable
                .parts
                .iter()
                .any(|item| item.is_running_command()),
            FragmentKind::List(list) => list.values.iter().any(|item| item.is_running_command()),
            FragmentKind::Arithmetic(arithmetic) => {
                arithmetic
                    .left
                    .as_ref()
                    .as_ref()
                    .is_some_and(|l| l.is_running_command())
                    || arithmetic
                        .right
                        .as_ref()
                        .as_ref()
                        .is_some_and(|r| r.is_running_command())
            }
            FragmentKind::Log(log) => log.value.is_running_command(),
            FragmentKind::Subprocess(_) => true,
            _ => false,
        }
    }
}

impl FragmentRenderable for FragmentKind {
    fn to_string(self, meta: &mut TranslateMetadata) -> String {
        match self {
            FragmentKind::Raw(raw) => raw.to_string(meta),
            FragmentKind::VarExpr(var) => var.to_string(meta),
            FragmentKind::VarStmt(var) => var.to_string(meta),
            FragmentKind::Block(block) => block.to_string(meta),
            FragmentKind::Interpolable(interpolable) => interpolable.to_string(meta),
            FragmentKind::List(list) => list.to_string(meta),
            FragmentKind::Subprocess(subprocess) => subprocess.to_string(meta),
            FragmentKind::Arithmetic(arithmetic) => arithmetic.to_string(meta),
            FragmentKind::Comment(comment) => comment.to_string(meta),
            FragmentKind::Condition(condition) => condition.to_string(meta),
            FragmentKind::Log(log) => log.to_string(meta),
            FragmentKind::FunDecl(fun) => fun.to_string(meta),
            FragmentKind::FunCall(fun) => fun.to_string(meta),
            FragmentKind::Empty => String::new(),
        }
    }

    fn to_frag(self) -> FragmentKind {
        self
    }
}

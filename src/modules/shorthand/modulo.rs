use crate::modules::expression::expr::Expr;
use crate::modules::{SymbolName, prelude::*};
use crate::modules::types::Type;
use crate::modules::variable::{
    handle_variable_reference, prevent_constant_mutation, variable_name_extensions,
};
use crate::translate::compute::translate_computation_eval;
use crate::translate::compute::ArithOp;
use heraclitus_compiler::prelude::*;

use super::shorthand_typecheck_allowed_types;

#[derive(Debug, Clone)]
pub struct ShorthandModulo {
    name: SymbolName,
    expr: Box<Expr>,
    kind: Type,
    global_id: Option<usize>,
    is_ref: bool,
    tok: Option<Token>,
}

impl SyntaxModule<ParserMetadata> for ShorthandModulo {
    syntax_name!("Shorthand Modulo");

    fn new() -> Self {
        Self {
            name: SymbolName::default(),
            expr: Box::new(Expr::new()),
            kind: Type::Null,
            global_id: None,
            is_ref: false,
            tok: None,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.tok = meta.get_current_token();
        self.name.used = variable(meta, variable_name_extensions())?;
        token(meta, "%=")?;
        syntax(meta, &mut *self.expr)?;
        Ok(())
    }
}

impl TypeCheckModule for ShorthandModulo {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.expr.typecheck(meta)?;

        let variable = handle_variable_reference(meta, &self.tok, &self.name.used)?;
        prevent_constant_mutation(meta, &self.tok, &self.name.used, variable.is_const)?;
        meta.mark_var_modified(&self.name.used);
        self.name.clone_from(&variable.name);
        self.kind = variable.kind;
        self.global_id = variable.global_id;
        self.is_ref = variable.is_ref;

        shorthand_typecheck_allowed_types(
            meta,
            "modulo",
            &self.kind,
            &self.expr,
            &[Type::Num, Type::Int],
        )?;
        Ok(())
    }
}

impl TranslateModule for ShorthandModulo {
    //noinspection DuplicatedCode
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let var = VarExprFragment::new(&self.name.declared, self.kind.clone())
            .with_global_id(self.global_id)
            .with_ref(self.is_ref);
        let expr = match self.kind {
            Type::Int => {
                let expr = self.expr.translate_eval(meta, self.is_ref);
                ArithmeticFragment::new(var.to_frag(), ArithOp::Modulo, expr).to_frag()
            }
            Type::Num => {
                let expr = self.expr.translate_eval(meta, self.is_ref);
                translate_computation_eval(
                    meta,
                    ArithOp::Modulo,
                    Some(var.to_frag()),
                    Some(expr),
                    self.is_ref,
                )
            }
            _ => unreachable!(
                "Unsupported type {} in shorthand modulo operation",
                self.kind
            ),
        };
        VarStmtFragment::new(&self.name.declared, self.kind.clone(), expr)
            .with_global_id(self.global_id)
            .with_ref(self.is_ref)
            .to_frag()
    }
}

crate::impl_documentation_noop!(ShorthandModulo);

crate::impl_flow!(ShorthandModulo, expr);

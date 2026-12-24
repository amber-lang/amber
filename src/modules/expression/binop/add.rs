use crate::fragments;
use crate::modules::expression::expr::Expr;
use crate::modules::prelude::*;
use crate::modules::types::{Type, Typed};
use crate::translate::compute::translate_float_computation;
use amber_meta::AutoKeyword;
use heraclitus_compiler::prelude::*;

use super::BinOp;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "add"]
#[kind = "binary_op"]
pub struct Add {
    left: Box<Expr>,
    right: Box<Expr>,
    kind: Type,
}

impl Typed for Add {
    fn get_type(&self) -> Type {
        self.kind.clone()
    }
}

impl BinOp for Add {
    fn set_left(&mut self, left: Expr) {
        *self.left = left;
    }

    fn set_right(&mut self, right: Expr) {
        *self.right = right;
    }

    fn parse_operator(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        token(meta, "+")?;
        Ok(())
    }
}

impl SyntaxModule<ParserMetadata> for Add {
    syntax_name!("Add");

    fn new() -> Self {
        Add {
            left: Box::new(Expr::new()),
            right: Box::new(Expr::new()),
            kind: Type::default(),
        }
    }

    fn parse(&mut self, _meta: &mut ParserMetadata) -> SyntaxResult {
        Ok(())
    }
}

impl TypeCheckModule for Add {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.left.typecheck(meta)?;
        self.right.typecheck(meta)?;
        self.kind = Self::typecheck_allowed_types(
            meta,
            "addition",
            &mut self.left,
            &mut self.right,
            &[
                Type::Num,
                Type::Int,
                Type::Text,
                Type::array_of(Type::Generic),
            ],
        )?;
        Ok(())
    }
}

impl TranslateModule for Add {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let left = self.left.translate(meta);
        let right = self.right.translate(meta);
        if self.kind.is_handle() {
            crate::translate::array::call(meta, "array_concat", vec![left, right, fragments!("copy")]);
            return crate::translate::array::capture(meta, "AMBER_ID", self.kind.clone());
        }
        match self.kind {
            Type::Array(_) => {
                let id = meta.gen_value_id();
                let value = fragments!(left, " ", right);
                let var_stmt =
                    VarStmtFragment::new("array_add", self.kind.clone(), value).with_global_id(id);
                meta.push_ephemeral_variable(var_stmt).to_frag()
            }
            Type::Text => fragments!(left, right),
            Type::Int => ArithmeticFragment::new(left, ArithOp::Add, right).to_frag(),
            Type::Num => translate_float_computation(meta, ArithOp::Add, Some(left), Some(right)),
            _ => unreachable!("Unsupported type {} in addition operation", self.kind),
        }
    }
}

crate::impl_documentation_noop!(Add);

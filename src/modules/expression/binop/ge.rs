use super::{typecheck_lexical_array_comparison, BinOp};
use crate::modules::expression::expr::Expr;
use crate::modules::prelude::*;
use crate::modules::types::{Type, Typed};
use crate::translate::compare::{
    translate_array_lexical_comparison, translate_lexical_comparison, ComparisonOperator,
};
use crate::translate::compute::{translate_float_computation, ArithOp};
use amber_meta::AutoKeyword;
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "ge"]
#[kind = "binary_op"]
pub struct Ge {
    left: Box<Expr>,
    right: Box<Expr>,
}

impl Typed for Ge {
    fn get_type(&self) -> Type {
        Type::Bool
    }
}

impl BinOp for Ge {
    fn set_left(&mut self, left: Expr) {
        *self.left = left;
    }

    fn set_right(&mut self, right: Expr) {
        *self.right = right;
    }

    fn parse_operator(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        token(meta, ">=")?;
        Ok(())
    }
}

impl SyntaxModule<ParserMetadata> for Ge {
    syntax_name!("Ge");

    fn new() -> Self {
        Ge {
            left: Box::new(Expr::new()),
            right: Box::new(Expr::new()),
        }
    }

    fn parse(&mut self, _meta: &mut ParserMetadata) -> SyntaxResult {
        Ok(())
    }
}

impl TypeCheckModule for Ge {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.left.typecheck(meta)?;
        self.right.typecheck(meta)?;
        let kind = Self::typecheck_allowed_types(
            meta,
            "comparison",
            &mut self.left,
            &mut self.right,
            &[
                Type::Num,
                Type::Int,
                Type::Text,
                Type::array_of(Type::Num),
                Type::array_of(Type::Int),
                Type::array_of(Type::Text),
            ],
        )?;
        typecheck_lexical_array_comparison(meta, &self.left, &self.right, &kind)?;
        Ok(())
    }
}

impl TranslateModule for Ge {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        match (self.left.get_type(), self.right.get_type()) {
            (Type::Num, _) | (_, Type::Num) => {
                let left = self.left.translate(meta);
                let right = self.right.translate(meta);
                translate_float_computation(meta, ArithOp::Ge, Some(left), Some(right))
            }
            (Type::Int, _) => {
                let left = self.left.translate(meta);
                let right = self.right.translate(meta);
                ArithmeticFragment::new(left, ArithOp::Ge, right).to_frag()
            }
            (Type::Array(inner_type), _) => translate_array_lexical_comparison(
                meta,
                ComparisonOperator::Ge,
                &self.left,
                &self.right,
                *inner_type,
            ),
            (Type::Text, _) => {
                translate_lexical_comparison(meta, ComparisonOperator::Ge, &self.left, &self.right)
            }
            _ => unreachable!(
                "Unsupported type {} in greater or equal comparison",
                self.left.get_type()
            ),
        }
    }
}

crate::impl_documentation_noop!(Ge);

use super::super::expression::expr::{Expr, ExprType};
use crate::modules::typecheck::TypeCheckModule;
use crate::modules::types::{Type, Typed};
use crate::utils::metadata::ParserMetadata;
use crate::utils::pluralize;
use crate::utils::pretty_join;
use heraclitus_compiler::prelude::*;

pub mod add;
pub mod and;
pub mod div;
pub mod eq;
pub mod ge;
pub mod gt;
pub mod le;
pub mod lt;
pub mod modulo;
pub mod mul;
pub mod neq;
pub mod or;
pub mod range;
pub mod sub;

pub trait BinOp: SyntaxModule<ParserMetadata> + TypeCheckModule {
    fn set_left(&mut self, left: Expr);
    fn set_right(&mut self, right: Expr);
    fn parse_operator(&mut self, meta: &mut ParserMetadata) -> SyntaxResult;

    fn typecheck_allowed_types(
        meta: &mut ParserMetadata,
        operator: &str,
        left: &mut Expr,
        right: &mut Expr,
        allowed_types: &[Type],
    ) -> Result<Type, Failure> {
        let left_type = left.get_type();
        let right_type = right.get_type();
        let left_match = allowed_types
            .iter()
            .any(|types| left_type.is_allowed_in(types));
        let right_match = allowed_types
            .iter()
            .any(|types| right_type.is_allowed_in(types));
        if !left_match || !right_match {
            let pretty_types = pretty_join(allowed_types, "and");
            let comment = pluralize(allowed_types.len(), "Allowed type is", "Allowed types are");
            let pos = get_binop_position_info(meta, left, right);
            let message = Message::new_err_at_position(meta, pos)
                .message(format!("Cannot perform {operator} on value of type '{left_type}' and value of type '{right_type}'"))
                .comment(format!("{comment} {pretty_types}."));
            Err(Failure::Loud(message))
        } else {
            Self::typecheck_equality(meta, left, right)
        }
    }

    fn typecheck_equality(
        meta: &mut ParserMetadata,
        left: &mut Expr,
        right: &mut Expr,
    ) -> Result<Type, Failure> {
        match (left.get_type(), right.get_type()) {
            (Type::Int, Type::Num) | (Type::Num, Type::Int) => Ok(Type::Num),
            // Array type inference
            (Type::Array(left_inner), Type::Array(right_inner))
                if *left_inner == Type::Generic || *right_inner == Type::Generic =>
            {
                if *left_inner == Type::Generic && *right_inner != Type::Generic {
                    if let Some(ExprType::VariableGet(var)) = &left.value {
                        meta.update_var_type(&var.name.used, Type::Array(right_inner.clone()));
                    }
                    left.kind = Type::Array(right_inner.clone());
                    Ok(Type::Array(right_inner))
                } else if *left_inner != Type::Generic && *right_inner == Type::Generic {
                    if let Some(ExprType::VariableGet(var)) = &right.value {
                        meta.update_var_type(&var.name.used, Type::Array(left_inner.clone()));
                    }
                    right.kind = Type::Array(left_inner.clone());
                    Ok(Type::Array(left_inner))
                } else {
                    Ok(Type::Array(Box::new(Type::Generic)))
                }
            }
            (left_type, right_type) => {
                if left_type != right_type {
                    let pos = get_binop_position_info(meta, left, right);
                    let message = Message::new_err_at_position(meta, pos)
                        .message(format!("Expected both operands to be of the same type, but got '{left_type}' and '{right_type}'."));
                    Err(Failure::Loud(message))
                } else {
                    Ok(left_type)
                }
            }
        }
    }
}

/// Lexical array comparison needs the element type to compare the elements.
/// An array of the generic type may still hold elements (for example the
/// value of a function that returns `[]`), so only allow it when one of the
/// operands is an empty array literal and the lengths alone decide the result.
pub fn typecheck_lexical_array_comparison(
    meta: &mut ParserMetadata,
    left: &Expr,
    right: &Expr,
    kind: &Type,
) -> SyntaxResult {
    if *kind != Type::array_of(Type::Generic) {
        return Ok(());
    }
    let is_empty_literal =
        |expr: &Expr| matches!(&expr.value, Some(ExprType::Array(array)) if array.is_empty());
    if is_empty_literal(left) || is_empty_literal(right) {
        return Ok(());
    }
    let pos = get_binop_position_info(meta, left, right);
    let message = Message::new_err_at_position(meta, pos)
        .message("Cannot compare arrays whose element type is unknown")
        .comment("Specify the element type of the arrays, for example '[Int]' or '[Text]'.");
    Err(Failure::Loud(message))
}

pub fn get_binop_position_info(
    meta: &mut ParserMetadata,
    left: &Expr,
    right: &Expr,
) -> PositionInfo {
    let left_pos = left.get_position();
    let right_pos = right.get_position();
    PositionInfo::from_between_positions(meta, left_pos, right_pos)
}

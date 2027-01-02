use crate::modules::expression::binop::BinOp;
use crate::modules::expression::expr::Expr;
use crate::modules::prelude::*;
use crate::modules::types::{Type, Typed};
use crate::translate::compute::ArithOp;
use crate::{fragments, raw_fragment};
use amber_meta::AutoKeyword;
use heraclitus_compiler::prelude::*;
use std::cmp::max;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "range"]
#[kind = "binary_op"]
pub struct Range {
    pub from: Box<Expr>,
    pub to: Box<Expr>,
    pub neq: bool,
}

impl Typed for Range {
    fn get_type(&self) -> Type {
        Type::Array(Box::new(Type::Int))
    }
}

impl BinOp for Range {
    fn set_left(&mut self, left: Expr) {
        *self.from = left;
    }

    fn set_right(&mut self, right: Expr) {
        *self.to = right;
    }

    fn parse_operator(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        token(meta, "..")?;
        self.neq = token(meta, "=").is_err();
        Ok(())
    }
}

impl SyntaxModule<ParserMetadata> for Range {
    syntax_name!("Range");

    fn new() -> Self {
        Range {
            from: Box::new(Expr::new()),
            to: Box::new(Expr::new()),
            neq: false,
        }
    }

    fn parse(&mut self, _meta: &mut ParserMetadata) -> SyntaxResult {
        Ok(())
    }
}

impl TypeCheckModule for Range {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.from.typecheck(meta)?;
        self.to.typecheck(meta)?;
        Self::typecheck_allowed_types(
            meta,
            "range operator",
            &mut self.from,
            &mut self.to,
            &[Type::Int],
        )?;
        Ok(())
    }
}

impl TranslateModule for Range {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        // The values are collected in an array, so a range works like any other array
        let id = meta.gen_value_id();
        let known_bounds = self.from.get_integer_value().zip(self.to.get_integer_value());
        let (from, to) = match known_bounds {
            Some((from, to)) => (raw_fragment!("{from}"), raw_fragment!("{to}")),
            None => {
                let from = Self::store_bound(meta, "range_from", &self.from);
                let to = Self::store_bound(meta, "range_to", &self.to);
                (from, to)
            }
        };
        let array = VarStmtFragment::new("range", self.get_type(), FragmentKind::Empty).with_global_id(id);
        let array = meta.push_ephemeral_variable(array);

        let item = format!("range_item_{id}");
        let count = |comparison: &str, step: &str| {
            let condition = if self.neq {
                fragments!(raw_fragment!("{item}{comparison}"), to.clone())
            } else {
                // The number after the last one can be out of range, and the shell wraps it around
                let reversed = if comparison == "<" { ">" } else { "<" };
                let wraps = known_bounds.map_or(true, |(_, to)| to == isize::MAX || to == isize::MIN);
                let guard = if wraps {
                    fragments!(raw_fragment!(" && {item}{reversed}="), from.clone())
                } else {
                    FragmentKind::Empty
                };
                fragments!(raw_fragment!("{item}{comparison}="), to.clone(), guard)
            };
            BlockFragment::new(
                vec![
                    fragments!(
                        raw_fragment!("for (( {item}="), from.clone(),
                        raw_fragment!("; "), condition,
                        raw_fragment!("; {item}{step} )); do")
                    ),
                    BlockFragment::new(vec![raw_fragment!("{}+=(\"${{{item}}}\")", array.get_name())], true).to_frag(),
                    fragments!("done"),
                ],
                known_bounds.is_none(),
            )
            .to_frag()
        };
        let statements = match known_bounds {
            Some((from, to)) if from > to => vec![count(">", "--")],
            Some(_) => vec![count("<", "++")],
            // The direction depends on the values
            None => vec![
                fragments!("if (( ", from.clone(), " > ", to.clone(), " )); then"),
                count(">", "--"),
                fragments!("else"),
                count("<", "++"),
                fragments!("fi"),
            ],
        };
        meta.stmt_queue.extend(statements);
        array.to_frag()
    }
}

impl Range {
    /// Stores a bound that is known only at runtime, because it is used several times
    fn store_bound(meta: &mut TranslateMetadata, name: &str, bound: &Expr) -> FragmentKind {
        let value = bound.translate(meta);
        let stmt = VarStmtFragment::new(name, Type::Int, value).with_global_id(meta.gen_value_id());
        meta.push_ephemeral_variable(stmt).with_math_var(true).to_frag()
    }

    pub fn get_array_index(&self, meta: &mut TranslateMetadata) -> (FragmentKind, FragmentKind) {
        if let Some(from) = self.from.get_integer_value() {
            if let Some(to) = self.to.get_integer_value() {
                // Cap the lower bound at zero.
                let offset = max(from, 0);
                // Compute length in i128 to handle inclusive `isize::MAX` without overflow;
                // clamp to [0, i32::MAX] since ksh returns nothing for lengths above 32 bits.
                let length = (to as i128 - offset as i128 + i128::from(!self.neq))
                    .clamp(0, i32::MAX as i128);
                return (
                    RawFragment::from(offset.to_string()).to_frag(),
                    RawFragment::from(length.to_string()).to_frag(),
                );
            }
        }
        // Make the upper bound exclusive.
        let upper = {
            let upper_id = meta.gen_value_id();
            let mut upper_val = self.to.translate(meta);
            if !self.neq {
                upper_val =
                    ArithmeticFragment::new(Some(upper_val), ArithOp::Add, Some(fragments!("1")))
                        .to_frag();
            }
            let upper_var_stmt =
                VarStmtFragment::new("slice_upper", Type::Int, upper_val).with_global_id(upper_id);
            meta.push_ephemeral_variable(upper_var_stmt).to_frag()
        };

        // Cap the lower bound at zero.
        let offset = {
            let offset_id = meta.gen_value_id();
            let offset_val = self.from.translate(meta);
            let offset_var_stmt = VarStmtFragment::new("slice_offset", Type::Int, offset_val)
                .with_global_id(offset_id);
            let offset_var_expr = meta.push_ephemeral_variable(offset_var_stmt).to_frag();
            let offset_cap = fragments!(
                "$((",
                offset_var_expr.clone().with_quotes(false).with_math_var(true),
                " > 0 ? ",
                offset_var_expr.with_quotes(false).with_math_var(true),
                " : 0))"
            );
            let offset_var_stmt = VarStmtFragment::new("slice_offset", Type::Int, offset_cap)
                .with_global_id(offset_id);
            meta.push_ephemeral_variable(offset_var_stmt).to_frag()
        };

        // Cap the slice length at zero.
        let length = {
            let length_id = meta.gen_value_id();
            let length_val =
                ArithmeticFragment::new(Some(upper), ArithOp::Sub, Some(offset.clone())).to_frag();
            let length_var_stmt = VarStmtFragment::new("slice_length", Type::Int, length_val)
                .with_global_id(length_id);
            let length_var_expr = meta.push_ephemeral_variable(length_var_stmt).to_frag();
            let length_cap = fragments!(
                "$((",
                length_var_expr.clone().with_quotes(false).with_math_var(true),
                " > 0 ? ",
                length_var_expr.with_quotes(false).with_math_var(true),
                " : 0))"
            );
            let length_var_stmt = VarStmtFragment::new("slice_length", Type::Int, length_cap)
                .with_global_id(length_id);
            meta.push_ephemeral_variable(length_var_stmt).to_frag()
        };

        (offset, length)
    }
}

crate::impl_documentation_noop!(Range);

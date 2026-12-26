use crate::raw_fragment;
use crate::modules::expression::expr::Expr;
use crate::modules::prelude::*;
use crate::modules::types::{Type, Typed};
use heraclitus_compiler::prelude::*;

use super::TypeOp;

use std::collections::HashMap;

use crate::modules::expression::expr::ExprType;
use crate::modules::expression::BoolAnalysis;

#[derive(Debug, Clone)]
pub struct Is {
    expr: Box<Expr>,
    kind: Type,
}

impl Is {
    /// Checks if every value of the expression's type is also a value of the tested type
    fn is_always_true(&self) -> bool {
        Self::is_subtype(&self.expr.get_type(), &self.kind)
    }

    /// Stricter than `Type::is_subseteq_of`, which follows assignment rules and lets `[]` stand
    /// for any array. A generic type stands for an unknown type here, so it only matches itself.
    fn is_subtype(current: &Type, tested: &Type) -> bool {
        match (current, tested) {
            (current, tested) if current == tested => true,
            (Type::Int, Type::Num) => true,
            (Type::Array(current), Type::Array(tested)) => Self::is_subtype(current, tested),
            (Type::Union(types), tested) => types.iter().all(|kind| Self::is_subtype(kind, tested)),
            (current, Type::Union(types)) => types.iter().any(|kind| Self::is_subtype(current, kind)),
            _ => false,
        }
    }

    pub fn analyze_control_flow(&self) -> BoolAnalysis {
        let expr_type = self.expr.get_type();
        let has_side_effects = self.expr.analyze_control_flow().has_side_effects;

        // If the type is the same or narrower, it's always true
        if self.is_always_true() {
            return BoolAnalysis { known_value: Some(true), has_side_effects, ..BoolAnalysis::default() };
        }

        // If types cannot possibly intersect, it's always false
        if !expr_type.can_intersect(&self.kind) {
            return BoolAnalysis { known_value: Some(false), has_side_effects, ..BoolAnalysis::default() };
        }

        BoolAnalysis { has_side_effects, ..BoolAnalysis::default() }
    }

    pub fn extract_facts(&self) -> (HashMap<String, Type>, HashMap<String, Type>) {
        if let Some(ExprType::VariableGet(var)) = &self.expr.value {
            let mut true_facts = HashMap::new();
            // Keep the current type if it's already narrower than the tested one
            let type_true = if self.is_always_true() {
                self.expr.get_type()
            } else {
                self.kind.clone()
            };
            true_facts.insert(var.name.used.clone(), type_true);

            let mut false_facts = HashMap::new();
            // Calculate false facts (narrowing in else branch)
            if let Some(type_false) = self.expr.get_type().exclude(&self.kind) {
                false_facts.insert(var.name.used.clone(), type_false);
            }

            return (true_facts, false_facts);
        }
        (HashMap::new(), HashMap::new())
    }
}

impl Typed for Is {
    fn get_type(&self) -> Type {
        Type::Bool
    }
}

impl TypeOp for Is {
    fn set_left(&mut self, left: Expr) {
        *self.expr = left;
    }

    fn set_right(&mut self, right: Type) {
        self.kind = right;
    }

    fn parse_operator(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        token(meta, "is")?;
        Ok(())
    }
}

impl SyntaxModule<ParserMetadata> for Is {
    syntax_name!("Is");

    fn new() -> Self {
        Is {
            expr: Box::new(Expr::new()),
            kind: Type::default(),
        }
    }

    fn parse(&mut self, _meta: &mut ParserMetadata) -> SyntaxResult {
        Ok(())
    }
}

impl TypeCheckModule for Is {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.expr.typecheck(meta)
    }
}

impl TranslateModule for Is {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        // The check never reads the value, but calls and commands still have to run
        if self.expr.analyze_control_flow().has_side_effects {
            self.expr.translate(meta);
        }
        if self.is_always_true() {
            raw_fragment!("1")
        } else {
            raw_fragment!("0")
        }
    }
}

crate::impl_documentation_noop!(Is);

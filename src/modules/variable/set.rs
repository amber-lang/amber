use super::{
    handle_index_accessor, handle_variable_reference, prevent_constant_mutation,
    validate_index_accessor, variable_name_extensions,
};
use crate::modules::{SymbolName, prelude::*};
use crate::modules::types::{Type, Typed};
use crate::translate::fragments::interpolable::InterpolablePart;
use crate::translate::fragments::var_expr::VarIndexValue;
use crate::utils::{ParserMetadata, TranslateMetadata};
use crate::{fragments, raw_fragment};
use crate::{modules::expression::expr::Expr, translate::module::TranslateModule};
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone)]
pub struct VariableSet {
    name: SymbolName,
    pub expr: Box<Expr>,
    global_id: Option<usize>,
    index: Option<Box<Expr>>,
    is_ref: bool,
    var_type: Type,
    tok: Option<Token>,
}

impl SyntaxModule<ParserMetadata> for VariableSet {
    syntax_name!("Variable Set");

    fn new() -> Self {
        VariableSet {
            name: SymbolName::default(),
            expr: Box::new(Expr::new()),
            global_id: None,
            index: None,
            is_ref: false,
            var_type: Type::Null,
            tok: None,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.tok = meta.get_current_token();
        self.name.used = variable(meta, variable_name_extensions())?;
        self.index = handle_index_accessor(meta, false)?.map(Box::new);

        token(meta, "=")?;
        syntax(meta, &mut *self.expr)?;
        Ok(())
    }
}

impl TypeCheckModule for VariableSet {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.expr.typecheck(meta)?;
        if let Some(index) = &mut self.index {
            index.typecheck(meta)?;
        }

        let variable = handle_variable_reference(meta, &self.tok, &self.name.used)?;
        self.global_id = variable.global_id;
        self.name.clone_from(&variable.name);
        self.is_ref = variable.is_ref;
        self.var_type = variable.kind.clone();
        prevent_constant_mutation(meta, &self.tok, &self.name.used, variable.is_const)?;
        meta.mark_var_modified(&self.name.used);

        if let Some(ref index_expr) = self.index {
            if !matches!(variable.kind, Type::Array(_) | Type::Text) {
                let left_type = variable.kind.clone();
                return error!(
                    meta,
                    self.tok.clone(),
                    format!("Cannot assign a value to an index of a variable of type '{left_type}', expected an array or 'Text'")
                );
            }

            // Validate the index type (must be integer, not range, for assignment)
            validate_index_accessor(
                meta,
                index_expr,
                false,
                PositionInfo::from_token(meta, self.tok.clone()),
            )?;
        }

        let expr_type = self.expr.get_type();

        if self.index.is_some() {
            if self.var_type == Type::Text && expr_type != Type::Text {
                let pos = self.expr.get_position();
                return error_pos!(
                    meta,
                    pos,
                    format!("Cannot replace a character of a text with a value of type '{expr_type}'")
                );
            }
            if let Type::Array(kind) = &self.var_type {
                // Handle type inference
                if **kind == Type::Generic {
                    let new_type = Type::array_of(expr_type.clone());
                    meta.update_var_type(&self.name.used, new_type.clone());
                    self.var_type = new_type;
                    return Ok(());
                }

                if !expr_type.is_allowed_in(kind) {
                    let tok = self.expr.get_position();
                    return error_pos!(
                        meta,
                        tok,
                        format!(
                            "Cannot assign value of type '{expr_type}' to an array of '{kind}'"
                        )
                    );
                }
            }
        } else {
            // Check for type inference
            if let (Type::Array(inner_var), Type::Array(inner_right)) = (&self.var_type, &expr_type)
            {
                if **inner_var == Type::Generic && **inner_right != Type::Generic {
                    meta.update_var_type(&self.name.used, expr_type.clone());
                    self.var_type = expr_type;
                    return Ok(());
                }
            }

            if !expr_type.is_allowed_in(&self.var_type) {
                let tok = self.expr.get_position();
                return error_pos!(
                    meta,
                    tok,
                    format!(
                        "Cannot assign value of type '{expr_type}' to a variable of type '{}'",
                        self.var_type
                    )
                );
            }
        }

        Ok(())
    }
}

impl VariableSet {
    /// Builds the text again with one character replaced: `text="${text:0:i}c${text:i + 1}"`
    fn translate_text_index(&self, meta: &mut TranslateMetadata, index: &Expr) -> FragmentKind {
        let text = VarExprFragment::new(&self.name.declared, Type::Text)
            .with_global_id(self.global_id)
            .with_ref(self.is_ref)
            .with_quotes(false);

        // Runs before the new value, because a call in the value can change the variables of the index
        let literal = index.get_integer_value().filter(|value| *value >= 0);
        let index = literal.is_none().then(|| {
            let id = meta.gen_value_id();
            let value = index.translate(meta).with_quotes(false);
            let stmt = VarStmtFragment::new("text_index", Type::Int, value).with_global_id(id);
            (id, meta.push_ephemeral_variable(stmt).with_quotes(false).to_frag())
        });
        let value = self.expr.translate(meta);

        let (start, end) = match (literal, index) {
            (None, Some((id, index))) => {
                // Count a negative index from the end of the text. The new value can come from
                // a function that changes the text, so its length is read after the call.
                let length = text.clone().with_length_getter(true).to_frag();
                let position = fragments!("$(( ", index.clone(), " < 0 ? ", index.clone(), " + ", length, " : ", index, " ))");
                let stmt = VarStmtFragment::new("text_index", Type::Int, position).with_global_id(id);
                let index = meta.push_ephemeral_variable(stmt).with_quotes(false).to_frag();
                // An index before the start of the text puts the value at the start
                let start = fragments!("$(( ", index.clone(), " < 0 ? 0 : ", index.clone(), " ))");
                let end = fragments!("$(( ", index.clone(), " < 0 ? 0 : ", index, " + 1 ))");
                (start, end)
            }
            (literal, _) => {
                // Ksh reads an index as a 32-bit number
                let value = literal.unwrap_or_default().min(i32::MAX as isize - 1);
                (raw_fragment!("{value}"), raw_fragment!("{}", value + 1))
            }
        };

        let before = text.clone().with_index_by_value(VarIndexValue::Range(raw_fragment!("0"), start));
        let after = text.with_index_by_value(VarIndexValue::Range(end, FragmentKind::Empty));
        let value = InterpolableFragment::new(
            vec![
                InterpolablePart::Interp(before.to_frag()),
                InterpolablePart::Interp(value.with_quotes(false)),
                InterpolablePart::Interp(after.to_frag()),
            ],
            InterpolableRenderType::StringLiteral,
        );
        VarStmtFragment::new(&self.name.declared, Type::Text, value.to_frag())
            .with_global_id(self.global_id)
            .with_ref(self.is_ref)
            .to_frag()
    }
}

impl TranslateModule for VariableSet {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        if let Some(index) = self.index.as_ref().filter(|_| self.var_type == Type::Text) {
            return self.translate_text_index(meta, index);
        }
        let index = self.index.as_ref().map(|v| v.translate(meta));
        let expr = self.expr.translate(meta);
        VarStmtFragment::new(&self.name.declared, self.expr.get_type(), expr)
            .with_global_id(self.global_id)
            .with_ref(self.is_ref)
            .with_index(index)
            .to_frag()
    }
}

crate::impl_documentation_noop!(VariableSet);

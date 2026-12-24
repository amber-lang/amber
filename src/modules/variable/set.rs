use super::{
    handle_index_accessor, handle_variable_reference, prevent_constant_mutation,
    validate_index_accessor, variable_name_extensions,
};
use crate::modules::types::{Type, Typed};
use crate::modules::{prelude::*, SymbolName};
use crate::translate::{
    array,
    fragments::var_expr::{format_position, VarIndexValue},
};
use crate::utils::{ParserMetadata, TranslateMetadata};
use crate::{modules::expression::expr::Expr, translate::module::TranslateModule};
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone)]
pub struct VariableSet {
    name: SymbolName,
    pub expr: Box<Expr>,
    global_id: Option<usize>,
    indices: Vec<Expr>,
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
            indices: vec![],
            is_ref: false,
            var_type: Type::Null,
            tok: None,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.tok = meta.get_current_token();
        self.name.used = variable(meta, variable_name_extensions())?;
        while let Some(index) = handle_index_accessor(meta)? {
            self.indices.push(index);
        }

        token(meta, "=")?;
        syntax(meta, &mut *self.expr)?;
        Ok(())
    }
}

impl TypeCheckModule for VariableSet {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.expr.typecheck(meta)?;
        for index in &mut self.indices {
            index.typecheck(meta)?;
        }

        let variable = handle_variable_reference(meta, &self.tok, &self.name.used)?;
        self.global_id = variable.global_id;
        self.name.clone_from(&variable.name);
        self.is_ref = variable.is_ref;
        self.var_type = variable.kind.clone();
        prevent_constant_mutation(meta, &self.tok, &self.name.used, variable.is_const)?;
        meta.mark_var_modified(&self.name.used);

        let mut target = &mut self.var_type;
        for index in &self.indices {
            let Type::Array(inner) = target else {
                return error!(
                    meta,
                    self.tok.clone(),
                    format!("Cannot assign a value to an index of a non-array variable of type '{target}'")
                );
            };
            validate_index_accessor(
                meta,
                index,
                false,
                PositionInfo::from_token(meta, self.tok.clone()),
            )?;
            target = inner;
        }

        let expr_type = self.expr.get_type();
        if !expr_type.is_allowed_in(target) {
            let destination = if self.indices.is_empty() {
                format!("a variable of type '{target}'")
            } else {
                format!("an array of '{target}'")
            };
            return error_pos!(
                meta,
                self.expr.get_position(),
                format!("Cannot assign value of type '{expr_type}' to {destination}")
            );
        }
        if target.has_generic() && expr_type.is_subset_of(target) {
            *target = expr_type;
            meta.update_var_type(&self.name.used, self.var_type.clone());
        }
        Ok(())
    }
}

impl TranslateModule for VariableSet {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let mut target = VarExprFragment::new(&self.name.declared, self.var_type.clone())
            .with_global_id(self.global_id)
            .with_ref(self.is_ref);
        let Some((last, indices)) = self.indices.split_last() else {
            return VarStmtFragment::new(
                &target.name,
                self.expr.get_type(),
                self.expr.translate(meta),
            )
            .with_global_id(target.global_id)
            .with_ref(target.is_ref)
            .to_frag();
        };

        // Read each parent once. Retain the subscript for writing the
        // modified child back, even when evaluating the RHS changes it.
        let mut parents = Vec::new();
        for index in indices {
            let value = index.translate(meta);
            let key = VarStmtFragment::new("AMBER_INDEX", Type::Int, value)
                .with_global_id(meta.gen_value_id());
            let key = meta.push_ephemeral_variable(key).to_frag();
            let Type::Array(kind) = &target.kind else {
                unreachable!()
            };
            let mut item = target
                .clone()
                .with_index_by_value(VarIndexValue::Index(key.clone()))
                .with_index_pos(format_position(index.position.as_ref()));
            item.kind = Type::Text;
            let FragmentKind::VarExpr(child) = array::unpack(meta, item.to_frag(), kind) else {
                unreachable!()
            };
            parents.push((target, key));
            target = child;
        }

        let index = last.translate(meta);
        let value = self.expr.translate(meta);
        let value = array::pack(meta, value, &self.expr.kind);
        let mut write = Self::write_element(&target, index, value);
        if parents.is_empty() {
            return write;
        }

        // Keep the writes together so a failed RHS skips the entire update.
        let (steps, ()) = meta.capture_stmt_queue(|meta| {
            while let Some((parent, key)) = parents.pop() {
                meta.stmt_queue.push_back(write);
                let value = array::pack(meta, target.clone().to_frag(), &target.kind);
                write = Self::write_element(&parent, key, value);
                target = parent;
            }
            meta.stmt_queue.push_back(write);
        });
        BlockFragment::new(steps, false).to_frag()
    }
}

impl VariableSet {
    fn write_element(
        target: &VarExprFragment,
        index: FragmentKind,
        value: FragmentKind,
    ) -> FragmentKind {
        VarStmtFragment::new(&target.name, Type::Text, value)
            .with_global_id(target.global_id)
            .with_ref(target.is_ref)
            .with_index(index)
            .to_frag()
    }
}

crate::impl_documentation_noop!(VariableSet);

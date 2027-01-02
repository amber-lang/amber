use crate::modules::expression::expr::{Expr, ExprType};
use crate::modules::prelude::*;
use crate::modules::typecheck::TypeCheckModule;
use crate::modules::types::{Type, Typed};
use crate::modules::variable::{validate_index_accessor, variable_name_extensions};
use crate::translate::fragments::var_stmt::VarStmtFragment;
use crate::translate::module::TranslateModule;
use crate::utils::{ParserMetadata, TranslateMetadata};
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone)]
pub struct Access {
    pub left: Box<Expr>,
    pub index: Box<Expr>,
    pub kind: Type,
}

impl Typed for Access {
    fn get_type(&self) -> Type {
        match (&self.index.value, &self.kind) {
            // A range takes a part of the array
            (Some(ExprType::Range(_)), kind) => kind.clone(),
            (_, Type::Array(item_type)) => *item_type.clone(),
            (_, kind) => kind.clone(),
        }
    }
}

impl Default for Access {
    fn default() -> Self {
        Access {
            left: Box::new(Expr::new()),
            index: Box::new(Expr::new()),
            kind: Type::Null,
        }
    }
}

impl Access {
    pub fn set_left(&mut self, left: Expr) {
        *self.left = left;
    }

    pub fn parse_operator(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        // Check if it's a destructuring assignment
        if self.is_destruct(meta) {
            return Err(Failure::Quiet(PositionInfo::from_token(
                meta,
                meta.get_current_token(),
            )));
        }
        token(meta, "[")?;
        Ok(())
    }

    fn is_destruct(&self, meta: &mut ParserMetadata) -> bool {
        let index = meta.get_index();
        if token(meta, "[").is_err() {
            meta.set_index(index);
            return false;
        }
        loop {
            if variable(meta, variable_name_extensions()).is_err() {
                meta.set_index(index);
                return false;
            }
            if token(meta, ",").is_err() {
                if token(meta, "]").is_ok() {
                    break;
                } else {
                    meta.set_index(index);
                    return false;
                }
            }
        }
        if token(meta, "=").is_err() {
            meta.set_index(index);
            return false;
        }
        meta.set_index(index);
        true
    }
}

impl SyntaxModule<ParserMetadata> for Access {
    syntax_name!("Access");

    fn new() -> Self {
        Access::default()
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        syntax(meta, &mut *self.index)?;
        token(meta, "]")?;
        Ok(())
    }
}

impl TypeCheckModule for Access {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.left.typecheck(meta)?;
        self.kind = self.left.get_type();

        let pos = self.left.get_position();
        if !self.kind.is_allowed_in(&Type::array_of(Type::Generic)) {
            return error_pos!(
                meta,
                pos,
                format!(
                    "Cannot index a non-array expression of type '{}'",
                    self.kind
                )
            );
        }

        self.index.typecheck(meta)?;
        validate_index_accessor(meta, &self.index, true, pos)?;
        Ok(())
    }
}

impl TranslateModule for Access {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let mut var = match self.left.translate(meta) {
            FragmentKind::VarExpr(var) => var,
            // Only a variable can have an index
            value => {
                let id = meta.gen_value_id();
                let stmt = VarStmtFragment::new("access", self.left.get_type(), value)
                    .with_global_id(id);
                meta.push_ephemeral_variable(stmt)
            }
        };
        var.kind = self.get_type();
        var.with_index_by_expr(meta, *self.index.clone()).to_frag()
    }
}

crate::impl_documentation_noop!(Access);

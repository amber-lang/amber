use crate::modules::expression::expr::{Expr, ExprType};
use crate::modules::prelude::*;
use crate::modules::typecheck::TypeCheckModule;
use crate::modules::types::{Type, Typed};
use crate::modules::variable::{validate_index_accessor, variable_name_extensions};
use crate::translate::array;
use crate::translate::module::TranslateModule;
use crate::utils::{ParserMetadata, TranslateMetadata};
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone)]
pub struct Access {
    pub left: Box<Expr>,
    pub index: Box<Option<Expr>>,
    pub kind: Type,
}

impl Typed for Access {
    fn get_type(&self) -> Type {
        if let Some(index) = self.index.as_ref() {
            match (&index.value, &self.kind) {
                (Some(ExprType::Range(_)), _) => self.kind.clone(),
                (Some(_), Type::Array(item_type)) => *item_type.clone(),
                _ => self.kind.clone(),
            }
        } else {
            self.kind.clone()
        }
    }
}

impl Default for Access {
    fn default() -> Self {
        Access {
            left: Box::new(Expr::new()),
            index: Box::new(None),
            kind: Type::Null,
        }
    }
}

impl Access {
    pub fn new() -> Self {
        Access::default()
    }

    /// Return the stored word, including for a flat row inside a collection.
    pub fn read_stored(&self, meta: &mut TranslateMetadata) -> Option<FragmentKind> {
        let index = self.index.as_ref().as_ref()?;
        let root = array::handle(meta, &self.left)?;
        let kind = self.get_type();
        if let Some(ExprType::Range(range)) = &index.value {
            let (start, len) = range.get_array_index(meta);
            let mode = if kind.is_handle() { "share" } else { "read" };
            array::call(
                meta,
                "array_slice",
                vec![root, start, len, RawFragment::new(mode).to_frag()],
            );
            let stored = if kind.is_native_array() {
                Type::Int
            } else {
                kind
            };
            return Some(array::capture(meta, "AMBER_ID", stored));
        }
        let key = index.translate_eval(meta, false);
        array::call(meta, "array_get", vec![root, key, array::location(index)]);
        let stored = if kind.is_native_array() {
            Type::Int
        } else {
            kind
        };
        Some(array::capture(meta, "AMBER_VALUE", stored))
    }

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
        Access::new()
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        let mut index = Expr::new();
        syntax(meta, &mut index)?;
        token(meta, "]")?;
        *self.index = Some(index);
        Ok(())
    }
}

impl TypeCheckModule for Access {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.left.typecheck(meta)?;
        self.kind = self.left.get_type();

        if let Some(ref mut index_expr) = self.index.as_mut() {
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

            index_expr.typecheck(meta)?;
            validate_index_accessor(meta, index_expr, true, pos)?;
        }

        Ok(())
    }
}

impl TranslateModule for Access {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        if let Some(value) = self.read_stored(meta) {
            return array::materialize(meta, value, &self.get_type());
        }
        let left_frag = self.left.translate(meta);
        let mut var = match left_frag {
            FragmentKind::VarExpr(var) if var.index.is_none() => var,
            // A slice must be materialized before applying another subscript.
            value => {
                let id = meta.gen_value_id();
                let stmt =
                    VarStmtFragment::new("access", self.left.get_type(), value).with_global_id(id);
                meta.push_ephemeral_variable(stmt)
            }
        };
        let kind = self.get_type();
        var = var.with_index_by_expr(meta, *self.index.clone());
        var.kind = kind;
        var.to_frag()
    }
}

crate::impl_documentation_noop!(Access);

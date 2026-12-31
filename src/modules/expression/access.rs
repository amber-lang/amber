use crate::modules::expression::expr::{Expr, ExprType};
use crate::modules::prelude::*;
use crate::modules::typecheck::TypeCheckModule;
use crate::modules::types::{Type, Typed};
use crate::modules::variable::{validate_index_accessor, variable_name_extensions};
use crate::translate::fragments::var_expr::{format_position, VarIndexValue};
use crate::translate::module::TranslateModule;
use crate::utils::{ParserMetadata, TranslateMetadata};
use crate::{fragments, raw_fragment};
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
            if self.kind != Type::Text && !self.kind.is_allowed_in(&Type::array_of(Type::Generic)) {
                return error_pos!(
                    meta,
                    pos,
                    format!("Cannot index an expression of type '{}'", self.kind)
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
        let left_frag = self.left.translate(meta);
        if let (Type::Text, Some(index)) = (&self.kind, self.index.as_ref()) {
            let text = text_variable(meta, left_frag);
            return match &index.value {
                Some(ExprType::Range(range)) => {
                    let (offset, length) = range.get_array_index(meta);
                    text.with_index_by_value(VarIndexValue::Range(offset, length))
                }
                _ => {
                    let offset = TextIndex::capture(meta, index).checked_offset(meta, &text);
                    text.with_char_index(offset)
                }
            }
            .to_frag();
        }
        match left_frag {
            FragmentKind::VarExpr(mut var) => {
                var.kind = self.get_type();
                var.with_index_by_expr(meta, *self.index.clone()).to_frag()
            }
            _ => {
                let id = meta.gen_value_id();
                let name = format!("access_{id}");
                let stmt = VarStmtFragment::new(&name, self.left.get_type(), left_frag)
                    .with_ephemeral(true);
                meta.stmt_queue.push_back(stmt.clone().to_frag());
                let mut var = VarExprFragment::from_stmt(&stmt);
                var.kind = self.get_type();
                var.with_index_by_expr(meta, *self.index.clone()).to_frag()
            }
        }
    }
}

crate::impl_documentation_noop!(Access);

// A substring needs a plain scalar. Materialize references, expressions and
// previous accesses so chaining a slice never overwrites an earlier index.
pub fn text_variable(meta: &mut TranslateMetadata, value: FragmentKind) -> VarExprFragment {
    match value {
        FragmentKind::VarExpr(var)
            if var.kind == Type::Text
                && var.render_type == VarRenderType::BashValue
                && var.is_plain_variable() =>
        {
            var
        }
        value => {
            let id = meta.gen_value_id();
            meta.push_ephemeral_variable(
                VarStmtFragment::new("AMBER_TEXT", Type::Text, value).with_global_id(id),
            )
        }
    }
}

enum TextPosition {
    Literal(isize),
    Dynamic(VarExprFragment),
}

pub struct TextIndex {
    pos: TextPosition,
    location: String,
}

impl TextIndex {
    // Capture the index before the replacement expression can change it.
    pub fn capture(meta: &mut TranslateMetadata, index: &Expr) -> Self {
        let pos = match index.get_integer_value() {
            Some(value) => TextPosition::Literal(value),
            None => {
                let value = index.translate(meta);
                let id = meta.gen_value_id();
                TextPosition::Dynamic(meta.push_ephemeral_variable(
                    VarStmtFragment::new("AMBER_INDEX", Type::Int, value).with_global_id(id),
                ))
            }
        };
        let location = format_position(index.position.as_ref()).unwrap_or_else(|| "unknown".into());
        Self { pos, location }
    }

    // Normalize and check against the text as it exists at the time of access.
    pub fn checked_offset(
        &self,
        meta: &mut TranslateMetadata,
        text: &VarExprFragment,
    ) -> FragmentKind {
        let len = text
            .clone()
            .with_length_getter(true)
            .with_quotes(false)
            .to_frag();
        let location = crate::compiler::escape_shell_arg(&self.location);
        let (condition, offset) = match &self.pos {
            TextPosition::Literal(i) if *i >= 0 => (
                fragments!(raw_fragment!("{i} < "), len),
                raw_fragment!("{i}"),
            ),
            TextPosition::Literal(i) => (
                fragments!(len.clone(), raw_fragment!(" + ({i}) >= 0")),
                fragments!("$((", len, raw_fragment!(" + ({i})))")),
            ),
            TextPosition::Dynamic(pos) => {
                let name = pos.clone().with_math_var(true).to_frag();
                meta.stmt_queue.push_back(fragments!(
                    "if (( ",
                    name.clone(),
                    " < 0 )); then (( ",
                    name.clone(),
                    " += ",
                    len.clone(),
                    " )) || true; fi"
                ));
                (
                    fragments!(name.clone(), " >= 0 && ", name, " < ", len),
                    pos.clone().to_frag(),
                )
            }
        };
        meta.stmt_queue.push_back(fragments!(
            "(( ",
            condition,
            raw_fragment!(" )) || {{ echo \"Index out of bounds (at {location})\" >&2; exit 1; }}")
        ));
        offset
    }

    pub fn suffix_offset(&self, offset: FragmentKind) -> FragmentKind {
        if let TextPosition::Literal(i) = self.pos {
            if i >= 0 {
                return raw_fragment!("{}", i.saturating_add(1));
            }
        }
        fragments!("$((", offset.with_quotes(false), " + 1))")
    }
}

use crate::modules::expression::expr::Expr;
use crate::modules::expression::unop::UnOp;

use crate::modules::prelude::*;
use crate::modules::typecheck::TypeCheckModule;
use crate::modules::types::{Type, Typed};
use crate::translate::module::TranslateModule;
use crate::utils::{ParserMetadata, TranslateMetadata};
use amber_meta::AutoKeyword;
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "len"]
#[kind = "builtin_expr"]
pub struct Len {
    value: Box<Expr>,
}

impl Typed for Len {
    fn get_type(&self) -> Type {
        Type::Int
    }
}

impl UnOp for Len {
    fn set_expr(&mut self, expr: Expr) {
        *self.value = expr;
    }

    fn parse_operator(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        let position = meta.get_index();
        token(meta, "len")?;
        let has_parens = meta.get_current_token().is_some_and(|tok| tok.word == "(");
        if !has_parens {
            let tok = meta.get_token_at(position);
            let warning = Message::new_warn_at_token(meta, tok)
                .message("Calling a builtin without parentheses is deprecated");
            meta.add_message(warning);
        }
        Ok(())
    }
}

impl SyntaxModule<ParserMetadata> for Len {
    syntax_name!("Length");

    fn new() -> Self {
        Len {
            value: Box::new(Expr::new()),
        }
    }

    fn parse(&mut self, _meta: &mut ParserMetadata) -> SyntaxResult {
        Ok(())
    }
}

impl TypeCheckModule for Len {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        // Typecheck the expression first
        self.value.typecheck(meta)?;

        let accepted_types = Type::Union(vec![Type::Text, Type::array_of(Type::Generic)]);
        if !self.value.get_type().is_allowed_in(&accepted_types) {
            let msg = self
                .value
                .get_error_message(meta)
                .message("Length can only be applied to text or array types");
            return Err(Failure::Loud(msg));
        }
        Ok(())
    }
}

impl TranslateModule for Len {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        if self.value.kind.is_array() {
            if let Some(id) = crate::translate::array::handle(meta, &self.value) {
                crate::translate::array::call(meta, "array_length", vec![id]);
                return crate::translate::array::capture(meta, "AMBER_VALUE", Type::Int);
            }
        }
        let value = self.value.translate(meta);
        let id = meta.gen_value_id();
        let var_stmt =
            VarStmtFragment::new("__length", self.value.get_type(), value).with_global_id(id);
        meta.push_ephemeral_variable(var_stmt)
            .with_length_getter(true)
            .to_frag()
    }
}

crate::impl_documentation_noop!(Len);

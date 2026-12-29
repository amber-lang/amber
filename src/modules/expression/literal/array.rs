use crate::modules::expression::expr::Expr;
use crate::modules::prelude::*;
use crate::modules::skip_comments_and_newlines;
use crate::modules::types::{try_parse_type, Type, Typed};
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone)]
pub struct Array {
    exprs: Vec<Expr>,
    kind: Type,
}

impl Typed for Array {
    fn get_type(&self) -> Type {
        self.kind.clone()
    }
}

impl SyntaxModule<ParserMetadata> for Array {
    syntax_name!("Array");

    fn new() -> Self {
        Array {
            exprs: vec![],
            kind: Type::Generic,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        token(meta, "[")?;
        let tok = meta.get_current_token();
        if token(meta, "]").is_ok() {
            self.kind = Type::Array(Box::new(Type::Generic));
            return Ok(());
        }
        // A type must fill the entire literal. In particular, [[], [1]]
        // starts with an empty value, and [[]] contains one empty row.
        let start = meta.get_index();
        match try_parse_type(meta) {
            Ok(Type::Union(_)) => {
                return error!(meta, tok, "Arrays don't support mixed type values")
            }
            Ok(kind) if !kind.has_generic() && token(meta, "]").is_ok() => {
                self.kind = Type::array_of(kind);
                return Ok(());
            }
            Err(Failure::Loud(err)) => return Err(Failure::Loud(err)),
            _ => meta.set_index(start),
        }
        loop {
            // Skip comments and newlines
            if skip_comments_and_newlines(meta) {
                continue;
            }
            if token(meta, "]").is_ok() {
                break;
            }
            // Parse array value
            let mut value = Expr::new();
            syntax(meta, &mut value)?;
            let tok = meta.get_current_token();
            if token(meta, "]").is_ok() {
                self.exprs.push(value);
                break;
            }
            if token(meta, ",").is_ok() {
                self.exprs.push(value);
                continue;
            }
            return error!(meta, tok, "Expected ',' or ']' after array value");
        }
        if self.exprs.is_empty() {
            self.kind = Type::array_of(Type::Generic);
        }
        Ok(())
    }
}

impl TypeCheckModule for Array {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        let Some((first, rest)) = self.exprs.split_first_mut() else {
            // Empty arrays keep their explicit or generic type.
            return Ok(());
        };
        first.typecheck(meta)?;
        let mut element_type = first.get_type();
        for expr in rest {
            expr.typecheck(meta)?;
            let expr_type = expr.get_type();
            if expr_type == element_type {
                continue;
            }
            if let Some(inferred) = element_type.infer_array_type(&expr_type) {
                element_type = inferred;
            } else {
                return error_pos!(
                    meta,
                    expr.get_position(),
                    format!(
                        "Array elements must have the same type. Expected '{element_type}', found '{expr_type}'"
                    )
                );
            }
        }
        self.kind = Type::array_of(element_type);
        Ok(())
    }
}

impl TranslateModule for Array {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let id = meta.gen_value_id();
        let args = self
            .exprs
            .iter()
            .map(|expr| crate::translate::array::element(meta, expr))
            .collect::<Vec<FragmentKind>>();
        if self.kind.is_handle() {
            return crate::translate::array::create(meta, args, self.kind.clone());
        }
        let args = ListFragment::new(args).with_spaces().to_frag();
        let var_stmt = VarStmtFragment::new("array", self.kind.clone(), args).with_global_id(id);
        meta.push_ephemeral_variable(var_stmt).to_frag()
    }
}

crate::impl_documentation_noop!(Array);

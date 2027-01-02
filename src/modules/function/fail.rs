use crate::modules::expression::expr::Expr;
use crate::modules::prelude::FragmentKind;
use crate::modules::prelude::*;
use crate::modules::types::{Type, Typed};
use crate::translate::symbol_mangler::SymbolMangler;
use crate::translate::module::TranslateModule;
use crate::utils::metadata::{ParserMetadata, TranslateMetadata};
use crate::{fragments, raw_fragment};
use amber_meta::AutoKeyword;
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "fail"]
pub struct Fail {
    pub expr: Expr,
    pub code: String,
    pub is_main: bool,
}

impl Typed for Fail {
    fn get_type(&self) -> Type {
        self.expr.get_type()
    }
}

impl Fail {
    /// Shells keep only the last 8 bits of an exit code, so `256` would be a success like `0`
    fn check_exit_code(meta: &ParserMetadata, pos: PositionInfo, code: Option<isize>) -> SyntaxResult {
        match code {
            Some(0) => error_pos!(meta, pos => {
                message: "Exit code cannot be '0' in a fail statement",
                comment: "Zero code indicates success, not failure"
            }),
            Some(code) if code % 256 == 0 => error_pos!(meta, pos => {
                message: format!("Exit code cannot be '{code}' in a fail statement"),
                comment: "Exit codes go up to 255, and the shell would change this one to zero, which indicates success"
            }),
            _ => Ok(()),
        }
    }
}

impl SyntaxModule<ParserMetadata> for Fail {
    syntax_name!("Fail");

    fn new() -> Self {
        Fail {
            expr: Expr::new(),
            code: String::new(),
            is_main: false,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        token(meta, "fail")?;
        let tok = meta.get_current_token();
        if !meta.context.is_fun_ctx && !meta.context.is_main_ctx {
            return error!(meta, tok => {
                message: "Fail statement outside of function or main",
                comment: "Fail statements can only be used inside of functions or the main block"
            });
        }
        self.is_main = meta.context.is_main_ctx;
        match integer(meta, vec![]) {
            Ok(value) => {
                Self::check_exit_code(meta, PositionInfo::from_token(meta, tok), value.parse().ok())?;
                self.code = value;
            }
            Err(_) => {
                if syntax(meta, &mut self.expr).is_err() {
                    self.code = "1".to_string();
                }
            }
        }
        Ok(())
    }
}

impl TypeCheckModule for Fail {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        // Only check if we have an expression (not a code value)
        if self.code.is_empty() {
            self.expr.typecheck(meta)?;

            if self.expr.get_type() != Type::Int {
                let tok = meta.get_current_token();
                return error!(meta, tok => {
                    message: "Invalid exit code",
                    comment: "Fail status must be of type Int"
                });
            }

            Self::check_exit_code(meta, self.expr.get_position(), self.expr.get_integer_value())?;
        }
        Ok(())
    }
}

impl TranslateModule for Fail {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let translate = if self.code.is_empty() {
            self.expr.translate(meta)
        } else {
            raw_fragment!("{}", &self.code)
        };
        if self.is_main {
            fragments!("exit ", translate)
        } else {
            // Clean the return value if the function fails
            let fun = meta
                .fun_frag_sig
                .as_ref()
                .expect("Function name and return type not set");
            let stmt = VarStmtFragment::new(
                &SymbolMangler::return_name(&fun.name, fun.declaration_id, fun.variant_id),
                fun.return_type.clone(),
                fun.default_return(),
            );
            meta.stmt_queue.push_back(stmt.to_frag());
            fragments!("return ", translate)
        }
    }
}

crate::impl_documentation_noop!(Fail);

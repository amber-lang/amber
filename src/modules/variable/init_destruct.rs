use heraclitus_compiler::prelude::*;
use std::collections::HashSet;

use super::{handle_identifier_name, variable_name_extensions};
use crate::modules::condition::failure_handler::FailureHandler;
use crate::modules::expression::expr::Expr;
use crate::modules::types::{Type, Typed};
use crate::modules::{handle_symbol_scope_declaration, prelude::*};
use crate::raw_fragment;
use crate::translate::fragments::var_expr::{format_position, VarIndexValue};
use crate::utils::cc_flags::{get_ccflag_by_name, get_ccflag_name, CCFlags};
use crate::utils::context::{VariableDecl, VariableDeclWarn};
use crate::utils::metadata::ParserMetadata;

#[derive(Debug, Clone)]
pub struct VariableInitDestruct {
    names: Vec<String>,
    pub expr: Box<Expr>,
    global_ids: Vec<Option<usize>>,
    is_const: bool,
    is_public: bool,
    toks: Vec<Option<Token>>,
    flags: HashSet<CCFlags>,
}

impl SyntaxModule<ParserMetadata> for VariableInitDestruct {
    syntax_name!("Variable Initialize Destructuring");

    fn new() -> Self {
        VariableInitDestruct {
            names: vec![],
            expr: Box::new(Expr::new()),
            global_ids: vec![],
            is_const: false,
            is_public: false,
            toks: vec![],
            flags: HashSet::new(),
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        while let Ok(flag) = token_by(meta, |val| val.starts_with("#[")) {
            self.flags
                .insert(get_ccflag_by_name(&flag[2..flag.len() - 1]));
        }

        if token(meta, "pub").is_ok() {
            self.is_public = true;
        }

        let keyword = token_by(meta, |word| ["let", "const"].contains(&word.as_str()))?;
        self.is_const = keyword == "const";

        if self.is_public && !self.is_const && !self.flags.contains(&CCFlags::AllowPublicMutable) {
            let flag = get_ccflag_name(CCFlags::AllowPublicMutable);
            return error!(meta, meta.get_current_token() => {
                message: "Public variables must be constants",
                comment: format!("Mutable public variables create shared global state.\nUse 'pub const' or add '#[{flag}]' to allow this.")
            });
        }

        token(meta, "[")?;
        loop {
            let tok = meta.get_current_token();
            let name = variable(meta, variable_name_extensions())?;
            self.names.push(name);
            self.toks.push(tok);

            if token(meta, ",").is_err() {
                break;
            }
        }
        if let Err(err) = token(meta, "]") {
            return error_pos!(
                meta,
                err.unwrap_quiet(),
                format!(
                    "Expected ']' after destructuring '{}'",
                    self.names.join(", ")
                )
            );
        }
        if let Err(err) = token(meta, "=") {
            return error_pos!(
                meta,
                err.unwrap_quiet(),
                format!(
                    "Expected '=' after destructuring '{}'",
                    self.names.join(", ")
                )
            );
        }
        syntax(meta, &mut *self.expr)?;
        Ok(())
    }
}

impl TypeCheckModule for VariableInitDestruct {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.expr.typecheck(meta)?;

        // Ensure the expression is an array of known type
        let inner_type = match self.expr.get_type() {
            Type::Array(inner) if *inner == Type::Generic => {
                let pos = self.expr.get_position();
                return error_pos!(meta, pos => {
                    message: "Cannot destructure array because its concrete type is unknown",
                    comment: "Please add an explicit type annotation to this array value before destructuring"
                });
            }
            Type::Array(inner) => *inner,
            _ => {
                let pos = self.expr.get_position();
                return error_pos!(
                    meta,
                    pos,
                    format!(
                        "Destructuring initialization requires an array type, but received '{}'",
                        self.expr.get_type()
                    )
                );
            }
        };

        for (name, tok) in self.names.iter().zip(self.toks.iter()) {
            handle_identifier_name(meta, name, tok)?;
            handle_symbol_scope_declaration(meta, name, tok)?;
            let var = VariableDecl::new(name.clone(), inner_type.clone())
                .with_warn(
                    VariableDeclWarn::from_token(meta, tok.clone())
                        .warn_when_unmodified(!self.is_const && !meta.is_global_scope())
                        .warn_when_unused(!meta.is_global_scope()),
                )
                .with_const(self.is_const)
                .with_public(self.is_public);
            self.global_ids.push(meta.add_var(var));
        }

        Ok(())
    }
}

impl VariableInitDestruct {
    pub fn translate(
        &self,
        meta: &mut TranslateMetadata,
        handler: Option<&FailureHandler>,
    ) -> FragmentKind {
        let expr = self.expr.translate(meta);
        let destructure = self.translate_destructure(meta, expr);
        let Some(handler) = handler else {
            return destructure;
        };
        // A failed operation leaves nothing to destructure, so the variables
        // are declared empty and destructured only on success
        let mut statements: Vec<FragmentKind> = (0..self.names.len())
            .map(|index| {
                self.declare_variable_fragment(meta, index, FragmentKind::Empty)
                    .to_frag()
            })
            .collect();
        statements.push(FailureHandler::translate_on_success(destructure));
        statements.push(handler.translate_check(meta));
        BlockFragment::new(statements, false).to_frag()
    }

    /// Stores the array in a temporary and declares a variable for each of its elements
    fn translate_destructure(&self, meta: &mut TranslateMetadata, expr: FragmentKind) -> FragmentKind {
        let temp_name = format!("array_destruct_{}", meta.gen_value_id());
        let (kind, expr) = if self.expr.kind.is_handle() {
            let items = crate::translate::array::snapshot(meta, expr, true);
            (items.kind.clone(), items.to_frag())
        } else {
            (self.expr.get_type(), expr)
        };
        let temp = VarStmtFragment::new(&temp_name, kind, expr)
            .with_local(meta.is_fun_ctx())
            .with_optimization_when_unused(false);
        let mut statements = vec![temp.clone().to_frag()];
        for index in 0..self.names.len() {
            let element = VarExprFragment::from_stmt(&temp)
                .with_index_by_value(VarIndexValue::Index(raw_fragment!("{index}")))
                .with_index_pos(self.position_of(index))
                .to_frag();
            let stmt = self.declare_variable_fragment(meta, index, element);
            statements.push(crate::translate::array::assign_element(meta, stmt));
        }
        BlockFragment::new(statements, false).to_frag()
    }

    /// Declares the variable at the given index with a value
    fn declare_variable_fragment(
        &self,
        meta: &TranslateMetadata,
        index: usize,
        value: FragmentKind,
    ) -> VarStmtFragment {
        let Type::Array(inner_type) = self.expr.get_type() else {
            unreachable!("Type of expression must be array in init descruct")
        };
        VarStmtFragment::new(&self.names[index], *inner_type, value)
            .with_global_id(self.global_ids[index])
            .with_local(meta.is_fun_ctx())
    }

    /// Position of the variable at the given index, reported when its element is out of bounds
    fn position_of(&self, index: usize) -> Option<String> {
        let token = self.toks[index].as_ref().unwrap();
        let position = PositionInfo::at_pos(
            self.expr.get_position().path.as_deref(),
            token.pos,
            token.start,
            token.word.chars().count(),
        );
        format_position(Some(&position))
    }
}

crate::impl_documentation_noop!(VariableInitDestruct);

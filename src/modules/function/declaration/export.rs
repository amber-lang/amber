use super::FunctionDeclaration;
use crate::modules::function::call::check::{resolve_function, resolve_variant};
use crate::modules::prelude::*;
use crate::modules::types::Type;
use crate::translate::fragments::{get_function_name, return_variable_name};
use crate::{fragments, raw_fragment};
use heraclitus_compiler::prelude::*;

impl FunctionDeclaration {
    /// Compiles the variant with the declared types for an exported function.
    /// Runs after all functions of the file are declared, so that the body can call each of them.
    pub fn typecheck_export(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        // Only the script itself exports functions, not the files that it imports
        if !self.is_exported || !meta.context.trace.is_empty() {
            return Ok(());
        }
        for param in &self.params {
            let is_supported = matches!(param.kind, Type::Text | Type::Int | Type::Num | Type::Bool);
            if param.is_ref || !is_supported {
                return error!(meta, param.token.clone() => {
                    message: format!("Argument '{}' of an exported function cannot be passed from the shell", param.name),
                    comment: "Use an argument of type 'Text', 'Int', 'Num' or 'Bool' that is not a reference"
                });
            }
        }
        let signature = resolve_function(meta, self.name_token.clone(), &self.name)?;
        let args = signature.declared_args();
        self.export = Some(resolve_variant(meta, &signature, &args, self.name_token.clone())?);
        Ok(())
    }

    /// Generates a function with the name from the source code. It prints the returned value.
    pub fn translate_export(&self, meta: &mut TranslateMetadata) -> Option<FragmentKind> {
        let export = self.export.as_ref()?;
        let name = &self.name;
        let mut body = vec![];

        let required = self.params.iter().filter(|param| !param.is_optional()).count();
        if required > 0 {
            body.push(raw_fragment!("if [ \"$#\" -lt {required} ]; then"));
            let message = format!("{name}: missing arguments, expected {required} but got $#");
            body.push(BlockFragment::new(vec![
                raw_fragment!("printf '%s\\n' \"{message}\" >&2"),
                raw_fragment!("return 2"),
            ], true).to_frag());
            body.push(raw_fragment!("fi"));
        }
        for (index, param) in self.params.iter().enumerate() {
            let Some(default) = &param.default else { continue };
            let (mut statements, value) =
                meta.capture_stmt_queue(|meta| default.translate(meta).with_quotes(true));
            statements.push(fragments!("set -- \"$@\" ", value));
            body.push(raw_fragment!("if [ \"$#\" -eq {index} ]; then"));
            body.push(BlockFragment::new(statements, true).to_frag());
            body.push(raw_fragment!("fi"));
        }

        let function = get_function_name(name, self.id, export.variant_id);
        if export.return_type == Type::Null {
            body.push(raw_fragment!("{function} \"$@\""));
        } else {
            body.push(raw_fragment!("{function} \"$@\" || return \"$?\""));
            let variable = return_variable_name(name, self.id, export.variant_id);
            let value = VarExprFragment::new(&variable, export.return_type.clone());
            let print = fragments!("printf '%s\\n' ", value.clone().to_frag());
            if export.return_type.is_array() {
                // One element per line, and nothing at all for an empty array
                let length = value.with_length_getter(true).with_quotes(false).to_frag();
                body.push(fragments!("[ \"", length, "\" -eq 0 ] || ", print));
            } else {
                body.push(print);
            }
        }

        Some(BlockFragment::new(vec![
            raw_fragment!("{name}() {{"),
            BlockFragment::new(body, true).to_frag(),
            raw_fragment!("}}\n"),
        ], false).to_frag())
    }
}

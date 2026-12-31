use super::{FunctionDeclaration, FunctionVariantId};
use crate::modules::function::call::check::{resolve_declared_variant, resolve_function};
use crate::modules::prelude::*;
use crate::modules::types::Type;
use crate::translate::fragments::function_call::FunctionCallFragment;
use crate::translate::symbol_mangler::{reserved_export_name, SymbolMangler};
use crate::{fragments, raw_fragment};
use heraclitus_compiler::prelude::*;

/// Match valid argument values before shell arithmetic can interpret them.
/// Uses `[.]` instead of `\.` so unquoted `[[ =~ ]]` behaves identically in Zsh.
fn valid_argument_pattern(kind: &Type) -> Option<&'static str> {
    match kind {
        Type::Int => Some("^-?(0|[1-9][0-9]*)$"),
        Type::Num => Some("^-?([0-9]+([.][0-9]*)?|[.][0-9]+)([eE][+-]?[0-9]+)?$"),
        Type::Bool => Some("^[01]$"),
        _ => None,
    }
}

impl FunctionDeclaration {
    /// Compiles the variant with the declared types for an exported function.
    pub fn typecheck_export(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        let target = meta.target.as_ref().expect("target set before typechecking");
        if reserved_export_name(&self.name, target.shell) {
            return error!(meta, self.name_token.clone() => {
                message: format!("Function '{}' cannot be exported, because the shell script already uses this name", self.name),
                comment: "Use another name for the exported function"
            });
        }
        for param in &self.params {
            let is_supported =
                matches!(param.kind, Type::Text | Type::Int | Type::Num | Type::Bool);
            if param.is_ref || !is_supported {
                return error!(meta, param.token.clone() => {
                    message: format!("Argument '{}' of an exported function cannot be passed from the shell", param.name),
                    comment: "Use an argument of type 'Text', 'Int', 'Num' or 'Bool' that is not a reference"
                });
            }
        }
        let signature = resolve_function(meta, self.name_token.clone(), &self.name)?;
        let export = resolve_declared_variant(meta, &signature, self.name_token.clone())?;
        if export.return_type.has_generic() {
            return error!(meta, self.name_token.clone() => {
                message: "Cannot infer the return type of an exported function",
                comment: "Declare the return type explicitly so the shell wrapper can print it"
            });
        }
        if let Type::Union(types) = &export.return_type {
            if types.iter().any(|ty| ty.is_array() || *ty == Type::Null) {
                return error!(
                    meta,
                    self.name_token.clone(),
                    "An exported function cannot return a union containing an array or Null"
                );
            }
        }
        self.export_variant = Some(export.variant_id);
        Ok(())
    }

    pub fn translate_export_wrapper(
        &self,
        meta: &mut TranslateMetadata,
        variant: FunctionVariantId,
        returns: &Type,
    ) -> FragmentKind {
        meta.has_exports = true;
        let mut body = meta.target.shell.shell_options();
        body.push(self.check_arity());
        self.check_arguments(&mut body);
        self.append_defaults(meta, &mut body);
        let call =
            FunctionCallFragment::new(&self.name, self.id, variant, vec![raw_fragment!("\"$@\"")]);
        body.push(fragments!(call.to_frag(), " || return \"$?\""));
        if *returns != Type::Null {
            let variable = SymbolMangler::return_name(&self.name, self.id, variant);
            body.push(print_result(&variable, returns));
        }
        FunctionDeclFragment::export(&self.name, BlockFragment::new(body, true).to_frag()).to_frag()
    }

    // Check if provided amount of arguments satisfies param length requirement
    fn check_arity(&self) -> FragmentKind {
        let required = self
            .params
            .iter()
            .filter(|param| !param.is_optional())
            .count();
        let total = self.params.len();
        let (condition, expected) = if required == total {
            (format!("[ \"$#\" -ne {total} ]"), total.to_string())
        } else if required == 0 {
            (format!("[ \"$#\" -gt {total} ]"), format!("0 to {total}"))
        } else {
            (
                format!("[ \"$#\" -lt {required} ] || [ \"$#\" -gt {total} ]"),
                format!("{required} to {total}"),
            )
        };
        let noun = if total == 1 && required == 1 {
            "argument"
        } else {
            "arguments"
        };
        let message = format!("{}: expected {expected} {noun}, got $#", self.name);
        argument_error(&condition, &message)
    }

    // Validate types of provided arguments
    fn check_arguments(&self, body: &mut Vec<FragmentKind>) {
        let name = &self.name;
        for (index, param) in self.params.iter().enumerate() {
            let Some(pattern) = valid_argument_pattern(&param.kind) else {
                continue;
            };
            let message = format!(
                "{name}: argument '{}' must be of type '{}'",
                param.name, param.kind
            );
            let position = index + 1;
            let valid = if param.kind == Type::Int {
                // After matching digits, verify the value fits in shell integer arithmetic.
                format!(
                    "{{ [[ \"${{{position}}}\" =~ {pattern} ]] && {{ [ \"${{{position}}}\" = \"-0\" ] || [ \"$((${{{position}}}))\" = \"${{{position}}}\" ]; }}; }} 2>/dev/null"
                )
            } else {
                format!("[[ \"${{{position}}}\" =~ {pattern} ]]")
            };
            let condition = if param.is_optional() {
                format!("[ \"$#\" -ge {position} ] && ! {valid}")
            } else {
                format!("! {valid}")
            };
            body.push(argument_error(&condition, &message));
        }
    }

    // Defaults are already typed. Evaluate them only after accepting the caller's arguments.
    fn append_defaults(&self, meta: &mut TranslateMetadata, body: &mut Vec<FragmentKind>) {
        for (index, param) in self.params.iter().enumerate() {
            let Some(default) = &param.default else {
                continue;
            };
            let (mut statements, value) = meta.capture_stmt_queue(|meta| default.translate(meta));
            let value = value.with_quotes(true).quote_conditions();
            // Materialize Text defaults into a scalar temporary so array-only interpolations
            // like `"{values}"` (`"${values[@]}"`) still append as a single positional argument.
            let value = if param.kind == Type::Text {
                let temp = VarStmtFragment::new("__AMBER_DEFAULT", Type::Text, value)
                    .with_local(true)
                    .with_global_id(meta.gen_value_id());
                let expr = VarExprFragment::from_stmt(&temp).to_frag();
                statements.push(temp.to_frag());
                expr
            } else {
                value
            };
            statements.push(fragments!("set -- \"$@\" ", value));
            body.push(raw_fragment!("if [ \"$#\" -eq {index} ]; then"));
            body.push(
                BlockFragment::new(statements, true)
                    .with_condition(true)
                    .to_frag(),
            );
            // The caller may have enabled errexit `set -e`. Allow Amber's own handlers
            // to process intermediate failures, just as in the function body.
            body.push(raw_fragment!("fi || return \"$?\""));
        }
    }
}

fn argument_error(condition: &str, message: &str) -> FragmentKind {
    BlockFragment::new(vec![
        raw_fragment!("if {condition}; then"),
        BlockFragment::new(vec![
                raw_fragment!("printf '%s\\n' \"{message}\" >&2"),
                raw_fragment!("return 2"),
        ], true).to_frag(),
        raw_fragment!("fi"),
    ], false).to_frag()
}

// Print value that is returned by the wrapped function
fn print_result(variable: &str, kind: &Type) -> FragmentKind {
    let value = VarExprFragment::new(variable, kind.clone());
    let print = fragments!("printf '%s\\n' ", value.clone().to_frag());
    if kind.is_array() {
        // printf without arguments would print a spurious empty line.
        let length = value.with_length_getter(true).with_quotes(false).to_frag();
        fragments!("[ \"", length, "\" -eq 0 ] || ", print)
    } else {
        print
    }
}

//! Shell names for Amber bindings. Public wrappers keep their source names.
use crate::modules::function::core::signature::{FunctionDeclId, FunctionVariantId};
use crate::utils::{is_all_caps, ShellType};

pub struct SymbolMangler;

impl SymbolMangler {
    pub fn variable_name(name: &str, id: Option<usize>) -> String {
        let prefix = prefix(name);
        match id {
            Some(id) => format!("{prefix}{name}_{id}"),
            None => format!("{prefix}{name}"),
        }
    }

    pub fn function_name(name: &str, decl: FunctionDeclId, variant: FunctionVariantId) -> String {
        Self::variant_name("", name, decl, variant)
    }

    pub fn return_name(name: &str, decl: FunctionDeclId, variant: FunctionVariantId) -> String {
        Self::variant_name("ret_", name, decl, variant)
    }

    fn variant_name(
        kind: &str,
        name: &str,
        decl: FunctionDeclId,
        variant: FunctionVariantId,
    ) -> String {
        format!("{}{kind}{name}__{decl}_v{variant}", prefix(name))
    }

    /// Distinguish repeated calls to the same variant in one expression.
    pub fn callsite_name(return_name: &str, line: usize, col: usize) -> String {
        format!("{return_name}__{line}_{col}")
    }
}

/// Uppercase names are prefixed so they cannot collide with user constants.
fn prefix(name: &str) -> &'static str {
    if is_all_caps(name) {
        "__"
    } else {
        ""
    }
}

// Protect shell syntax, builtins and internal symbols.
pub fn reserved_export_name(name: &str, shell: ShellType) -> bool {
    const KEYWORDS: &[&str] = &[
        "case", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if", "in",
        "select", "then", "time", "until", "while", "break", "continue", "return", "exit",
        "builtin", "command", "declare", "echo", "eval", "exec", "false", "local",
        "printf", "read", "readonly", "set", "shift", "source", "test", "trap", "true", "typeset",
        "unset", "wait", "alias", "cd", "getopts", "pwd", "umask", "unalias", "type", "kill",
    ];
    KEYWORDS.contains(&name)
        || name.starts_with("__amber_")
        || is_generated_name(name)
        || match shell {
            ShellType::BashModern | ShellType::BashLegacy => {
                matches!(
                    name,
                    "coproc"
                        | "shopt"
                        | "mapfile"
                        | "readarray"
                        | "help"
                        | "ulimit"
                        | "hash"
                        | "enable"
                        | "pushd"
                        | "popd"
                )
            }
            ShellType::Zsh => matches!(name,
                "coproc" | "end" | "float" | "integer" | "foreach" | "nocorrect" | "repeat" | "emulate" | "setopt" | "unsetopt"
            ),
            ShellType::Ksh => matches!(name, "namespace" | "nameref" | "print" | "times"),
        }
}

/// Checks if the name looks like `name__0_v0`, which is how the compiled functions are called
fn is_generated_name(name: &str) -> bool {
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    name.rsplit_once("__")
        .and_then(|(_, ids)| ids.split_once("_v"))
        .is_some_and(|(id, variant)| is_number(id) && is_number(variant))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_name_includes_global_id() {
        assert_eq!(SymbolMangler::variable_name("value", Some(7)), "value_7");
        assert_eq!(SymbolMangler::variable_name("VALUE", Some(7)), "__VALUE_7");
    }

    #[test]
    fn uppercase_global_variable_uses_internal_prefix() {
        assert_eq!(
            SymbolMangler::variable_name("EXEC_SHELL", None),
            "__EXEC_SHELL"
        );
    }

    #[test]
    fn positional_parameter_is_not_prefixed() {
        assert_eq!(SymbolMangler::variable_name("1", None), "1");
    }

    #[test]
    fn lowercase_name_without_global_id_is_unchanged() {
        assert_eq!(SymbolMangler::variable_name("value", None), "value");
    }

    #[test]
    fn function_and_return_names_include_the_variant() {
        let decl = FunctionDeclId::new(1);
        let variant = FunctionVariantId::new(2);
        assert_eq!(
            SymbolMangler::function_name("wrap", decl, variant),
            "wrap__1_v2"
        );
        let result = SymbolMangler::return_name("wrap", decl, variant);
        assert_eq!(result, "ret_wrap__1_v2");
        assert_eq!(
            SymbolMangler::callsite_name(&result, 3, 4),
            "ret_wrap__1_v2__3_4"
        );
    }
}

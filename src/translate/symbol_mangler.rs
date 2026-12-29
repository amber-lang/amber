//! Shell names for Amber bindings. Public wrappers keep their source names.
use crate::modules::function::core::signature::{FunctionDeclId, FunctionVariantId};
use crate::utils::is_all_caps;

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

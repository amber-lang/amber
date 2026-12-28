use crate::modules::expression::expr::Expr;
use crate::modules::function::core::signature::{FunctionDeclId, FunctionParam, FunctionSignature, VariantArg};
use crate::modules::types::Type;
use crate::modules::SymbolName;
use heraclitus_compiler::prelude::SyntaxModule;

#[cfg(test)]
mod signature_tests {
    use super::*;

    fn signature(params: Vec<FunctionParam>) -> FunctionSignature {
        FunctionSignature {
            id: FunctionDeclId::new(1),
            name: SymbolName::from_declaration("test_func".to_string()),
            params,
            returns: Type::Null,
            is_public: true,
            is_failable: false,
        }
    }

    #[test]
    fn test_arity_counts_defaults_separately() {
        let sig = signature(vec![
            FunctionParam::new("x".to_string(), Type::Int),
            FunctionParam::new("y".to_string(), Type::Int).with_default(Some(Expr::new())),
        ]);
        assert_eq!(sig.total_arity(), 2);
        assert_eq!(sig.required_arity(), 1);
        assert_eq!(sig.optional_arity(), 1);
    }

    #[test]
    fn test_declared_args_preserve_order() {
        let sig = signature(vec![
            FunctionParam::new("x".to_string(), Type::Int),
            FunctionParam::new("y".to_string(), Type::Text),
        ]);
        assert_eq!(
            sig.declared_args(),
            vec![VariantArg::by_type(Type::Int), VariantArg::by_type(Type::Text)]
        );
    }

    #[test]
    fn test_defaults_after() {
        let sig = signature(vec![
            FunctionParam::new("a".to_string(), Type::Int),
            FunctionParam::new("b".to_string(), Type::Int).with_default(Some(Expr::new())),
            FunctionParam::new("c".to_string(), Type::Int).with_default(Some(Expr::new())),
        ]);
        assert_eq!(sig.defaults_after(1).count(), 2);
        assert_eq!(sig.defaults_after(2).count(), 1);
        assert_eq!(sig.defaults_after(3).count(), 0);
    }
}

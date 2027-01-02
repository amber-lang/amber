//! Tests for utils/context.rs, function_cache.rs, function_interface.rs

use crate::compiler::{AmberCompiler, CompilerOptions, SourcePath};
use crate::modules::function::core::signature::{FunctionDeclId, FunctionSignature};
use crate::modules::types::Type;
use crate::modules::SymbolName;
use crate::utils::context::{Context, GlobalScope, ScopeUnit, VariableDecl};
use std::fs;
use tempfile::tempdir;

#[cfg(test)]
mod context_tests {
    use super::*;

    #[test]
    fn test_context_new() {
        let path = SourcePath::StdLib("std/test".to_string());
        let ctx = Context::new(path.clone(), vec![]);
        assert_eq!(ctx.index, 0);
        assert_eq!(ctx.path, path);
        assert!(ctx.scopes.is_empty());
        assert!(!ctx.is_fun_ctx);
        assert!(!ctx.is_loop_ctx);
    }

    #[test]
    fn test_context_is_restored_after_panic() {
        use crate::utils::{ParserMetadata, TranslateMetadata};
        use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

        // This does not call the panic hook, so nothing is printed
        let panic = || resume_unwind(Box::new("panic"));
        let mut meta = ParserMetadata::new(vec![], SourcePath::Stdin, "");
        let result = catch_unwind(AssertUnwindSafe(|| {
            meta.with_context_fn(Context::set_is_loop_ctx, true, |meta| {
                assert!(meta.context.is_loop_ctx);
                panic()
            })
        }));
        assert_eq!(result.unwrap_err().downcast_ref(), Some(&"panic"));
        assert!(!meta.context.is_loop_ctx);

        let mut meta = TranslateMetadata::new(meta, &CompilerOptions::default());
        let mut silenced = true;
        for by_reference in [false, true] {
            let result = catch_unwind(AssertUnwindSafe(|| {
                if by_reference {
                    meta.with_silenced_ref(&mut silenced, |meta| {
                        assert!(meta.silenced);
                        panic()
                    })
                } else {
                    meta.with_silenced(true, |meta| {
                        assert!(meta.silenced);
                        panic()
                    })
                }
            }));
            assert_eq!(result.unwrap_err().downcast_ref(), Some(&"panic"));
            assert!(!meta.silenced);
        }
        assert!(silenced);
    }

    mod types {
        #[derive(Debug, Clone, PartialEq)]
        pub struct Restore(pub u8);
    }

    #[test]
    fn test_context_names_do_not_collide() {
        use types::Restore;
        #[allow(dead_code)]
        struct Drop;
        #[allow(dead_code)]
        struct Option;

        #[derive(amber_meta::ContextManager, amber_meta::ContextHelper)]
        struct Example {
            #[context]
            short: Restore,
            #[context]
            long: types::Restore,
        }

        let mut example = Example { short: Restore(1), long: Restore(2) };
        example.with_short(Restore(3), |example| assert_eq!(example.short, Restore(3)));
        example.with_long_fn(|long, value| std::mem::replace(&mut long.0, value), 4, |example| {
            assert_eq!(example.long, Restore(4));
        });
        assert_eq!(example.set_long(Restore(5)), Restore(2));
        assert_eq!((example.short, example.long), (Restore(1), Restore(5)));
    }

    #[test]
    fn test_scope_unit_add_var() {
        let mut scope = ScopeUnit::new();
        let var = VariableDecl::new("x".to_string(), Type::Int);

        // First add should succeed
        assert!(scope.add_var(var));

        // Adding same name should fail (returns false)
        let var2 = VariableDecl::new("x".to_string(), Type::Text);
        assert!(!scope.add_var(var2));
    }

    #[test]
    fn test_scope_unit_get_var() {
        let mut scope = ScopeUnit::new();
        let var = VariableDecl::new("x".to_string(), Type::Int);
        scope.add_var(var);

        assert!(scope.get_var("x").is_some());
        assert!(scope.get_var("y").is_none());
    }

    #[test]
    fn test_scope_unit_add_fun() {
        let mut scope = ScopeUnit::new();
        let fun = FunctionSignature {
            name: SymbolName::from_declaration("foo".to_string()),
            params: vec![],
            returns: Type::Null,
            is_public: false,
            is_failable: false,
            id: FunctionDeclId::new(1),
        };

        assert!(scope.add_fun(fun));
        assert!(!scope.add_fun(FunctionSignature {
            name: SymbolName::from_declaration("foo".to_string()),
            params: vec![],
            returns: Type::Null,
            is_public: false,
            is_failable: false,
            id: FunctionDeclId::new(2),
        }));
    }

    #[test]
    fn test_scope_unit_add_fun_alias() {
        let mut scope = ScopeUnit::new();
        let fun = FunctionSignature {
            name: SymbolName::from_declaration("foo".to_string()),
            params: vec![],
            returns: Type::Null,
            is_public: false,
            is_failable: false,
            id: FunctionDeclId::new(1),
        };
        let mut alias = fun.clone();
        alias.name.used = "bar".to_string();

        assert!(scope.add_fun(alias.clone()));
        // The function is visible under the alias only, but keeps its declared name
        assert_eq!(scope.get_fun("bar").map(|fun| fun.name.declared.as_str()), Some("foo"));
        assert!(scope.get_fun("foo").is_none());
        // Both names can coexist in the same scope
        assert!(scope.add_fun(fun));
        assert!(!scope.add_fun(alias));
    }

    #[test]
    fn test_scope_unit_add_var_alias() {
        let mut scope = ScopeUnit::new();
        let var = VariableDecl::new("foo".to_string(), Type::Int);
        let mut alias = var.clone();
        alias.name.used = "bar".to_string();

        assert!(scope.add_var(alias.clone()));
        // The variable is visible under the alias only, but keeps its declared name
        assert_eq!(scope.get_var("bar").map(|var| var.name.declared.as_str()), Some("foo"));
        assert!(scope.get_var("foo").is_none());
        // Both names can coexist in the same scope
        assert!(scope.add_var(var));
        assert!(!scope.add_var(alias));
    }

    #[test]
    fn test_variable_decl_new() {
        let var = VariableDecl::new("test".to_string(), Type::Text);
        assert_eq!(var.name.used, "test");
        assert_eq!(var.name.declared, "test");
        assert_eq!(var.kind, Type::Text);
        assert!(!var.is_const);
        assert!(!var.is_ref);
        assert!(!var.is_used);
        assert!(!var.is_modified);
    }

    #[test]
    fn test_variable_decl_with_methods() {
        let var = VariableDecl::new("x".to_string(), Type::Int)
            .with_const(true)
            .with_ref(true)
            .with_public(true);

        assert!(var.is_const);
        assert!(var.is_ref);
        assert!(var.is_public);
    }

    #[test]
    fn test_global_scope_var_watermark() {
        let mut scope = GlobalScope::new();
        assert_eq!(scope.var_watermark(), 0);

        assert!(scope.add_var(VariableDecl::new("before".to_string(), Type::Int)));
        let wm = scope.var_watermark();
        assert_eq!(wm, 1);

        // Duplicate variable is rejected and must not advance the watermark
        assert!(!scope.add_var(VariableDecl::new("before".to_string(), Type::Text)));
        assert_eq!(scope.var_watermark(), 1);
        assert_eq!(scope.get_var("before", None).unwrap().kind, Type::Int);

        assert!(scope.add_var(VariableDecl::new("after".to_string(), Type::Text)));
        assert_eq!(scope.var_watermark(), 2);

        // Watermark at 1 sees `before` (order 0) but hides `after` (order 1)
        assert!(scope.get_var("before", Some(wm)).is_some());
        assert!(scope.get_var("after", Some(wm)).is_none());
        assert!(scope.get_var_mut("after", Some(wm)).is_none());
        assert_eq!(
            scope.get_var_names(Some(wm)).cloned().collect::<Vec<_>>(),
            vec!["before".to_string()]
        );

        // Unbounded lookup sees both globals
        assert!(scope.get_var("before", None).is_some());
        assert!(scope.get_var("after", None).is_some());
    }

    #[test]
    fn test_function_cannot_access_global_declared_after_it() {
        let code = r#"
fun read_later() {
    echo(later)
}
let later = 42
read_later()
"#;
        let compiler = AmberCompiler::new(code.to_string(), SourcePath::Stdin, CompilerOptions::default());
        let err = compiler.compile().expect_err("expected compile error for later global");
        let msg = err.message.unwrap_or_default();
        assert!(
            msg.contains("later") && msg.contains("does not exist"),
            "unexpected error message: {msg}"
        );
    }

    #[test]
    fn test_function_can_call_forward_declared_function_across_modules() {
        let dir = tempdir().unwrap();
        let lib_path = dir.path().join("lib.ab");
        let main_path = dir.path().join("main.ab");

        fs::write(
            &lib_path,
            r#"
pub fun entry(): Int {
    return helper()
}
fun helper(): Int {
    return 7
}
"#,
        )
        .unwrap();
        let main_code = r#"
import { entry } from "./lib.ab"
echo(entry())
"#;
        fs::write(&main_path, main_code).unwrap();

        let source = SourcePath::file(&main_path).unwrap();
        let compiler = AmberCompiler::new(main_code.to_string(), source, CompilerOptions::default());
        assert!(compiler.compile().is_ok());
    }
}

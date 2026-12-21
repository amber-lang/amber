//! Tests for modules/imports/import_string.rs

use crate::compiler::SourcePath;
use crate::modules::imports::import_string::{expand_home, ImportString};

#[cfg(test)]
mod import_string_tests {
    use super::*;

    #[test]
    fn test_import_string_new() {
        let imp = ImportString { value: String::new(), source_path: SourcePath::Stdin };
        assert!(imp.value.is_empty());
    }

    #[test]
    fn test_import_string_clone() {
        let imp = ImportString { value: "test.ab".to_string(), source_path: SourcePath::Stdin };
        let cloned = imp.clone();
        assert_eq!(imp.value, cloned.value);
    }

    #[test]
    fn test_expand_home_prefix() {
        let home = Some("/home/user");
        assert_eq!(expand_home("~/.amber/git.ab", home).as_deref(), Some("/home/user/.amber/git.ab"));
        assert_eq!(expand_home("~", home).as_deref(), Some("/home/user"));
        assert_eq!(expand_home("~/x", Some("/home/user/")).as_deref(), Some("/home/user/x"));
    }

    #[test]
    fn test_expand_home_only_first_tilde() {
        let home = Some("/home/user");
        assert_eq!(expand_home("~/~/a.ab", home).as_deref(), Some("/home/user/~/a.ab"));
        assert_eq!(expand_home("~/amber~/b.ab", home).as_deref(), Some("/home/user/amber~/b.ab"));
    }

    #[test]
    fn test_expand_home_leaves_other_paths() {
        let home = Some("/home/user");
        assert_eq!(expand_home("lib/a.ab", home), None);
        assert_eq!(expand_home("./~/a.ab", home), None);
        assert_eq!(expand_home("~user/a.ab", home), None);
        assert_eq!(expand_home("~/a.ab", None), None);
    }

    #[test]
    fn test_expand_home_root_and_empty() {
        let root = Some("/");
        assert_eq!(expand_home("~", root).as_deref(), Some("/"));
        assert_eq!(expand_home("~/", root).as_deref(), Some("/"));
        assert_eq!(expand_home("~/x", root).as_deref(), Some("/x"));
        assert_eq!(expand_home("~/x", Some("")), None);
        assert_eq!(expand_home("~", Some("")), None);
    }
}

//! Tests for utils/cc_flags.rs

use crate::utils::cc_flags::{get_ccflag_by_name, get_ccflag_name, CCFlags};

#[cfg(test)]
mod cc_flags_tests {
    use super::*;

    #[test]
    fn test_get_ccflag_by_name_valid() {
        assert_eq!(
            get_ccflag_by_name("allow_nested_if_else"),
            Some(CCFlags::ALLOW_NESTED_IF_ELSE)
        );
        assert_eq!(
            get_ccflag_by_name("allow_camel_case"),
            Some(CCFlags::ALLOW_CAMEL_CASE)
        );
        assert_eq!(
            get_ccflag_by_name("allow_absurd_cast"),
            Some(CCFlags::ALLOW_ABSURD_CAST)
        );
        assert_eq!(
            get_ccflag_by_name("allow_dead_code"),
            Some(CCFlags::ALLOW_DEAD_CODE)
        );
        assert_eq!(
            get_ccflag_by_name("allow_public_mutable"),
            Some(CCFlags::ALLOW_PUBLIC_MUTABLE)
        );
    }

    #[test]
    fn test_get_ccflag_by_name_invalid() {
        assert_eq!(get_ccflag_by_name("invalid_flag"), None);
        assert_eq!(get_ccflag_by_name(""), None);
    }

    #[test]
    fn test_get_ccflag_name() {
        assert_eq!(
            get_ccflag_name(CCFlags::ALLOW_NESTED_IF_ELSE),
            "allow_nested_if_else"
        );
        assert_eq!(
            get_ccflag_name(CCFlags::ALLOW_CAMEL_CASE),
            "allow_camel_case"
        );
    }

    #[test]
    fn test_ccflags_clone() {
        let flag = CCFlags::ALLOW_DEAD_CODE;
        let cloned = flag;
        assert_eq!(flag, cloned);
    }
}

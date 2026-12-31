use super::ParserMetadata;
use heraclitus_compiler::prelude::*;

bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct CCFlags: u8 {
        const ALLOW_NESTED_IF_ELSE = 1 << 0;
        const ALLOW_ABSURD_CAST = 1 << 1;
        const ALLOW_CAMEL_CASE = 1 << 2;
        const ALLOW_DEAD_CODE = 1 << 3;
        const ALLOW_PUBLIC_MUTABLE = 1 << 4;
    }
}

pub fn parse_cc_flags(meta: &mut ParserMetadata) -> Result<CCFlags, Failure> {
    let mut flags = CCFlags::empty();
    while let Some(tok) = meta
        .get_current_token()
        .filter(|tok| tok.word.starts_with("#["))
    {
        let Some(flag) = tok.word[2..].strip_suffix(']').and_then(get_ccflag_by_name) else {
            return error!(
                meta,
                Some(tok.clone()),
                format!("Unknown compiler flag '{}'", tok.word)
            );
        };
        flags.insert(flag);
        meta.increment_index();
    }
    Ok(flags)
}

pub(super) const FLAGS: &[(&str, CCFlags)] = &[
    ("allow_nested_if_else", CCFlags::ALLOW_NESTED_IF_ELSE),
    ("allow_absurd_cast", CCFlags::ALLOW_ABSURD_CAST),
    ("allow_camel_case", CCFlags::ALLOW_CAMEL_CASE),
    ("allow_dead_code", CCFlags::ALLOW_DEAD_CODE),
    ("allow_public_mutable", CCFlags::ALLOW_PUBLIC_MUTABLE),
];

pub fn get_ccflag_by_name(name: &str) -> Option<CCFlags> {
    FLAGS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, flag)| *flag)
}

pub fn get_ccflag_name(flag: CCFlags) -> &'static str {
    FLAGS
        .iter()
        .find(|(_, value)| *value == flag)
        .expect("expected a single compiler flag")
        .0
}

use crate::modules::prelude::*;
use crate::modules::types::{Type, Typed};
use crate::translate::module::TranslateModule;
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone)]
pub struct Integer {
    pub value: String,
}

impl Typed for Integer {
    fn get_type(&self) -> Type {
        Type::Int
    }
}

impl SyntaxModule<ParserMetadata> for Integer {
    syntax_name!("Integer");

    fn new() -> Self {
        Integer {
            value: String::new(),
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        if let Ok(sym) = token(meta, "-") {
            self.value.push_str(&sym);
        }
        let int = integer(meta, vec![])?;
        self.value.push_str(&int);
        Ok(())
    }
}

impl TypeCheckModule for Integer {
    fn typecheck(&mut self, _meta: &mut ParserMetadata) -> SyntaxResult {
        Ok(())
    }
}

impl TranslateModule for Integer {
    fn translate(&self, _meta: &mut TranslateMetadata) -> FragmentKind {
        // The shell would read a number with leading zeros as octal
        let (sign, digits) = match self.value.strip_prefix('-') {
            Some(digits) => ("-", digits),
            None => ("", self.value.as_str()),
        };
        let digits = match digits.trim_start_matches('0') {
            "" => "0",
            digits => digits,
        };
        RawFragment::from(format!("{sign}{digits}")).to_frag()
    }
}

crate::impl_documentation_noop!(Integer);

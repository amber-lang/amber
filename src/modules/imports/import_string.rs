use crate::{compiler::SourcePath, utils::ParserMetadata};
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone)]
pub struct ImportString {
    pub value: String,
    pub source_path: SourcePath,
}

/// Replaces a leading `~` (alone or followed by `/`) with the given home folder.
/// Only the first `~` is touched: `~/a~b` keeps its second `~`, and `~user` or a
/// path with a `~` folder further in are left as they are.
pub fn expand_home(value: &str, home: Option<&str>) -> Option<String> {
    let rest = if value == "~" {
        ""
    } else {
        value.strip_prefix("~/")?
    };
    let home = home.filter(|home| !home.is_empty())?;
    // Keep the root folder when HOME is "/" (or "//")
    let home = match home.trim_end_matches('/') {
        "" => "/",
        trimmed => trimmed,
    };
    Some(match (home, rest) {
        (home, "") => home.to_string(),
        ("/", rest) => format!("/{rest}"),
        (home, rest) => format!("{home}/{rest}"),
    })
}

impl ImportString {

    pub fn resolve_path(&mut self, meta: &ParserMetadata, tok: Option<Token>) -> SyntaxResult {
        if self.value.starts_with("std/") {
            self.source_path = SourcePath::StdLib(self.value.clone());
            return Ok(());
        }
        let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
        let value = match expand_home(&self.value, home.as_deref()) {
            Some(expanded) => expanded,
            None if self.value == "~" || self.value.starts_with("~/") => {
                return error!(meta, tok => {
                    message: format!("Could not resolve path '{}'", self.value),
                    comment: "The HOME environment variable is not set or is empty"
                });
            }
            None => self.value.clone(),
        };
        // Standard library modules can only import other standard library modules
        let Some(path) = meta.context.path.join_relative(&value) else {
            return error!(meta, tok => {
                message: format!("Could not resolve path '{}'", self.value),
                comment: "Standard library modules cannot import files by relative path"
            });
        };
        let Some(path) = path.to_str() else {
            return error!(meta, tok => {
                message: format!("Could not resolve path '{}'", path.display()),
                comment: "Path is not valid UTF-8"
            });
        };
        match SourcePath::file(path) {
            Ok(source_path) => {
                self.source_path = source_path;
                Ok(())
            }
            Err(err) => error!(meta, tok => {
                message: format!("Could not read file '{}'", path),
                comment: err.to_string()
            }),
        }
    }
}

impl SyntaxModule<ParserMetadata> for ImportString {
    syntax_name!("Import String");

    fn new() -> Self {
        Self {
            value: String::new(),
            source_path: SourcePath::Stdin
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        let value = token_by(meta, |word| word.starts_with('"'))?;
        if value.ends_with('"') {
            self.value = value[1..value.len() - 1].to_string();
        } else {
            return error!(
                meta,
                meta.get_current_token(),
                "Import string cannot interpolate expressions"
            );
        }
        Ok(())
    }
}

use super::import_string::ImportString;
use crate::compiler::{AmberCompiler, CompilerOptions, SourcePath};
use crate::modules::block::Block;
use crate::modules::function::core::signature::FunctionSignature;
use crate::modules::prelude::*;
use crate::modules::skip_comments_and_newlines;
use crate::modules::variable::{handle_identifier_name, variable_name_extensions};
use crate::stdlib;
use crate::utils::context::{Context, VariableDecl};
use amber_meta::AutoKeyword;
use heraclitus_compiler::prelude::*;
use std::collections::BTreeMap;
use std::fs;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "import"]
#[kind = "stmt"]
pub struct ImportWant {
    pub name: String,
    pub alias: Option<String>,
    pub alias_token: Option<Token>,
    pub token: Option<Token>,
}

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "pub"]
#[kind = "stmt"]
#[allow(dead_code)]
pub struct Pub;

#[derive(Debug, Clone)]
pub struct Import {
    path: ImportString,
    token_import: Option<Token>,
    token_path: Option<Token>,
    is_all: bool,
    is_pub: bool,
    wants: Vec<ImportWant>,
}

impl Import {
    fn add_imported_deps(
        &mut self,
        meta: &mut ParserMetadata,
        mut pub_vars: BTreeMap<String, VariableDecl>,
        mut pub_funs: BTreeMap<String, FunctionSignature>,
    ) -> SyntaxResult {
        if !self.is_all {
            for def in self.wants.iter() {
                let ImportWant { name, alias, token, .. } = def;

                match (pub_funs.get_mut(name), pub_vars.get_mut(name)) {
                    (None, None) => {
                        return error!(meta, token.clone() => {
                            message: format!("Function or variable '{}' is not defined", name)
                        });
                    }
                    (Some(_), Some(_)) => {
                        return error!(meta, token.clone() => {
                            message: format!("Function or variable '{}' is defined multiple times", name)
                        });
                    }
                    (None, Some(var)) => {
                        var.is_public = self.is_pub;
                        let name = alias.as_ref().unwrap_or(name);
                        if meta.add_var_declaration_existing(name.clone(), var.clone()).is_none() {
                            return error!(meta, token.clone() => {
                                message: format!("Variable '{}' is already defined", name)
                            });
                        }
                    }
                    (Some(fun), None) => {
                        fun.is_public = self.is_pub;
                        let name = alias.as_ref().unwrap_or(name);
                        if !meta.add_fun_declaration_existing(name.clone(), fun.clone()) {
                            return error!(meta, self.token_import.clone() => {
                                message: format!("Function '{}' is already defined", name)
                            });
                        }
                    }
                }
            }
        } else {
            for (name, mut var) in pub_vars {
                // Determine if imported variables should be exported further
                var.is_public = self.is_pub;
                if meta.add_var_declaration_existing(name.clone(), var).is_none() {
                    return error!(meta, self.token_import.clone() => {
                        message: format!("Variable '{}' is already defined", name)
                    });
                }
            }

            for (name, mut fun) in pub_funs {
                // Determine if imported functions should be exported further
                fun.is_public = self.is_pub;
                if !meta.add_fun_declaration_existing(name.clone(), fun) {
                    return error!(meta, self.token_import.clone() => {
                        message: format!("Function '{}' is already defined", name)
                    });
                }
            }
        }
        Ok(())
    }

    fn add_import_path_to_cache(&self, meta: &mut ParserMetadata, path: &SourcePath) -> SyntaxResult {
        if meta
            .import_cache
            .add_import_entry(&meta.context.path, path)
            .is_none()
        {
            return error!(meta, self.token_path.clone() => {
                message: "Circular import detected",
                comment: "Please remove the circular import"
            });
        }
        Ok(())
    }

    fn read_import_source(&mut self, meta: &ParserMetadata) -> Result<String, Failure> {
        match &self.path.source_path {
            SourcePath::StdLib(name) => match stdlib::resolve(name.replace("std/", "")) {
                Some(v) => Ok(v),
                None => error!(
                    meta,
                    self.token_path.clone(),
                    format!("Standard library module '{}' does not exist", name)
                ),
            },
            SourcePath::File { display, canonical } => match fs::read_to_string(canonical) {
                Ok(content) => Ok(content),
                Err(err) => error!(meta, self.token_path.clone() => {
                    message: format!("Could not read file '{}'", display),
                    comment: err.to_string()
                }),
            },
            SourcePath::Stdin => unreachable!("Import path cannot point to the standard input"),
        }
    }

    fn load_or_compile(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        // If the import was already cached, we don't need to recompile it
        match meta.import_cache.get_imports(&self.path.source_path) {
            Some(pubs) => self.add_imported_deps(meta, pubs.0, pubs.1),
            None => self.compile_import(meta),
        }
    }

    fn compile_import(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        let code = self.read_import_source(meta)?;
        let options = CompilerOptions::default();
        let compiler = AmberCompiler::new(code, self.path.source_path.clone(), options);
        match compiler.tokenize() {
            Ok(tokens) => {
                // Store the code so that messages can render snippets of this file
                meta.import_cache.add_code(&self.path.source_path, compiler.cc.code);
                let file_id = meta
                    .import_cache
                    .get_path_id(&self.path.source_path)
                    .expect("Imported file must already be in the import cache");
                let mut block = Block::new().with_no_syntax();
                // Save snapshot of current file
                let position = PositionInfo::from_token(meta, self.token_import.clone());
                let mut context = Context::new(compiler.path, tokens)
                    .with_file_id(file_id)
                    .file_import(&meta.context.trace, position);
                meta.import_cache.set_trace(file_id, context.trace.clone());
                meta.with_context_ref(&mut context, |meta| {
                    // Parse imported code
                    syntax(meta, &mut block)?;
                    block.typecheck(meta)
                })?;
                // TODO (performance): Every exported variable and function signature of the
                // module (including default-value expressions) is cloned into the import cache
                // here, and `get_imports` clones the whole maps again for every later import of
                // the same module, even when only a few items are imported by name.
                // Reading the exports from the cache without cloning them all would need
                // `add_imported_deps` to work while the maps stay in `meta.import_cache`.
                // Persist compiled file to cache
                meta.import_cache.add_import_metadata(
                    &self.path.source_path,
                    block,
                    context.pub_vars.clone(),
                    context.pub_funs.clone(),
                );
                // Handle exports (add to current file)
                self.add_imported_deps(meta, context.pub_vars, context.pub_funs)?;
                Ok(())
            }
            Err(err) => Err(Failure::Loud(err)),
        }
    }
}

impl SyntaxModule<ParserMetadata> for Import {
    syntax_name!("Import File");

    fn new() -> Self {
        Self {
            path: ImportString::new(),
            token_import: None,
            token_path: None,
            is_all: false,
            is_pub: false,
            wants: vec![],
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.is_pub = token(meta, "pub").is_ok();
        self.token_import = meta.get_current_token();
        token(meta, "import")?;
        match token(meta, "*") {
            Ok(_) => self.is_all = true,
            Err(_) => {
                token(meta, "{")?;
                let mut wants = vec![];
                if token(meta, "}").is_err() {
                    loop {
                        // Skip comments and newlines
                        if skip_comments_and_newlines(meta) {
                            continue;
                        }
                        let tok = meta.get_current_token();
                        // Check for incorrect use of '*' inside import closure
                        if token(meta, "*").is_ok() {
                            return error!(meta, tok => {
                                message: "Invalid use of '*' in import closure",
                                comment: "Did you mean to 'import * from' instead?"
                            });
                        }
                        let name = variable(meta, variable_name_extensions())?;
                        let (alias, alias_token) = if token(meta, "as").is_ok() {
                            let alias_token = meta.get_current_token();
                            let alias = variable(meta, variable_name_extensions())?;
                            (Some(alias), alias_token)
                        } else {
                            (None, None)
                        };
                        wants.push(ImportWant { name, alias, token: tok, alias_token });
                        if token(meta, "}").is_ok() {
                            break;
                        }
                        match token(meta, ",") {
                            Ok(_) => {
                                // Skip comments and newlines after comma
                                while skip_comments_and_newlines(meta) {
                                    // Keep consuming
                                }
                                if token(meta, "}").is_ok() {
                                    break;
                                }
                            }
                            Err(_) => {
                                return error!(
                                    meta,
                                    meta.get_current_token(),
                                    "Expected ',' or '}' after import"
                                );
                            }
                        }
                    }
                } else {
                    let message = Message::new_warn_at_token(meta, self.token_import.clone())
                        .message("Empty import statement");
                    meta.add_message(message);
                }
                self.wants = wants;
            }
        }
        token(meta, "from")?;
        self.token_path = meta.get_current_token();
        syntax(meta, &mut self.path)?;
        Ok(())
    }
}

impl TypeCheckModule for Import {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        if !meta.is_global_scope() {
            return error!(
                meta,
                self.token_import.clone(),
                "Imports must be in the global scope"
            );
        }
        for want in &self.wants {
            if let Some(alias) = &want.alias {
                handle_identifier_name(meta, alias, &want.alias_token)?;
            }
        }
        self.path.resolve_path(meta, self.token_path.clone())?;
        self.add_import_path_to_cache(meta, &self.path.source_path)?;
        self.load_or_compile(meta)?;
        Ok(())
    }
}

impl TranslateModule for Import {
    fn translate(&self, _meta: &mut TranslateMetadata) -> FragmentKind {
        FragmentKind::Empty
    }
}

crate::impl_documentation_noop!(Import);

pub mod check;
pub mod docs;
mod export;
pub mod parse;

use self::check::{
    handle_existing_function, register_function, validate_failability, validate_optional_params,
    validate_param_names,
};
use self::parse::{
    is_functions_comment_doc, parse_parameters, parse_return_type, scan_body_for_failure,
};
use super::core::signature::{FunctionDeclId, FunctionParam, FunctionSignature, FunctionVariantId};
use crate::docs::module::DocumentationModule;
use crate::modules::block::Block;
use crate::modules::function::core::signature::{FunctionFragmentSignature, FunctionVariantParam};
use crate::modules::prelude::*;
use crate::modules::statement::comment_doc::CommentDoc;
use crate::modules::typecheck::TypeCheckModule;
use crate::modules::types::Type;
use crate::modules::variable::variable_name_extensions;
use crate::modules::SymbolName;
use crate::raw_fragment;
use crate::utils::cc_flags::{parse_cc_flags, CCFlags};
use crate::utils::context::{Context, FunctionEnv};
use crate::utils::ParserMetadata;
use amber_meta::AutoKeyword;
use heraclitus_compiler::prelude::*;
use itertools::{izip, Itertools};

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "ref"]
#[kind = "stmt"]
#[allow(dead_code)]
pub struct Ref;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "export"]
#[kind = "stmt"]
#[allow(dead_code)]
pub struct Export;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "fun"]
#[kind = "stmt"]
pub struct FunctionDeclaration {
    // TODO (performance): Duplicates `name_token.word`. With interned names (see `SymbolName`)
    // this and `name_token` could become one identifier: an interned symbol plus a position.
    pub name: String,
    pub params: Vec<FunctionParam>,
    pub returns: Type,
    pub id: FunctionDeclId,
    pub is_public: bool,
    pub flags: CCFlags,
    /// Whether shell code that sources the script can call the function by its name
    is_exported: bool,
    export_variant: Option<FunctionVariantId>,
    pub comment: Option<CommentDoc>,
    /// Function signature prepared for docs generation
    pub doc_signature: Option<String>,
    /// Function body context for typecheck phase
    pub function_body: Option<Block>,
    /// Whether the body can fail, and therefore whether callers must handle it
    pub is_failable: bool,
    /// Token for function name (for error positioning)
    pub name_token: Option<Token>,
}

impl SyntaxModule<ParserMetadata> for FunctionDeclaration {
    syntax_name!("Function Declaration");

    fn new() -> Self {
        FunctionDeclaration {
            name: String::new(),
            params: vec![],
            returns: Type::Generic,
            flags: CCFlags::empty(),
            id: FunctionDeclId::new(0),
            is_public: false,
            is_exported: false,
            export_variant: None,
            comment: None,
            doc_signature: None,
            function_body: None,
            is_failable: false,
            name_token: None,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        // Parse the function comment
        if is_functions_comment_doc(meta) {
            let mut comment = CommentDoc::new();
            syntax(meta, &mut comment)?;
            self.comment = Some(comment);
        }
        // The statement has read the flags unless a comment stands above them
        self.flags = meta.context.cc_flags | parse_cc_flags(meta)?;
        let doc_index = meta.get_index();
        // Check if this function is public
        if token(meta, "pub").is_ok() {
            self.is_public = true;
        }
        if token(meta, "export").is_ok() {
            self.is_exported = true;
        }
        token(meta, "fun")?;
        // Get the function name
        self.name_token = meta.get_current_token();
        // TODO (performance): Copies the name the token already holds (see `FunctionDeclaration::name`)
        self.name = variable(meta, variable_name_extensions())?;
        context!(
            {
                self.params = parse_parameters(meta)?;
                let returns = parse_return_type(meta)?;
                self.returns = returns.kind.clone();

                // Look ahead through the body to learn whether it can fail,
                // then rewind to the start
                let start_pos = meta.get_index();
                token(meta, "{")?;
                self.is_failable = scan_body_for_failure(meta, start_pos);

                // Without a declared return type there is nowhere to put a '?',
                // so the marker is simply inferred from the body.
                let declared_failable = if returns.kind == Type::Generic {
                    self.is_failable
                } else {
                    returns.declared_failable
                };
                validate_failability(meta, self.is_failable, declared_failable, &returns)?;

                // Store function body for typecheck phase
                let mut block = Block::new().with_condition();
                let was_fun_ctx = meta.context.is_fun_ctx;
                meta.context.is_fun_ctx = true;
                let result =
                    meta.with_context_fn(Context::set_cc_flags, self.flags, |meta| {
                        syntax(meta, &mut block)
                    });
                meta.context.is_fun_ctx = was_fun_ctx;
                result?;
                self.function_body = Some(block);

                self.doc_signature = Some(self.render_function_signature(meta, doc_index));
                Ok(())
            },
            |pos| {
                error_pos!(
                    meta,
                    pos,
                    format!("Failed to parse function declaration '{}'", self.name)
                )
            }
        )
    }
}

impl TypeCheckModule for FunctionDeclaration {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        // Check if we are in the global scope
        if !meta.is_global_scope() {
            return error!(
                meta,
                self.name_token.clone(),
                "Functions can only be declared in the global scope"
            );
        }

        // Check if function already exists
        handle_existing_function(meta, &self.name_token)?;

        meta.with_context_fn(Context::set_cc_flags, self.flags, |meta| {
            validate_param_names(meta, &self.params)?;
            validate_optional_params(meta, &mut self.params)?;

            // Capture lightweight declaration-site environment referencing the shared GlobalScope
            let block = self.function_body.take().unwrap_or_else(Block::new);
            let env = FunctionEnv {
                file_id: meta.context.file_id,
                var_watermark: meta.current_global_var_watermark(),
                cc_flags: meta.context.cc_flags,
            };

            let signature = FunctionSignature {
                id: meta.gen_fun_id(),
                // TODO (performance): `name` and `params` stay on the declaration for `translate`
                // and docs, so they are copied here. Free once names are interned (see `SymbolName`).
                name: SymbolName::from_declaration(self.name.clone()),
                params: self.params.clone(),
                returns: self.returns.clone(),
                is_public: self.is_public,
                is_failable: self.is_failable,
            };
            self.id = signature.id;
            register_function(meta, &self.name_token, signature, env, block)?;
            if self.is_exported && meta.context.trace.is_empty() {
                self.typecheck_export(meta)?;
            }
            Ok(())
        })
    }
}

impl TranslateModule for FunctionDeclaration {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let mut result = vec![];
        let prev_fun_meta = meta.fun_frag_sig.clone();
        meta.with_fun_variants(self.id, |meta, variants| {
            // Translate each one of them
            for variant in variants.iter().flatten() {
                meta.fun_frag_sig = Some(FunctionFragmentSignature {
                    name: self.name.clone(),
                    declaration_id: self.id,
                    variant_id: variant.id,
                    return_type: variant.returns.clone(),
                });

                // Document in code function variant's signature
                let argument_types = izip!(self.params.iter(), variant.args.iter())
                    .map(|(param, ty)| format!("{}: {}", param.name, ty.kind))
                    .join(", ");
                result.push(raw_fragment!("# {}({argument_types})", self.name));

                // Prepare arguments
                let params = izip!(
                    &self.params,
                    &variant.param_global_ids,
                    variant.args.iter().map(|arg| &arg.kind)
                )
                .map(FunctionVariantParam::from_tuple)
                .collect::<Vec<_>>();

                let exported = self.export_variant == Some(variant.id);
                let mut body = variant.body.translate(meta);
                // Only an explicit failure should set a nonzero shell status.
                if exported && variant.returns == Type::Null && !variant.body.terminates_control_flow() {
                    let success = BlockFragment::new(vec![raw_fragment!("return 0")], true);
                    body = BlockFragment::new(vec![body, success.to_frag()], false).to_frag();
                }
                result.push(
                    FunctionDeclFragment::new(
                        &self.name,
                        self.id,
                        variant.id,
                        body,
                        &params,
                        meta.target.shell,
                    )
                    .to_frag(),
                );
                // Translate defaults in the same function scope as their variant.
                if exported {
                    result.push(self.translate_export_wrapper(meta, variant.id, &variant.returns));
                }
            }
        });
        // Restore the function name
        meta.fun_frag_sig = prev_fun_meta;
        // Return the translation
        BlockFragment::new(result, false).to_frag()
    }
}

impl DocumentationModule for FunctionDeclaration {
    fn document(&self, meta: &ParserMetadata) -> String {
        let mut result = vec![];
        result.push(format!("## `{}`\n", self.name));
        result.push("```ab".to_string());
        result.push(self.doc_signature.to_owned().unwrap());
        result.push("```\n".to_string());
        if let Some(comment) = &self.comment {
            let comment_text = comment.document(meta);
            // Check if comment has Usage section with code block and insert import statement
            let comment_text = self.insert_usage_import_statement(meta, comment_text);
            result.push(comment_text);
        }
        result.push("".to_string());
        result.join("\n")
    }
}

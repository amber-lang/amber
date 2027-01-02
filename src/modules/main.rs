use heraclitus_compiler::prelude::*;

use super::variable::{handle_identifier_name, variable_name_extensions};
use crate::modules::block::Block;
use crate::modules::prelude::*;
use crate::modules::types::Type;
use crate::raw_fragment;
use crate::utils::context::{VariableDecl, VariableDeclWarn};
use crate::utils::metadata::ParserMetadata;
use amber_meta::AutoKeyword;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "main"]
#[kind = "stmt"]
pub struct Main {
    pub args: Option<String>,
    pub args_tok: Option<Token>,
    pub args_global_id: Option<usize>,
    pub block: Block,
    pub token: Option<Token>,
    pub is_skipped: bool,
}

impl SyntaxModule<ParserMetadata> for Main {
    syntax_name!("Main");

    fn new() -> Self {
        Self {
            args: None,
            args_tok: None,
            args_global_id: None,
            block: Block::new().with_no_indent(),
            token: None,
            is_skipped: false,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.token = meta.get_current_token();
        token(meta, "main")?;
        // If this main is included in other file, skip it
        if !meta.context.trace.is_empty() {
            self.is_skipped = true;
        }
        context!(
            {
                meta.context.is_main_ctx = true;
                if token(meta, "(").is_ok() {
                    self.args_tok = meta.get_current_token();
                    self.args = Some(variable(meta, variable_name_extensions())?);
                    token(meta, ")")?;
                }
                // Parse the block
                syntax(meta, &mut self.block)?;
                meta.context.is_main_ctx = false;
                Ok(())
            },
            |pos| error_pos!(meta, pos, "Undefined syntax in main block")
        )
    }
}

impl TypeCheckModule for Main {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        // Main cannot be parsed inside of a block
        if !meta.is_global_scope() {
            return error!(meta, self.token.clone(), "Main must be in the global scope");
        }

        if self.is_skipped {
            return Ok(());
        }

        // Typecheck the main block content
        meta.with_push_scope(true, |meta| {
            // Create variables for main arguments
            if let Some(arg) = &self.args {
                handle_identifier_name(meta, arg, &self.args_tok)?;
                let var = VariableDecl::new(arg.clone(), Type::Array(Box::new(Type::Text)))
                    .with_const(true)
                    .with_warn(VariableDeclWarn::from_token(meta, self.args_tok.clone()));
                self.args_global_id = Some(meta.add_var(var).unwrap());
            }
            // Typecheck the block
            self.block.typecheck(meta)?;
            Ok(())
        })
    }
}

impl TranslateModule for Main {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        if self.is_skipped || meta.test_mode {
            FragmentKind::Empty
        } else {
            let quote = meta.gen_quote();
            let dollar = meta.gen_dollar();
            let global_id = meta.gen_value_id();
            let args = self.args.clone().map_or(FragmentKind::Empty, |name| {
                let id = self.args_global_id.unwrap_or(global_id);
                // The trailing read keeps ShellCheck from flagging the
                // binding when the body never uses the arguments.
                raw_fragment!(
                    // typeset is supported by all 3 shells, no need for extra logic
                    "typeset -r {name}_{id}=({quote}{dollar}0{quote} {quote}{dollar}@{quote})\n: \"${{{name}_{id}[@]}}\""
                )
            });
            // Temporarily decrease the indentation level to counteract
            // the indentation applied by the block translation.  Unlike
            // other instances of code blocks, we do not want to indent
            // the code generated from the main block.
            meta.stmt_queue.push_back(args);
            self.block.translate(meta)
        }
    }
}

crate::impl_documentation_noop!(Main);

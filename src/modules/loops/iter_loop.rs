use heraclitus_compiler::prelude::*;

use crate::modules::block::Block;
use crate::modules::builtin::lines::LinesInvocation;
use crate::modules::expression::expr::{Expr, ExprType};
use crate::modules::loops::utils::iter_loop_range::IterLoopRange;
use crate::modules::prelude::*;
use crate::modules::prelude::{FragmentKind, RawFragment};
use crate::modules::types::{Type, Typed};
use crate::modules::variable::variable_name_extensions;
use crate::translate::fragments::get_variable_name;
use crate::translate::fragments::var_expr::VarIndexValue;
use crate::translate::fragments::var_expr::VarRenderType::ArrayKeys;
use crate::translate::module::TranslateModule;
use crate::utils::ShellType;
use crate::utils::context::{Context, VariableDecl, VariableDeclWarn};
use crate::utils::metadata::{ParserMetadata, TranslateMetadata};
use crate::{fragments, raw_fragment};

#[derive(Debug, Clone, amber_meta::AutoKeyword)]
#[keyword = "for"]
#[kind = "stmt"]
pub struct IterLoop {
    pub block: Block,
    pub iter_expr: Expr,
    pub iter_index: Option<String>,
    pub iter_index_global_id: Option<usize>,
    pub iter_name: String,
    pub iter_name_tok: Option<Token>,
    pub iter_global_id: Option<usize>,
    pub iter_type: Type,
    pub iter_index_tok: Option<Token>,
}

impl SyntaxModule<ParserMetadata> for IterLoop {
    syntax_name!("Iter Loop");

    fn new() -> Self {
        IterLoop {
            block: Block::new().with_needs_noop().with_condition(),
            iter_expr: Expr::new(),
            iter_index: None,
            iter_index_global_id: None,
            iter_name: String::new(),
            iter_name_tok: None,
            iter_global_id: None,
            iter_type: Type::Generic,
            iter_index_tok: None,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        token(meta, "for")?;
        self.iter_name_tok = meta.get_current_token();
        self.iter_name = variable(meta, variable_name_extensions())?;
        if token(meta, ",").is_ok() {
            self.iter_index = Some(self.iter_name.clone());
            self.iter_index_tok = self.iter_name_tok.clone();
            self.iter_name_tok = meta.get_current_token();
            self.iter_name = variable(meta, variable_name_extensions())?;
        }
        token(meta, "in")?;
        // Parse iterable expression
        syntax(meta, &mut self.iter_expr)?;
        // Parse loop body
        syntax(meta, &mut self.block)?;
        Ok(())
    }
}

impl TranslateModule for IterLoop {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let iter_lines = self.iterates_lines();

        // Optimize range loops
        if iter_lines.is_none() {
            if let Some(ExprType::Range(range)) = &self.iter_expr.value {
                return self.translate_range_loop(range, meta);
            }
        }

        let iter_name_str = get_variable_name(&self.iter_name, self.iter_global_id);
        let iter_name = raw_fragment!("{}", iter_name_str);

        let fifo_var = format!("__AMBER_FIFO_{}", meta.gen_value_id());
        let pid_var = format!("__AMBER_PID_{}", meta.gen_value_id());

        // empty modifier statement to be inserted between loop suffix and the running block.
        // reserved for modifying key/index before any code is executed.
        // currently only used in ash target to set initial index variable to actual key value
        let mut modifier = None::<FragmentKind>;
        // runs after the code block
        let mut post_modifier = None::<FragmentKind>;

        let for_loop_prefix = match iter_lines.clone() {
            // NOTE: The same read-loop pattern also exists in lines.rs (LinesInvocation::translate).
            // If you change this, update that one too.
            Some(lines) => {
                let path = (*lines.path)
                    .as_ref()
                    .map(|p| p.translate(meta))
                    .expect("Cannot read lines without provided path");

                let has_sudo = lines.modifier.is_sudo || meta.sudoed;
                let sudo_prefix =
                    meta.with_sudoed(has_sudo, |meta| meta.gen_sudo_prefix().to_frag());

                // Using only suppress to hide stderr, as stdout is passed to arr
                let suppress = meta.with_suppress(
                    lines.modifier.is_suppress
                        || meta.suppress
                        || lines.modifier.is_silent
                        || meta.silenced,
                    |meta| meta.gen_suppress().to_frag(),
                );

                // Producer writes into the FIFO in the background so that:
                // - sudo works (process substitution `<(sudo ...)` strips sudo's TTY access)
                // - the producer's exit status is properly captured via `wait`
                let producer = if has_sudo {
                    fragments!(
                        sudo_prefix,
                        " cat ",
                        path,
                        suppress,
                        raw_fragment!(" >\"${fifo_var}\" &")
                    )
                } else {
                    fragments!("cat ", path, suppress, raw_fragment!(" >\"${fifo_var}\" &"))
                };

                BlockFragment::new(
                    vec![
                        raw_fragment!("{fifo_var}=$(mktemp -u) || exit 1"), // panic if fifo cannot be created
                        raw_fragment!("mkfifo \"${fifo_var}\" || exit 1"),
                        producer,
                        raw_fragment!("{pid_var}=$!"),
                        raw_fragment!(
                            "while IFS= read -r {iter_name_str} || [ -n \"${iter_name_str}\" ]; do"
                        ),
                    ],
                    false,
                )
                .to_frag()
            }
            None if matches!(meta.target.shell, ShellType::Ash) && matches!(self.iter_expr.kind, Type::Array(_)) => {
                // we use unquoted array variable and default word splitting to automatically iterate over indexes
                // ${array} -> 0 1 2 3 4 5 ...
                let mut iterator = self.iter_expr.translate(meta);
                
                if let FragmentKind::VarExpr(var) = iterator.clone() {
                    let mut var_name = var.get_name();
                    // if the variable is a reference to array,
                    // we need a different dereference variable to get the keys instead of values
                    if var.is_ref {
                        iterator = raw_fragment!("${{{var_name}_keys}}");
                        meta.stmt_queue.push_back(
                            raw_fragment!("eval \"{var_name}_keys=\\\"\\${{${var_name}}}\\\"\"")
                        );
                        var_name = format!("${{{var_name}}}");
                    } else {
                        iterator = var.with_render_type(ArrayKeys).to_frag();
                    }
                    modifier = Some(raw_fragment!("eval \"{iter_name_str}=\\\"\\${{{var_name}_${{{iter_name_str}}}}}\\\"\""));
                }
                fragments!(
                    "for ",
                    iter_name,
                    " in ",
                    iterator,
                    "; do"
                )
            }
            None => match (&self.iter_index, self.iter_expr.translate(meta)) {
                (Some(index), FragmentKind::VarExpr(array))
                    if matches!(self.iter_expr.value, Some(ExprType::VariableGet(_))) =>
                {
                    let index = get_variable_name(index, self.iter_index_global_id);
                    return self.translate_indexed_array(meta, array, &index, &iter_name_str);
                }
                (_, values) => fragments!("for ", iter_name, " in ", values, "; do"),
            },
        };

        let for_loop_suffix = match iter_lines {
            Some(lines) => BlockFragment::new(
                vec![
                    raw_fragment!("done <\"${fifo_var}\""),
                    raw_fragment!("wait ${pid_var}"),
                    raw_fragment!("rm -f \"${fifo_var}\""),
                    lines.propagation.translate(meta),
                ],
                false,
            )
            .to_frag(),
            None => fragments!("done"),
        };

        if let (Some(index), global_id) = (self.iter_index.as_ref(), self.iter_index_global_id) {
            let indent = TranslateMetadata::single_indent();
            let index = get_variable_name(index, global_id);
            if matches!(meta.target.shell, ShellType::Ash) {
                // since ash array implementation iterates over indexes directly, 
                // we rebind the index variable to the element variable 
                // before it gets rewritten back to the actual element value.
                modifier = Some(raw_fragment!(
                    "{indent}{index}=\"${{{iter_name_str}}}\";\n{indent}{}", 
                    modifier.unwrap().to_string(meta)
                ));
            } else {
                meta.stmt_queue.push_back(
                    raw_fragment!("{index}=0;")
                );
                post_modifier = Some(raw_fragment!("{indent}(( {index}++ )) || true"));
        match (self.iter_index.as_ref(), self.iter_index_global_id) {
            (Some(index), global_id) => {
                let indent = TranslateMetadata::single_indent();
                let index = get_variable_name(index, global_id);
                // Start at -1 and advance before the body, so `continue` cannot skip it
                BlockFragment::new(
                    vec![
                        RawFragment::from(format!("{index}=-1;")).to_frag(),
                        for_loop_prefix,
                        RawFragment::from(format!("{indent}(( {index}++ )) || true")).to_frag(),
                        self.block.translate(meta),
                        for_loop_suffix,
                    ],
                    false,
                )
                .to_frag()
            }
        }
        BlockFragment::new(
                vec![
                    for_loop_prefix,
                    modifier.unwrap_or_default(),
                    self.block.translate(meta),
                    post_modifier.unwrap_or_default(),
                    for_loop_suffix
                ],
                false,
            )
            .to_frag()
    }
}

impl TypeCheckModule for IterLoop {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.iter_expr.typecheck(meta)?;

        // Determine iterator type after typechecking
        self.iter_type = match self.iter_expr.get_type() {
            Type::Array(kind) => *kind,
            t if t.is_allowed_in(&Type::array_of(Type::Generic)) => Type::Generic,
            _ => {
                let pos = self.iter_expr.get_position();
                return error_pos!(meta, pos, "Expected iterable");
            }
        };

        // Create iterator variable
        meta.with_push_scope(true, |meta| {
            let var = VariableDecl::new(self.iter_name.clone(), self.iter_type.clone()).with_warn(
                VariableDeclWarn::from_token(meta, self.iter_name_tok.clone()),
            );
            self.iter_global_id = meta.add_var(var);
            if let Some(index) = self.iter_index.as_ref() {
                let var = VariableDecl::new(index.clone(), Type::Int).with_warn(
                    VariableDeclWarn::from_token(meta, self.iter_index_tok.clone()),
                );
                self.iter_index_global_id = meta.add_var(var);
            }
            // Save loop context state and set it to true
            meta.with_context_fn(Context::set_is_loop_ctx, true, |meta| {
                // Type-check the loop body
                self.block.typecheck(meta)?;
                Ok(())
            })?;
            Ok(())
        })?;

        Ok(())
    }
}

impl IterLoop {
    fn translate_indexed_array(
        &self,
        meta: &mut TranslateMetadata,
        array: VarExprFragment,
        index: &str,
        item: &str,
    ) -> FragmentKind {
        let id = meta.gen_value_id();
        let pos = format!("__AMBER_POS_{id}");
        let local = meta.fun_frag_sig.is_some();
        let mut statements = vec![if local {
            raw_fragment!("typeset {index} {item} {pos}=0")
        } else {
            raw_fragment!("{pos}=0")
        }];

        // The shell snapshots values when entering the for loop. Snapshot keys in
        // the same order and advance before the body so continue cannot skip it.
        let next_index = if matches!(meta.target.shell, ShellType::Zsh) {
            // Under emulate ksh, Zsh arrays are dense and zero-based.
            raw_fragment!("$(({pos}++))")
        } else {
            let keys = VarStmtFragment::new(
                &format!("AMBER_KEYS_{id}"),
                Type::array_of(Type::Int),
                array
                    .clone()
                    .with_render_type(VarRenderType::ArrayKeys)
                    .to_frag(),
            )
            .with_local(local);
            let key = VarExprFragment::from_stmt(&keys)
                .with_index_by_value(VarIndexValue::Index(raw_fragment!("{pos}++")));
            statements.push(keys.to_frag());
            key.to_frag()
        };
        let indent = TranslateMetadata::single_indent();
        statements.extend([
            fragments!(raw_fragment!("for {item} in "), array.to_frag(), "; do"),
            fragments!(raw_fragment!("{indent}{index}="), next_index),
            self.block.translate(meta),
            fragments!("done"),
        ]);
        BlockFragment::new(statements, false).to_frag()
    }

    fn iterates_lines(&self) -> Option<LinesInvocation> {
        if let Some(ExprType::LinesInvocation(value)) = &self.iter_expr.value {
            Some(value.clone())
        } else {
            None
        }
    }
}

crate::impl_documentation_noop!(IterLoop);

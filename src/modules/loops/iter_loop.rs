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
use crate::translate::fragments::var_expr::VarExprFragment;
use crate::translate::module::TranslateModule;
use crate::utils::context::{Context, VariableDecl, VariableDeclWarn};
use crate::utils::metadata::{ParserMetadata, TranslateMetadata};
use crate::utils::ShellType;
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

        // A two-variable loop over an array variable needs the array's actual keys.
        // Counting yielded values makes the index wrong after an element has been
        // removed or an assignment has left a gap in the array.
        let array_key_loop = if self.iter_index.is_some() && iter_lines.is_none() {
            match self.iter_expr.value.as_ref() {
                Some(ExprType::VariableGet(variable)) => Some((
                    get_variable_name(
                        variable.get_declaration_name(),
                        variable.get_global_id(),
                    ),
                    format!("__AMBER_ARRAY_KEY_{}", meta.gen_value_id()),
                    variable.is_ref(),
                )),
                _ => None,
            }
        } else {
            None
        };
        // Zsh uses an arithmetic loop, so save its initial array length before the body runs.
        let array_key_bound =
            if matches!(meta.target.shell, ShellType::Zsh) && array_key_loop.is_some() {
                Some(format!("__AMBER_ARRAY_LEN_{}", meta.gen_value_id()))
            } else {
                None
            };
        // Keep a structured read so dead-code elimination retains the loop's source array.
        let array_length = match self.iter_expr.value.as_ref() {
            Some(ExprType::VariableGet(variable)) if array_key_loop.is_some() => {
                Some(
                    VarExprFragment::new(variable.get_declaration_name(), variable.get_type())
                        .with_global_id(variable.get_global_id())
                        .with_ref(variable.is_ref())
                        .with_length_getter(true)
                        .to_frag(),
                )
            }
            _ => None,
        };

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
            None => match array_key_loop.as_ref() {
                Some((array_name, key_name, is_ref)) => {
                    let index = get_variable_name(
                        self.iter_index.as_ref().unwrap(),
                        self.iter_index_global_id,
                    );
                    let key_iterator = match (meta.target.shell, is_ref) {
                        (ShellType::BashLegacy, true) => {
                            let key_expansion = ["\\${!${", array_name, "}[@]}"].concat();
                            format!(
                                "for {key_name} in $(eval \"printf '%s\\\\n' \\\"{key_expansion}\\\"\"); do"
                            )
                        }
                        (ShellType::BashModern, _)
                        | (ShellType::BashLegacy, _)
                        | (ShellType::Ksh, _) => {
                            format!("for {key_name} in \"${{!{array_name}[@]}}\"; do")
                        }
                        (ShellType::Zsh, _) => {
                            // Under `emulate ksh`, Zsh arrays are dense and zero-based.
                            // Enumerate their positions directly; `(k)` returns values for
                            // indexed arrays, not their numeric indices.
                            let bound = array_key_bound.as_ref().unwrap();
                            format!(
                                "for (( {key_name}=0; {key_name} < {bound}; {key_name}++ )); do"
                            )
                        }
                    };
                    let source_index = format!("{index}=${{{key_name}}}");
                    let source_value = match (meta.target.shell, is_ref) {
                        (ShellType::BashLegacy, true) => {
                            let value_expansion = ["\\${${", array_name, "}[${", key_name, "}]}"]
                                .concat();
                            format!("eval \"{iter_name_str}=\\\"{value_expansion}\\\"\"")
                        }
                        (ShellType::Zsh, true) => format!(
                            "{iter_name_str}=\"${{${{(P){array_name}}}[${{{key_name}}}]}}\""
                        ),
                        _ => format!("{iter_name_str}=\"${{{array_name}[{key_name}]}}\""),
                    };
                    let mut key_loop = Vec::new();
                    let array_length = array_length.clone().unwrap();
                    if let Some(bound) = &array_key_bound {
                        if meta.fun_frag_sig.is_some() {
                            key_loop.push(
                                RawFragment::from(format!("local {key_name} {bound}")).to_frag(),
                            );
                        }
                        key_loop.push(fragments!(
                            RawFragment::from(format!("{bound}=")).to_frag(),
                            array_length
                        ));
                    } else {
                        key_loop.push(fragments!(": ", array_length));
                    }
                    key_loop.extend([
                        RawFragment::from(key_iterator).to_frag(),
                        RawFragment::from(source_index).to_frag(),
                        RawFragment::from(source_value).to_frag(),
                    ]);
                    BlockFragment::new(key_loop, false).to_frag()
                }
                None => fragments!(
                    "for ",
                    iter_name,
                    " in ",
                    self.iter_expr.translate(meta),
                    "; do"
                ),
            },
        };

        let for_loop_suffix = match iter_lines {
            Some(lines) => BlockFragment::new(
                vec![
                    raw_fragment!("done <\"${fifo_var}\""),
                    raw_fragment!("wait ${pid_var}"),
                    raw_fragment!("rm -f \"${fifo_var}\""),
                    lines.failure_handler.translate(meta),
                ],
                false,
            )
            .to_frag(),
            None => fragments!("done"),
        };

        match (self.iter_index.as_ref(), self.iter_index_global_id) {
            (Some(index), global_id) => {
                let indent = TranslateMetadata::single_indent();
                let index = get_variable_name(index, global_id);
                let index_update = if array_key_loop.is_some() {
                    FragmentKind::Empty
                } else {
                    RawFragment::from(format!("{indent}(( {index}++ )) || true")).to_frag()
                };
                BlockFragment::new(
                    vec![
                        if array_key_loop.is_some() {
                            FragmentKind::Empty
                        } else {
                            RawFragment::from(format!("{index}=0;")).to_frag()
                        },
                        for_loop_prefix,
                        self.block.translate(meta),
                        index_update,
                        for_loop_suffix,
                    ],
                    false,
                )
                .to_frag()
            }
            _ => BlockFragment::new(
                vec![for_loop_prefix, self.block.translate(meta), for_loop_suffix],
                false,
            )
            .to_frag(),
        }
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
    fn iterates_lines(&self) -> Option<LinesInvocation> {
        if let Some(ExprType::LinesInvocation(value)) = &self.iter_expr.value {
            Some(value.clone())
        } else {
            None
        }
    }
}

crate::impl_documentation_noop!(IterLoop);

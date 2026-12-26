use crate::fragments;
use crate::modules::command::modifier::CommandModifier;
use crate::modules::condition::failure_propagation::FailurePropagation;
use crate::modules::expression::expr::Expr;
use crate::modules::prelude::*;
use crate::modules::types::{Type, Typed};
use crate::raw_fragment;
use crate::translate::fragments::var_stmt::VarStmtFragment;
use crate::utils::ShellType;
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "lock"]
#[kind = "builtin_stmt"]
pub struct Lock {
    path: Option<Expr>,
    modifier: CommandModifier,
    propagation: FailurePropagation,
}

impl SyntaxModule<ParserMetadata> for Lock {
    syntax_name!("Lock");

    fn new() -> Self {
        Lock {
            path: None,
            modifier: CommandModifier::new_expr(),
            propagation: FailurePropagation::None,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        syntax(meta, &mut self.modifier)?;

        self.modifier.use_modifiers(meta, |_, meta| {
            let tok = meta.get_current_token();
            let position = meta.get_index();
            token(meta, "lock")?;

            if !meta.context.is_main_ctx && !meta.context.is_test_ctx {
                return error!(
                    meta,
                    tok,
                    "The `lock` builtin can only be used in the main block or test blocks"
                );
            }

            if token(meta, "(").is_ok() {
                if token(meta, ")").is_err() {
                    let mut expr = Expr::new();
                    syntax(meta, &mut expr)?;
                    self.path = Some(expr);
                    token(meta, ")")?;
                } else {
                    self.path = None;
                }
            } else {
                let tok = meta.get_token_at(position);
                let warning = Message::new_warn_at_token(meta, tok)
                    .message("Calling a builtin without parentheses is deprecated");
                meta.add_message(warning);
                let mut expr = Expr::new();
                syntax(meta, &mut expr)?;
                self.path = Some(expr);
            }

            self.propagation = FailurePropagation::parse(meta)?;
            Ok(())
        })
    }
}

impl TypeCheckModule for Lock {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.modifier.use_modifiers(meta, |_, meta| {
            if let Some(ref mut expr) = self.path {
                expr.typecheck(meta)?;

                let path_type = expr.get_type();
                if path_type != Type::Text {
                    let position = expr.get_position();
                    return error_pos!(meta, position => {
                        message: "Builtin function `lock` can only be used with values of type Text",
                        comment: format!("Given type: {}, expected type: {}", path_type, Type::Text)
                    });
                }
            }

            Ok(())
        })
    }
}

impl TranslateModule for Lock {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let lock_var_id = meta.gen_value_id();
        let lock_path_expr = self
            .path
            .as_ref()
            .map(|expr| expr.translate(meta))
            // Set a default path using TMPDIR (falls back to /tmp)
            .unwrap_or(raw_fragment!("${{TMPDIR:-/tmp}}/${{0##*/}}.lock"));

        let lock_var_stmt = VarStmtFragment::new(
            &format!("__lock_file_{}", lock_var_id),
            Type::Text,
            lock_path_expr,
        )
        .with_global_id(lock_var_id);
        let lock_var_expr = meta.push_ephemeral_variable(lock_var_stmt);
        let lock_var_frag = lock_var_expr.with_quotes(false).to_frag();

        // A subshell inherits variables but not the parent's EXIT trap.
        let depth = match meta.target.shell {
            ShellType::Ksh => "$((.sh.subshell))",
            ShellType::Zsh => "$ZSH_SUBSHELL",
            ShellType::BashModern | ShellType::BashLegacy => "$BASH_SUBSHELL",
            ShellType::Ash => "$SUBSHELL_PID"
        };
        // Install EXIT only for the first lock in this shell. A caller may
        // wrap Amber's cleanup between acquisitions to run its own shutdown work.

        // POSIX shell doesn't provide any subshell variable,
        // so we extract the subshell PID from /proc/self/stat and compare those.
        // To preserve filenames with space, we use custom IFS `|` for `for` iterator
        let register_lock = if matches!(meta.target.shell, ShellType::Ash) {
            fragments!(
                raw_fragment!(
                    r#"read -r __stat < /proc/self/stat
SUBSHELL_PID="${{__stat%% *}}"
if [ "${{__amber_lock_scope:-}}" != "{depth}" ]; then
    __amber_lock_scope={depth}
    __amber_cleanup_files=""#
                ),
                lock_var_frag.clone(),
                r#""
    __amber_cleanup_locks() { 
        __original_ifs="$IFS"; 
        IFS='|'; 
        for f in ${__amber_cleanup_files}; do rm -f -- "$f"; done; 
        IFS="$__original_ifs"; 
    }
    if [ "${__amber_temp_scope:-}" = "$__amber_lock_scope" ]; then
        trap __amber_cleanup_dirs EXIT
    else
        trap __amber_cleanup_locks EXIT
    fi
else
    __amber_cleanup_files="${__amber_cleanup_files}|"#,
                lock_var_frag.clone(),
                "\"\nfi"
            )
        } else {
            fragments!(
                raw_fragment!(
                    r#"if [ "${{__amber_lock_scope:-}}" != "{depth}" ]; then
    __amber_lock_scope={depth}
    __amber_cleanup_files=( ""#
                ),
                lock_var_frag.clone(),
                r#"" )
    __amber_cleanup_locks() { for f in "${__amber_cleanup_files[@]}"; do rm -f -- "$f"; done; }
    if [ "${__amber_temp_scope:-}" = "$__amber_lock_scope" ]; then
        trap __amber_cleanup_dirs EXIT
    else
        trap __amber_cleanup_locks EXIT
    fi
else
    __amber_cleanup_files+=( ""#,
                lock_var_frag.clone(),
                "\" )\nfi"
            )
    };
        let blocker = BlockFragment::new(
            vec![
                fragments!(
                    "if ( set -o noclobber; echo $$ > \"",
                    lock_var_frag.clone(),
                    "\" ) 2>/dev/null; then"
                ),
                BlockFragment::new(
                    vec![
                        fragments!("touch \"", lock_var_frag.clone(), "\""),
                        register_lock,
                    ],
                    true,
                )
                .to_frag(),
                raw_fragment!("else"),
                BlockFragment::new(vec![raw_fragment!("false")], true).to_frag(),
                raw_fragment!("fi"),
            ],
            false,
        );

        BlockFragment::new(
            vec![blocker.to_frag(), self.propagation.translate(meta)],
            false,
        )
        .to_frag()
    }
}

crate::impl_documentation_noop!(Lock);

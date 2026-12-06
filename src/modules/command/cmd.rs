use super::modifier::CommandModifier;
use crate::modules::condition::failure_handler::FailureHandler;
use crate::modules::expression::interpolated_region::{
    parse_interpolated_region, InterpolatedRegionType,
};
use crate::modules::expression::literal::text::TextPart;
use crate::modules::prelude::*;
use crate::modules::types::{Type, Typed};
use crate::raw_fragment;
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone)]
pub struct Command {
    parts: Vec<TextPart>,
    modifier: CommandModifier,
    failure_handler: FailureHandler,
}

impl Typed for Command {
    fn get_type(&self) -> Type {
        Type::Text
    }
}

impl SyntaxModule<ParserMetadata> for Command {
    syntax_name!("Command");

    fn new() -> Self {
        Command {
            parts: vec![],
            modifier: CommandModifier::new_expr(),
            failure_handler: FailureHandler::new(),
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        syntax(meta, &mut self.modifier)?;
        self.modifier.use_modifiers(meta, |_this, meta| {
            let tok = meta.get_current_token();
            self.parts = parse_interpolated_region(meta, &InterpolatedRegionType::Command)?;

            // Set position for failure handler
            let position = PositionInfo::from_between_tokens(meta, tok.clone(), meta.get_current_token());
            self.failure_handler.set_position(position.clone());

            // Try to parse failure handler (failed, succeeded, or exited)
            match syntax(meta, &mut self.failure_handler) {
                Ok(_) => Ok(()),
                Err(Failure::Quiet(_)) => {
                    // No failure handler found
                    error!(meta, tok => {
                        message: "The command can potentially fail. Use '?', 'failed', 'succeeded', or 'exited' to manage its result.",
                        comment: "You can use '?' to propagate failure, 'failed' block to handle failure, 'succeeded' block to handle success, 'exited' block to handle both, or 'trust' modifier to ignore results"
                    })
                },
                Err(err) => Err(err)
            }
        })
    }
}

impl TypeCheckModule for Command {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.modifier.use_modifiers(meta, |modifier, meta| {
            for part in self.parts.iter_mut() {
                part.typecheck(meta)?;
            }
            if modifier.is_trust && self.failure_handler.is_question_mark {
                let tok = meta.get_current_token();
                return error!(meta, tok, "The '?' operator cannot be used with the 'trust' modifier because 'trust' ignores failure while '?' propagates it");
            }

            self.failure_handler.typecheck(meta)
        })
    }
}

impl TranslateModule for Command {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let command = self.translate_command(meta);
        // Rearrange the translated command to be an expression or statement
        if meta.expr_ctx {
            self.translate_as_expr(command, meta)
        } else {
            self.translate_as_stmt(command, meta)
        }
    }
}

impl Command {
    fn translate_command(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let is_silenced = self.modifier.is_silent || meta.silenced;
        let is_suppress = self.modifier.is_suppress || meta.suppress;
        let is_sudoed = self.modifier.is_sudo || meta.sudoed;

        let translation = meta.with_silenced(is_silenced, |meta| {
            meta.with_suppress(is_suppress, |meta| {
                meta.with_sudoed(is_sudoed, |meta| {
                    let parts = TextPart::to_interpolable_parts(&self.parts, meta);
                    InterpolableFragment::new(parts, InterpolableRenderType::GlobalContext)
                        .to_frag()
                })
            })
        });

        let silent = meta.with_silenced(is_silenced, |meta| meta.gen_silent().to_frag());
        let suppress = meta.with_suppress(is_suppress, |meta| meta.gen_suppress().to_frag());
        let sudo_prefix = meta.with_sudoed(is_sudoed, |meta| meta.gen_sudo_prefix().to_frag());
        ListFragment::new(vec![sudo_prefix, translation, suppress, silent])
            .with_spaces()
            .to_frag()
    }

    fn translate_as_stmt(&self, command: FragmentKind, meta: &mut TranslateMetadata) -> FragmentKind {
        // Background commands (`cmd &`) capture the status separately.
        // `&&` after `&` is a syntax error, and `$?` would only reflect the
        // job-launch status anyway
        if Self::is_background(&command, meta) {
            meta.stmt_queue.push_back(command);
            return self.failure_handler.translate(meta);
        }
        // Capture the status on the same line as the command so ShellCheck
        // does not flag it when the command is `echo` or `printf` (SC2320)
        let combined = self.failure_handler.translate_inline_capture(command);
        meta.stmt_queue.push_back(combined);
        self.failure_handler.translate_check(meta)
    }

    fn translate_as_expr(
        &self,
        command: FragmentKind,
        meta: &mut TranslateMetadata,
    ) -> FragmentKind {
        if meta.assign_ctx && !self.failure_handler.is_question_mark {
            let (status_name, check) = self.failure_handler.deferred_check(meta);
            meta.stmt_queue
                .push_back(self.failure_handler.status_declaration(meta, &status_name));
            let id = meta.gen_value_id();
            let value = SubprocessFragment::new(command).to_frag();
            let var_stmt = VarStmtFragment::new("command", Type::Text, value)
                .with_global_id(id)
                .with_ephemeral(true)
                .with_local(meta.fun_frag_sig.is_some());
            let var_expr = VarExprFragment::from_stmt(&var_stmt);
            let suffix = raw_fragment!("&& {status_name}=0 || {status_name}=$?");
            meta.stmt_queue.push_back(
                ListFragment::new(vec![var_stmt.to_frag(), suffix])
                    .with_spaces()
                    .to_frag(),
            );
            meta.deferred_queue.push_back(check);
            return var_expr.to_frag();
        }
        let id = meta.gen_value_id();
        let value = SubprocessFragment::new(command).to_frag();
        let var_stmt = VarStmtFragment::new("command", Type::Text, value)
            .with_global_id(id)
            .with_ephemeral(true)
            .with_local(meta.fun_frag_sig.is_some());
        let var_expr = VarExprFragment::from_stmt(&var_stmt);
        meta.stmt_queue.push_back(
            self.failure_handler
                .translate_inline_capture(var_stmt.to_frag()),
        );
        let handler = self.failure_handler.translate_check(meta);
        meta.stmt_queue.push_back(handler);
        var_expr.to_frag()
    }

    /// Whether the rendered command ends with a lone `&` (and not `&&`)
    fn is_background(command: &FragmentKind, meta: &mut TranslateMetadata) -> bool {
        let rendered = command.clone().to_string(meta);
        let rendered = rendered.trim_end();
        rendered.ends_with('&') && !rendered.ends_with("&&")
    }
}

crate::impl_documentation_noop!(Command);

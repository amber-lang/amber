use super::modifier::CommandModifier;
use crate::modules::condition::failure_handler::FailureHandler;
use crate::modules::condition::failure_propagation::FailurePropagation;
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
    propagation: FailurePropagation,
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
            propagation: FailurePropagation::None,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        syntax(meta, &mut self.modifier)?;
        self.modifier.use_modifiers(meta, |_this, meta| {
            self.parts = parse_interpolated_region(meta, &InterpolatedRegionType::Command)?;
            self.propagation = FailurePropagation::parse(meta)?;
            Ok(())
        })
    }
}

impl TypeCheckModule for Command {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.modifier.use_modifiers(meta, |modifier, meta| {
            for part in self.parts.iter_mut() {
                part.typecheck(meta)?;
            }
            if modifier.is_trust && self.propagation.is_propagated() {
                let tok = meta.get_current_token();
                return error!(meta, tok, "The '?' operator cannot be used with the 'trust' modifier because 'trust' ignores failure while '?' propagates it");
            }
            Ok(())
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
    /// Checks if the command certainly ends the script with `exit`. This is not the case in a
    /// pipeline, in the background, with `sudo` or with a redirection, which can fail first
    pub fn ends_script(&self, meta: &ParserMetadata) -> bool {
        if self.modifier.is_sudo || meta.context.is_sudo_ctx {
            return false;
        }
        // The value of an expression is not known, but it is always a part of a word
        let code: String = self.parts.iter().map(|part| match part {
            TextPart::String(text) => text.as_str(),
            TextPart::Expr(_) => "_",
        }).collect();
        let list = code.trim_start().split([';', '\n']).next().unwrap_or_default();
        let list = list.replace("&&", "\n").replace("||", "\n");
        if list.contains(['&', '|']) {
            return false;
        }
        let mut words = list.lines().next().unwrap_or_default().split_whitespace();
        let is_exit = words.next() == Some("exit");
        // With more than one argument the shell reports an error and goes on. Bash also goes on
        // after `exit --help`, so there is no warning for an argument with a dash
        let is_plain = words.next().unwrap_or_default().chars().all(|c| {
            c.is_ascii_alphanumeric() || "_$?".contains(c)
        });
        is_exit && is_plain && words.next().is_none()
    }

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
        let body = ListFragment::new(vec![sudo_prefix, translation])
            .with_spaces()
            .to_frag();
        if !is_silenced && !is_suppress {
            return body;
        }

        // Shell brace groups require at least one command.
        let body = if self
            .parts
            .iter()
            .all(|part| matches!(part, TextPart::String(text) if text.trim().is_empty()))
        {
            raw_fragment!(":")
        } else {
            body
        };

        // Redirect the whole list, letting explicit redirects inside it take precedence.
        // A newline terminates the list even after a comment, semicolon or background job.
        let group =
            ListFragment::new(vec![raw_fragment!("{{ "), body, raw_fragment!("\n}}")]).to_frag();
        ListFragment::new(vec![group, suppress, silent])
            .with_spaces()
            .to_frag()
    }

    fn translate_as_stmt(&self, command: FragmentKind, meta: &mut TranslateMetadata) -> FragmentKind {
        // Background commands (`cmd &`) capture the status separately.
        // `&&` after `&` is a syntax error, and `$?` would only reflect the
        // job-launch status anyway
        if Self::is_background(&command, meta) {
            meta.stmt_queue.push_back(command);
            return self.propagation.translate(meta);
        }
        // Capture the status on the same line as the command so ShellCheck
        // does not flag it when the command is `echo` or `printf` (SC2320)
        let combined = FailureHandler::translate_inline_capture(command);
        meta.stmt_queue.push_back(combined);
        self.propagation.translate_check(meta)
    }

    fn translate_as_expr(&self, command: FragmentKind, meta: &mut TranslateMetadata) -> FragmentKind {
        let handler = self.propagation.translate(meta);
        let id = meta.gen_value_id();
        let value = SubprocessFragment::new(command).to_frag();
        let var_stmt = VarStmtFragment::new("command", Type::Text, value).with_global_id(id);
        let var_expr = meta.push_ephemeral_variable(var_stmt);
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

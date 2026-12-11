use crate::fragments;
use crate::modules::command::modifier::CommandModifier;
use crate::modules::condition::failure_propagation::FailurePropagation;
use crate::modules::expression::expr::Expr;

use crate::modules::prelude::*;
use crate::modules::types::{Type, Typed};
use amber_meta::AutoKeyword;
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "mv"]
#[kind = "builtin_stmt"]
pub struct Mv {
    source: Box<Expr>,
    destination: Box<Expr>,
    modifier: CommandModifier,
    propagation: FailurePropagation,
}

impl SyntaxModule<ParserMetadata> for Mv {
    syntax_name!("MoveFiles");

    fn new() -> Self {
        Mv {
            source: Box::new(Expr::new()),
            destination: Box::new(Expr::new()),
            propagation: FailurePropagation::None,
            modifier: CommandModifier::new_expr(),
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        syntax(meta, &mut self.modifier)?;
        self.modifier.use_modifiers(meta, |_this, meta| {
            let position = meta.get_index();
            token(meta, "mv")?;

            if token(meta, "(").is_ok() {
                syntax(meta, &mut *self.source)?;
                token(meta, ",")?;
                syntax(meta, &mut *self.destination)?;
                token(meta, ")")?;
            } else {
                let tok = meta.get_token_at(position);
                let warning = Message::new_warn_at_token(meta, tok)
                    .message("Calling a builtin without parentheses is deprecated");
                meta.add_message(warning);

                syntax(meta, &mut *self.source)?;
                syntax(meta, &mut *self.destination)?;
            }

            // Handle optional failure handler (failed/succeeded/exited blocks)
            self.propagation = FailurePropagation::parse(meta)?;
            Ok(())
        })
    }
}

impl TypeCheckModule for Mv {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.modifier.use_modifiers(meta, |_, meta| {
            self.source.typecheck(meta)?;
            self.destination.typecheck(meta)?;

            let source_type = self.source.get_type();
            if source_type != Type::Text {
                let position = self.source.get_position();
                return error_pos!(meta, position => {
                    message: "Builtin function `mv` can only be used with values of type Text",
                    comment: format!("Given type: {}, expected type: {}", source_type, Type::Text)
                });
            }

            let dest_type = self.destination.get_type();
            if dest_type != Type::Text {
                let position = self.destination.get_position();
                return error_pos!(meta, position => {
                    message: "Builtin function `mv` can only be used with values of type Text",
                    comment: format!("Given type: {}, expected type: {}", dest_type, Type::Text)
                });
            }

            Ok(())
        })
    }
}

impl TranslateModule for Mv {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let source = self.source.translate(meta);
        let destination = self.destination.translate(meta);
        let handler = self.propagation.translate(meta);
        let sudo_prefix = meta.with_sudoed(self.modifier.is_sudo || meta.sudoed, |meta| {
            meta.gen_sudo_prefix().to_frag()
        });
        let silent = meta.with_silenced(self.modifier.is_silent || meta.silenced, |meta| {
            meta.gen_silent().to_frag()
        });
        let suppress = meta.with_suppress(self.modifier.is_suppress || meta.suppress, |meta| {
            meta.gen_suppress().to_frag()
        });
        let translation = fragments!("mv ", source, " ", destination);

        BlockFragment::new(
            vec![
                ListFragment::new(vec![sudo_prefix, translation, suppress, silent])
                    .with_spaces()
                    .to_frag(),
                handler,
            ],
            false,
        )
        .to_frag()
    }
}

crate::impl_documentation_noop!(Mv);

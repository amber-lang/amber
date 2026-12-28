use crate::modules::command::modifier::CommandModifier;
use crate::modules::condition::failure_propagation::FailurePropagation;
use crate::modules::expression::expr::Expr;

use crate::modules::prelude::*;
use crate::modules::types::{Type, Typed};
use crate::utils::ParserMetadata;
use crate::utils::ShellType;
use crate::{fragments, raw_fragment};
use heraclitus_compiler::prelude::*;

#[derive(Debug, Clone, AutoKeyword)]
#[keyword = "ls"]
#[kind = "builtin_expr"]
pub struct Ls {
    value: Box<Option<Expr>>,
    all: Box<Option<Expr>>,
    recursive: Box<Option<Expr>>,
    modifier: CommandModifier,
    propagation: FailurePropagation,
}

impl Typed for Ls {
    fn get_type(&self) -> Type {
        Type::array_of(Type::Text)
    }
}

impl SyntaxModule<ParserMetadata> for Ls {
    syntax_name!("ListDirectory");

    fn new() -> Self {
        Ls {
            value: Box::new(None),
            all: Box::new(None),
            recursive: Box::new(None),
            modifier: CommandModifier::new_expr(),
            propagation: FailurePropagation::None,
        }
    }

    fn parse(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        syntax(meta, &mut self.modifier)?;
        self.modifier.use_modifiers(meta, |this, meta| {
            token(meta, "ls")?;
            token(meta, "(")?;
            let mut path = Expr::new();
            if syntax(meta, &mut path).is_ok() {
                *self.value = Some(path);
                if token(meta, ",").is_ok() {
                    let mut all_expr = Expr::new();
                    syntax(meta, &mut all_expr)?;
                    *self.all = Some(all_expr);
                    if token(meta, ",").is_ok() {
                        let mut recursive_expr = Expr::new();
                        syntax(meta, &mut recursive_expr)?;
                        *self.recursive = Some(recursive_expr);
                    }
                }
            }
            token(meta, ")")?;

            self.propagation = FailurePropagation::parse(meta)?;

            if let Some(silent_position) = this.silent_position.as_deref() {
                if this.is_silent {
                    return error_pos!(meta, silent_position.clone() => {
                        message: "Builtin `ls` can't be used with the silent modifier.",
                        comment: "You can use the suppress modifier to suppress stderr output."
                    })
                }
            }
            Ok(())
        })
    }
}

impl TypeCheckModule for Ls {
    fn typecheck(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        self.modifier.use_modifiers(meta, |_, meta| {
      if let Some(path) = &mut *self.value {
        path.typecheck(meta)?;
        let path_type = path.get_type();
        if path_type != Type::Text {
          let position = path.get_position();
          return error_pos!(meta,  position => {
              message: "Builtin function `ls` can only be used with 1st argument of type Text",
              comment: format!("Given type: {}, expected type: {}", path_type, Type::Text)
          });
        }
      }
      if let Some(all) = &mut *self.all {
        all.typecheck(meta)?;
        let options_type = all.get_type();
        if options_type != Type::Bool {
          let position = all.get_position();
          return error_pos!(meta, position => {
              message: "Builtin function `ls` can only be used with 2nd argument of type Bool",
              comment: format!("Given type: {}, expected type: {}", options_type, Type::Bool)
          });
        }
      }

      if let Some(recursive) = &mut *self.recursive {
        recursive.typecheck(meta)?;
        let recursive_type = recursive.get_type();
        if recursive_type != Type::Bool {
          let position = recursive.get_position();
          return error_pos!(meta, position => {
              message : "Builtin function `ls` can only be used with 3rd argument of type Bool",
              comment : format!("Given type: {}, expected type: {}", recursive_type, Type::Bool)
          });
        }
      }

      Ok(())
    })
    }
}

impl TranslateModule for Ls {
    fn translate(&self, meta: &mut TranslateMetadata) -> FragmentKind {
        let id = meta.gen_value_id();
        let path_fragment = match &*self.value {
            Some(path_expr) => path_expr.translate(meta),
            None => FragmentKind::Raw(RawFragment::new(".")),
        };

        // Escape backslashes in path for pathname expansion while preserving glob characters.
        let path_var_stmt =
            VarStmtFragment::new("__ls_path", Type::Text, path_fragment).with_global_id(id);
        let path_expr = meta.push_ephemeral_variable(path_var_stmt);
        // Escape backslashes
        meta.stmt_queue.push_back(raw_fragment!(
            "{}=\"${{{}//\\\\/\\\\\\\\}}\"",
            path_expr.get_name(),
            path_expr.get_name()
        ));

        // Only create variables for all/recursive when expressions are provided
        let all_frag = if let Some(all_expr) = &*self.all {
            let all_translate = all_expr.translate(meta);
            let all_var_name = format!("__ls_all_{}", id);
            meta.stmt_queue.push_back(fragments!(
                "(( ",
                all_translate,
                " )) && ",
                raw_fragment!("{}=\"-A\" || {}=\"\"", all_var_name, all_var_name)
            ));
            raw_fragment!("${{{}:+\"${{{}}}\"}}", all_var_name, all_var_name)
        } else {
            FragmentKind::Empty
        };

        let recursive_frag = if let Some(recursive_expr) = &*self.recursive {
            let recursive_translate = recursive_expr.translate(meta);
            let recursive_var_name = format!("__ls_rec_{}", id);
            meta.stmt_queue.push_back(fragments!(
                "(( ",
                recursive_translate,
                " )) && ",
                raw_fragment!(
                    "{}=\"-R\" || {}=\"\"",
                    recursive_var_name,
                    recursive_var_name
                )
            ));
            raw_fragment!("${{{}:+\"${{{}}}\"}}", recursive_var_name, recursive_var_name)
        } else {
            FragmentKind::Empty
        };

        let suppress = meta.with_suppress(self.modifier.is_suppress || meta.suppress, |meta| {
            meta.gen_suppress().to_frag()
        });
        let sudo_prefix = meta.with_sudoed(self.modifier.is_sudo || meta.sudoed, |meta| {
            meta.gen_sudo_prefix().to_frag()
        });

        // `ls` runs outside of a subshell so that its status can be captured
        // Splitting the unquoted path only on newlines keeps spaces while expanding globs
        let listing = ListFragment::new(vec![
            raw_fragment!("IFS=$'\\n';"),
            sudo_prefix,
            fragments!("LC_ALL=C ls -1"),
            all_frag,
            recursive_frag,
            path_expr.to_frag().with_quotes(false),
            suppress,
        ])
        .with_spaces()
        .to_frag();
        let output_stmt = VarStmtFragment::new(
            "__ls_output",
            Type::Text,
            SubprocessFragment::new(listing).to_frag(),
        )
        .with_global_id(meta.gen_value_id());
        let output = meta.push_ephemeral_variable(output_stmt);
        let handler = self.propagation.translate(meta);
        meta.stmt_queue.push_back(handler);

        let var_stmt =
            VarStmtFragment::new("__ls", Type::array_of(Type::Text), FragmentKind::Empty)
                .with_global_id(id);
        let var_expr = meta.push_ephemeral_variable(var_stmt);
        let array = var_expr.get_name();
        let output = output.to_frag();
        // Splits the output into lines. Nothing is read when there is no output,
        // as the here-string would add an empty line
        let read_lines = match meta.target.shell {
            ShellType::BashModern | ShellType::BashLegacy => fragments!(
                "[ -n ", output.clone(), " ] && ", raw_fragment!("IFS=$'\\n' read -rd '' -a {array} <<<"), output
            ),
            // zsh leaves an empty element for the end of the input, which is removed
            ShellType::Zsh => fragments!(
                "[ -n ", output.clone(), " ] && { ", raw_fragment!("IFS=$'\\n' read -rd '' -A {array} <<<"), output, raw_fragment!("; {array}[-1]=(); }}")
            ),
            // ksh is bad at splitting newlines
            ShellType::Ksh => fragments!(
                "[ -n ", output.clone(), " ] && ", raw_fragment!("while read -r __ls_line; do {array}+=(\"${{__ls_line}}\"); done <<<"), output
            ),
            // since ash or POSIX shell does not have arrays at all, we improvise
            ShellType::Ash => raw_fragment!(
                "while read -r __ls_line; do {}=\"${{{}}}${{__ls_line}}\"; done < <(",
                var_expr.get_name(),
                var_expr.get_name()
            )
        };
        meta.stmt_queue.push_back(read_lines);
        var_expr.to_frag()
    }
}

crate::impl_documentation_noop!(Ls);

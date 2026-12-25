use crate::eval_context;
use crate::modules::prelude::*;
use crate::modules::types::Type;
use crate::utils::ShellType;

use super::get_variable_name;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarStmtFragment {
    pub name: String,
    pub global_id: Option<usize>,
    pub index: Option<Box<FragmentKind>>,
    pub kind: Type,
    // This variable is made only for storing a value used by a single expression
    pub is_ephemeral: bool,
    pub is_ref: bool,
    pub is_local: bool,
    // a "workaround" to properly generate array declaration by copying the origin array
    pub is_array_ref: bool,
    pub is_declared: bool,
    // Determines if the variable can be removed when not used
    pub optimize_unused: bool,
    pub operator: String,
    pub value: Box<FragmentKind>,
}

// Represents Bash variable operation such as `=`, `+=`, etc.

impl Default for VarStmtFragment {
    fn default() -> Self {
        VarStmtFragment {
            name: String::new(),
            global_id: None,
            index: None,
            kind: Type::Generic,
            is_ephemeral: false,
            is_ref: false,
            is_local: false,
            is_array_ref: false,
            is_declared: true,
            optimize_unused: true,
            operator: "=".to_string(),
            value: Box::new(FragmentKind::Empty),
        }
    }
}

impl VarStmtFragment {
    pub fn new(name: &str, kind: Type, value: FragmentKind) -> Self {
        VarStmtFragment {
            name: name.to_string(),
            kind,
            value: Box::new(value),
            ..Default::default()
        }
    }

    pub fn with_global_id<T: Into<Option<usize>>>(mut self, id: T) -> Self {
        self.global_id = id.into();
        self
    }

    pub fn with_ref(mut self, is_ref: bool) -> Self {
        self.is_ref = is_ref;
        self
    }

    pub fn with_declared(mut self, is_declared: bool) -> Self {
        self.is_declared = is_declared;
        self
    }

    pub fn with_ephemeral(mut self, is_ephemeral: bool) -> Self {
        self.is_ephemeral = is_ephemeral;
        self
    }

    pub fn with_local(mut self, is_local: bool) -> Self {
        self.is_local = is_local;
        self
    }

    pub fn with_array_ref(mut self, is_array_ref: bool) -> Self {
        self.is_array_ref = is_array_ref;
        self
    }

    pub fn with_index<T: Into<Option<FragmentKind>>>(mut self, index: T) -> Self {
        self.index = index.into().map(Box::new);
        self
    }

    pub fn with_operator(mut self, op: &str) -> Self {
        self.operator = op.to_string();
        self
    }

    pub fn with_optimization_when_unused(mut self, optimize: bool) -> Self {
        self.optimize_unused = optimize;
        self
    }

    pub fn get_name(&self) -> String {
        get_variable_name(&self.name, self.global_id)
    }

    pub fn render_variable_name(&self, meta: &mut TranslateMetadata) -> String {
        let variable = self.get_name();

        if matches!(meta.target.shell, ShellType::Zsh | ShellType::BashLegacy)
            && self.is_ref
            && self.is_declared
        {
            format!("${{{variable}}}")
        } else {
            variable.to_string()
        }
    }

    // Expanding values with [@] silently renumbers sparse indices.
    // Zsh uses dense arrays under emulate ksh.
    fn sparse_source(&self, meta: &TranslateMetadata) -> Option<String> {
        let FragmentKind::VarExpr(source) = self.value.as_ref() else {
            return None;
        };
        (source.render_type == VarRenderType::ArrayWithKeys
            && source.index.is_none()
            && self.kind.is_native_array()
            && self.operator == "="
            && self.index.is_none()
            && !matches!(meta.target.shell, ShellType::Zsh))
        .then(|| source.get_name())
    }

    fn render_variable_statement(self, meta: &mut TranslateMetadata) -> String {
        let var_name = self.render_variable_name(meta);
        let is_running_command = self.value.is_running_command();
        let escape_eval = meta.eval_ctx && matches!(meta.target.shell, ShellType::BashLegacy | ShellType::Zsh);
        let fragment_eval = meta.eval_ctx && !escape_eval;
        let value_eval = fragment_eval && !matches!(self.kind, Type::Num);

        let value = eval_context!(meta, value_eval, { self.value.to_string(meta) });
        let index = self.index.map(|index| {
                eval_context!(meta, fragment_eval, {
                    format!("[{}]", index.to_string(meta))
                })
            }).unwrap_or_default();

        let operator = self.operator;
        let is_append = operator == "+=";
        // An inferred [] may already be a Bash indexed variable. Its scalar
        // slot is index zero. Make that explicit when rebinding a nested array.
        let suffix = if self.kind.is_array() && self.kind.is_handle()
            && matches!(meta.target.shell, ShellType::BashModern | ShellType::BashLegacy)
            && !self.is_local && !self.is_ref && index.is_empty()
        {
            format!("[0]{operator}{value}")
        } else if self.kind.is_native_array() && !self.is_array_ref {
            format!("{index}{operator}({value})")
        } else {
            format!("{index}{operator}{value}")
        };
        // Expand the reference name now, but defer the index and value until eval.
        let assignment = if escape_eval {
            format!("{var_name}{}", escape_for_eval(&suffix))
        } else {
            format!("{var_name}{suffix}")
        };
        match meta.target.shell {
            ShellType::BashModern => {
                // `local` command consumes exit code of command that it is assigned to.
                // To preserve the exit code of the assignment we split the local declaration into two parts.
                if self.is_local {
                    if is_running_command {
                        format!("local {var_name}\n{}{assignment}", meta.gen_indent())
                    } else if self.is_ref {
                        format!("local -n {assignment}")
                    } else {
                        format!("local {assignment}")
                    }
                } else {
                    assignment
                }
            }
            ShellType::BashLegacy | ShellType::Zsh => {
                if self.is_local {
                    if is_running_command {
                        format!("local {var_name}\n{}{assignment}", meta.gen_indent())
                    } else {
                        format!("local {assignment}")
                    }
                } else {
                    assignment
                }
            }
            ShellType::Ksh => {
                if self.is_local && is_running_command {
                    format!("typeset {var_name}\n{}{assignment}", meta.gen_indent())
                } else if self.is_local {
                    // In ksh93, `arr=()` becomes a literal `()` value, and `typeset -a arr`
                    // does not clear an existing value. `typeset -a arr=()` is required to
                    // create a real empty array while preserving overwrite semantics.
                    if self.kind.is_native_array() && value.is_empty() {
                        format!("typeset -a {assignment}")
                    } else if self.is_ref {
                        format!("typeset -n {assignment}")
                    } else if self.kind.is_native_array() {
                        // ksh function-local arrays are required for recursive array operations to keep
                        // each frame isolated once the argument has been rebound through a nameref.
                        format!("typeset {assignment}")
                    } else {
                        format!("typeset {assignment}")
                    }
                } else if self.kind.is_native_array() && value.is_empty() {
                    // typeset inside a function would shadow a global array.
                    // set -A clears the existing binding, but leaves it untyped,
                    // so a subsequent +=() would create a compound value.
                    if is_append {
                        ":".to_string()
                    } else {
                        format!("set -A {var_name}")
                    }
                } else {
                    assignment
                }
            }
        }
    }
}

/// Escapes rendered Bash so that it survives being passed to `eval` in double quotes.
fn escape_for_eval(rendered: &str) -> String {
    let mut result = String::with_capacity(rendered.len());
    for c in rendered.chars() {
        if matches!(c, '\\' | '"' | '$' | '`') {
            result.push('\\');
        }
        result.push(c);
    }
    result
}

impl FragmentRenderable for VarStmtFragment {
    fn to_string(mut self, meta: &mut TranslateMetadata) -> String {
        if let Some(name) = self.sparse_source(meta) {
            self.value = Box::new(FragmentKind::Empty);
            let write = VarStmtFragment::new(
                &self.name,
                Type::Text,
                crate::raw_fragment!("\"${{{name}[__AMBER_KEY]}}\""),
            )
            .with_global_id(self.global_id)
            .with_ref(self.is_ref)
            .with_index(RawFragment::new("__AMBER_KEY").to_frag())
            .to_string(meta);
            let clear = self.to_string(meta);
            let indent = meta.gen_indent();
            return format!(
                "{clear}\n{indent}for __AMBER_KEY in \"${{!{name}[@]}}\"; do {write}; done"
            );
        }
        match meta.target.shell {
            // if array is a direct reference and is already declared, use eval to modify directly
            ShellType::BashLegacy | ShellType::Zsh => {
                if self.is_ref && self.is_declared {
                    let stmt =
                        eval_context!(meta, self.is_ref, { self.render_variable_statement(meta) });
                    format!("eval \"{stmt}\"")
                } else {
                    self.render_variable_statement(meta)
                }
            }
            ShellType::Ksh => {
                if self.kind.is_native_array() && !self.is_declared {
                    let stmt =
                        eval_context!(meta, self.is_ref, { self.render_variable_statement(meta) });
                    format!("eval \"{stmt}\"")
                } else {
                    self.render_variable_statement(meta)
                }
            }
            ShellType::BashModern => self.render_variable_statement(meta),
        }
    }

    fn to_frag(self) -> FragmentKind {
        FragmentKind::VarStmt(self)
    }
}

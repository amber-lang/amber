use crate::{eval_context, raw_fragment};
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

        if matches!(meta.target.shell, ShellType::Zsh | ShellType::BashLegacy | ShellType::Ash)
            && self.is_ref
            && self.is_declared
        {
            format!("${{{variable}}}")
        } else {
            variable.to_string()
        }
    }

    fn render_variable_statement(self, meta: &mut TranslateMetadata) -> String {
        let var_name = self.render_variable_name(meta);
        let is_running_command = self.value.is_running_command();
        let mut assignment_parts = vec![];
        let is_eval = meta.eval_ctx;
        let is_array = self.kind.is_array();
        let mut value = String::new();
        if matches!(meta.target.shell, ShellType::Ash) {
            let var_name = self.render_variable_name(meta);
            let index = self.index.unwrap_or_default().to_string(meta);
            let quotes = meta.gen_quote();
            let dollar = meta.gen_dollar();
            let indent = meta.gen_indent();
            if self.operator == "+=" {
                // when appending to array, we have to manually get the last index, increment it and then write the value to that index
                if is_array {
                    meta.eval_ctx = true;
                    value = self.value.with_quotes(false).to_string(meta);
                    meta.eval_ctx = is_eval;
                    // we have to generate index statement separately,
                    // because otherwise we will either have outdated value when expanding directly
                    // (because everything is in one command),
                    // or shell error when trying to expand the append index inside eval as part of variable name
                    meta.stmt_queue.push_back(
                        raw_fragment!("eval \"__append_idx=\\\"\\$(({dollar}{{{var_name}##* }}+1))\\\"\"")
                    );
                    assignment_parts.extend(
                        [
                            // avoid nested eval statements
                            if meta.eval_ctx {
                                format!("{var_name}_${{__append_idx}}={value}\n")
                            } else {
                                format!("eval \"{var_name}_${{__append_idx}}={value}\"\n") 
                            },
                            format!("{indent}{var_name}={quotes}{dollar}{{{var_name}}} ${{__append_idx}}{quotes}")
                        ]
                    );
                } else {
                    meta.eval_ctx = meta.eval_ctx && !matches!(self.kind, Type::Num);
                    value = self.value.with_quotes(false).to_string(meta);
                    meta.eval_ctx = is_eval;
                    
                    assignment_parts.push(
                        format!("{var_name}{index}={quotes}{dollar}{{{var_name}}}{value}{quotes}")
                    )
                }
            } else {
                // we have to manually construct array and declare each of its array keys
                let value = if let FragmentKind::List(array_keys) = *self.value {
                    let mut curr_index = -1;
                    let mut array_string: Vec<String> = vec![];
                    if meta.eval_ctx {
                        assignment_parts.push(String::from("\n"));
                    }

                    // render statement for each element
                    array_keys.values.iter().for_each(|element| {
                        let element = element.clone().with_quotes(false).to_string(meta);
                        curr_index += 1;
                        assignment_parts.push(
                            format!("{indent}{var_name}_{curr_index}={quotes}{element}{quotes}\n")
                        );
                        array_string.push(element);
                    });
                    
                    // generate a string containing space-separated indexes
                    let result = (0..=curr_index).map(|i| i.to_string()).collect::<Vec<_>>().join(" ");

                    // we pregenerate the length and array string in case it's an anonymous array,
                    // because then we can't use `__array_to_string`
                    assignment_parts.extend(
                        [
                            format!("{indent}{var_name}_deref={quotes}{}{quotes}\n", array_string.join(" ")),
                            format!("{indent}__array_length={}\n{indent}", curr_index + 1),
                        ]
                    );

                    format!("{quotes}{result}{quotes}")
                } else {
                    meta.eval_ctx = meta.eval_ctx && !matches!(self.kind, Type::Num);
                    
                    // to copy an array, we first generate a simple statement to save the source array name,
                    // and then generate an expression invoking '__array_to_string'
                    if is_array && !self.is_ref {
                        if let FragmentKind::VarExpr(var) = *self.value {
                            value = var
                            .with_array_reconstruct(false)
                            .with_ref(false)
                            .to_string(meta);
                        }
                        meta.stmt_queue.push_back(
                            raw_fragment!("{var_name}={value}\n")
                        );
                        VarExprFragment::new(&var_name, self.kind)
                            .with_array_reconstruct(true)
                            .with_array_ref(true)
                            .to_string(meta)
                    } else {
                        self.value.to_string(meta)
                    }
                };
                meta.eval_ctx = is_eval;
                if !index.is_empty() {
                    // since Amber can't track array indexes at runtime,
                    // we cannot be sure whether the index already exists in the array,
                    // so we append it to array regardless,
                    // '__build_array_to_string' will remove the duplicate
                    assignment_parts.extend(
                        [
                            format!("{var_name}={quotes}{dollar}{{{var_name}}} {index}{quotes}\n"),
                            indent,
                            format!("{var_name}_{index}")
                        ]
                    );
                } else { 
                    assignment_parts.push(var_name);
                }
                
                assignment_parts.push(self.operator);
                assignment_parts.push(value)
                
            }
        } else {
            meta.eval_ctx = meta.eval_ctx && !matches!(self.kind, Type::Num);
            value = self.value.to_string(meta);
            meta.eval_ctx = is_eval;

            assignment_parts.push(var_name.clone());
            assignment_parts.extend(
            self.index
                .map(|index| format!("[{}]", index.to_string(meta))),
            );
            assignment_parts.push(self.operator);
            // it only adds () to the value IF the variable has already been declared, because otherwise namerefs fail with () syntax
            if self.kind.is_array() && !self.is_array_ref {
                assignment_parts.push(format!("({})", value.clone()));
            } else {
                assignment_parts.push(value.clone());
            }
        }
        let assignment = assignment_parts.join("");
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
        let suffix = if self.kind.is_array() && !self.is_array_ref {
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
            ShellType::Ash => assignment,
            ShellType::Ksh => {
                if self.is_local && is_running_command {
                    format!("typeset {var_name}\n{}{assignment}", meta.gen_indent())
                } else if is_array && value.is_empty() {                 
                    // In ksh93, `arr=()` becomes a literal `()` value, and `typeset -a arr`
                    // does not clear an existing value. `typeset -a arr=()` is required to
                    // create a real empty array while preserving overwrite semantics.
                    format!("typeset -a {assignment}")
                } else if self.is_local {
                    if self.is_ref {
                        format!("typeset -n {assignment}")
                    } else {
                        format!("typeset {assignment}")
                    }
                } else if self.kind.is_array() && value.is_empty() {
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
    fn to_string(self, meta: &mut TranslateMetadata) -> String {
        match meta.target.shell {
            // if array is a direct reference and is already declared, use eval to modify directly
            ShellType::BashLegacy | ShellType::Zsh | ShellType::Ash => {
                if self.is_ref && self.is_declared {
                    let stmt =
                        eval_context!(meta, self.is_ref, { self.render_variable_statement(meta) });
                    format!("eval \"{stmt}\"")
                } else {
                    self.render_variable_statement(meta)
                }
            }
            ShellType::Ksh => {
                if self.kind.is_array() && !self.is_declared {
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

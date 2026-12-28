use super::FunctionDeclaration;
use crate::modules::function::call::check::{resolve_function, resolve_variant};
use crate::modules::prelude::*;
use crate::modules::types::Type;
use crate::translate::fragments::{get_function_name, return_variable_name};
use crate::utils::ShellType;
use crate::{fragments, raw_fragment};
use heraclitus_compiler::prelude::*;

/// Names that the compiled script or its caller would lose: reserved words and builtins of the
/// supported shells, and the commands that the compiler generates
const SHELL_NAMES: &[&str] = &[
    // Reserved words
    "case", "coproc", "do", "done", "elif", "else", "end", "esac", "fi", "for", "foreach",
    "function", "if", "in", "namespace", "nocorrect", "repeat", "select", "then", "time", "until", "while",
    // Builtins
    "alias", "bg", "break", "builtin", "cd", "command", "continue", "declare", "disown", "echo",
    "enable", "eval", "exec", "exit", "export", "false", "fg", "float", "getopts", "hash", "integer",
    "jobs", "kill", "let", "local", "mapfile", "nameref", "print", "printf", "pwd", "read",
    "readarray", "readonly", "return", "set", "setopt", "shift", "shopt", "source", "test", "trap",
    "true", "type", "typeset", "ulimit", "umask", "unalias", "unset", "unsetopt", "wait", "whence",
    // Commands of the compiler and the standard library
    "aria2c", "awk", "basename", "bc", "bunzip2", "bzip2", "cat", "chmod", "chown", "clear", "cp", "cpio", "curl", "cut", "date",
    "dirname", "doas", "dpkg", "env", "file", "find", "grep", "gunzip", "gzip", "head", "id", "jq", "ln", "ls", "mkdir",
    "mkfifo", "mktemp", "mount", "mv", "paste", "perl", "pgrep", "pkill", "ps", "rar", "readlink", "realpath",
    "rev", "rm", "rmdir", "rpm2cpio", "rpmbuild", "sed", "seq", "sleep", "sort", "stat", "stty", "sudo", "tail", "tar", "tee",
    "touch", "tr", "umount", "uname", "uniq", "unrar", "unxz", "unzip", "wc", "wget", "xargs",
    "xz", "zip",
];

/// Checks if the name looks like `name__0_v0`, which is how the compiled functions are called
fn is_generated_name(name: &str) -> bool {
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    name.rsplit_once("__")
        .and_then(|(_, ids)| ids.split_once("_v"))
        .is_some_and(|(id, variant)| is_number(id) && is_number(variant))
}

/// The pattern of a `case` that matches the texts which are not a value of the given type.
/// The minus of a number is removed before. An integer cannot start with a zero, because the
/// shell would read it as an octal number.
fn invalid_argument_pattern(kind: &Type) -> Option<&'static str> {
    match kind {
        Type::Int => Some("\"\" | *[!0-9]* | 0?*"),
        Type::Num => Some(
            // `awk` calculates numbers such as `1e-07`
            "\"\" | . | .e* | *e | *[!0-9.e+-]* | [!0-9.]* | *.*.* | *e*e* | *e*.* | *[!e][+-]* | *[+-]",
        ),
        Type::Bool => Some("[!01] | \"\" | ??*"),
        _ => None,
    }
}

impl FunctionDeclaration {
    /// Compiles the variant with the declared types for an exported function.
    /// Runs after all functions of the file are declared, so that the body can call each of them.
    pub fn typecheck_export(&mut self, meta: &mut ParserMetadata) -> SyntaxResult {
        // Only the script itself exports functions, not the files that it imports
        if !self.is_exported || !meta.context.trace.is_empty() {
            return Ok(());
        }
        if SHELL_NAMES.contains(&self.name.as_str()) || is_generated_name(&self.name) {
            return error!(meta, self.name_token.clone() => {
                message: format!("Function '{}' cannot be exported, because the shell script already uses this name", self.name),
                comment: "Use another name for the exported function"
            });
        }
        for param in &self.params {
            let is_supported = matches!(param.kind, Type::Text | Type::Int | Type::Num | Type::Bool);
            if param.is_ref || !is_supported {
                return error!(meta, param.token.clone() => {
                    message: format!("Argument '{}' of an exported function cannot be passed from the shell", param.name),
                    comment: "Use an argument of type 'Text', 'Int', 'Num' or 'Bool' that is not a reference"
                });
            }
        }
        let signature = resolve_function(meta, self.name_token.clone(), &self.name)?;
        let args = signature.declared_args();
        self.export = Some(resolve_variant(meta, &signature, &args, self.name_token.clone())?);
        Ok(())
    }

    /// Generates a function with the name from the source code. It prints the returned value.
    pub fn translate_export(&self, meta: &mut TranslateMetadata) -> Option<FragmentKind> {
        let export = self.export.as_ref()?;
        let name = &self.name;
        let mut body = vec![];

        let required = self.params.iter().filter(|param| !param.is_optional()).count();
        if required > 0 {
            body.push(raw_fragment!("if [ \"$#\" -lt {required} ]; then"));
            let message = format!("{name}: missing arguments, expected {required} but got $#");
            body.push(BlockFragment::new(vec![
                raw_fragment!("printf '%s\\n' \"{message}\" >&2"),
                raw_fragment!("return 2"),
            ], true).to_frag());
            body.push(raw_fragment!("fi"));
        }
        for (index, param) in self.params.iter().enumerate() {
            let Some(default) = &param.default else { continue };
            let (mut statements, value) =
                meta.capture_stmt_queue(|meta| default.translate(meta).with_quotes(true));
            statements.push(fragments!("set -- \"$@\" ", value));
            body.push(raw_fragment!("if [ \"$#\" -eq {index} ]; then"));
            body.push(BlockFragment::new(statements, true).to_frag());
            body.push(raw_fragment!("fi"));
        }

        // The shell would run the text of a wrong argument as a part of the calculations
        for (index, param) in self.params.iter().enumerate() {
            let Some(pattern) = invalid_argument_pattern(&param.kind) else { continue };
            let sign = if param.kind == Type::Bool { "" } else { "#-" };
            let message = format!("{name}: argument '{}' must be of type '{}'", param.name, param.kind);
            body.push(raw_fragment!("case \"${{{}{sign}}}\" in", index + 1));
            body.push(BlockFragment::new(vec![
                raw_fragment!("({pattern})"),
                BlockFragment::new(vec![
                    raw_fragment!("printf '%s\\n' \"{message}\" >&2"),
                    raw_fragment!("return 2"),
                    raw_fragment!(";;"),
                ], true).to_frag(),
            ], true).to_frag());
            body.push(raw_fragment!("esac"));
        }

        let function = get_function_name(name, self.id, export.variant_id);
        if export.return_type == Type::Null {
            body.push(raw_fragment!("{function} \"$@\""));
        } else {
            let variable = return_variable_name(name, self.id, export.variant_id);
            if matches!(export.return_type, Type::Union(_)) {
                // Bash keeps the other elements when a text replaces the array of an earlier call
                body.push(raw_fragment!("unset {variable}"));
            }
            body.push(raw_fragment!("{function} \"$@\" || return \"$?\""));
            // A union can hold an array, and reading any other value as an array works too
            let kind = match &export.return_type {
                Type::Union(types) => types.iter().find(|kind| kind.is_array()).unwrap_or(&export.return_type),
                kind => kind,
            };
            let value = VarExprFragment::new(&variable, kind.clone());
            let print = fragments!("printf '%s\\n' ", value.clone().to_frag());
            if kind.is_array() {
                // One element per line, and nothing at all for an empty array
                let length = value.with_length_getter(true).with_quotes(false).to_frag();
                body.push(fragments!("[ \"", length, "\" -eq 0 ] || ", print));
            } else {
                body.push(print);
            }
        }

        // ksh needs the `function` keyword to give the body a local scope
        let header = match meta.target.shell {
            ShellType::Ksh => format!("function {name} {{"),
            _ => format!("{name}() {{"),
        };
        Some(BlockFragment::new(vec![
            raw_fragment!("{header}"),
            BlockFragment::new(body, true).to_frag(),
            raw_fragment!("}}\n"),
        ], false).to_frag())
    }
}

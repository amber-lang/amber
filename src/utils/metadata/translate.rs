use std::cmp;
use std::collections::VecDeque;
use std::fmt;
use std::str::FromStr;

use super::ParserMetadata;
use crate::compiler::{AmberCompiler, CompilerOptions};
use crate::modules::function::core::signature::{
    FunctionDeclId, FunctionFragmentSignature, FunctionVariant,
};
use crate::modules::prelude::*;
use crate::modules::types::Type;
use crate::raw_fragment;
use crate::translate::compute::ArithType;
use crate::utils::function_cache::FunctionCache;
use crate::utils::TargetShell;
use amber_meta::ContextManager;
use clap::ValueEnum;

const INDENT_SPACES: &str = "    ";

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ShellType {
    /// Supports Bash 4.3+. (alias: `bash`)
    #[value(name = "bash-4.3", alias = "bash", help = "bash-4.3 (alias: bash)")]
    BashModern,
    /// Supports Bash 3.2+.
    #[value(name = "bash-3.2")]
    BashLegacy,
    Zsh,
    Ksh,
}

impl fmt::Display for ShellType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.canonical_name())
    }
}

impl FromStr for ShellType {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "bash" | "bash-4.3" => Ok(ShellType::BashModern),
            "bash-3.2" => Ok(ShellType::BashLegacy),
            "zsh" => Ok(ShellType::Zsh),
            "ksh" => Ok(ShellType::Ksh),
            _ => Err(format!(
                "invalid shell target '{value}', expected one of: bash, bash-4.3, bash-3.2, zsh, ksh"
            )),
        }
    }
}

impl ShellType {
    pub fn canonical_name(self) -> &'static str {
        match self {
            ShellType::BashModern => "bash-4.3",
            ShellType::BashLegacy => "bash-3.2",
            ShellType::Zsh => "zsh",
            ShellType::Ksh => "ksh",
        }
    }

    pub fn family_name(self) -> &'static str {
        match self {
            ShellType::BashModern | ShellType::BashLegacy => "bash",
            ShellType::Zsh => "zsh",
            ShellType::Ksh => "ksh",
        }
    }

    pub fn is_bash_legacy(self) -> bool {
        matches!(self, ShellType::BashLegacy)
    }
}

#[derive(ContextManager)]
pub struct TranslateMetadata {
    /// Contains information about specified target output.
    pub target: TargetShell,
    /// The arithmetic module that is used to evaluate math.
    pub arith_module: ArithType,
    /// A cache of defined functions - their body and metadata.
    pub fun_cache: FunctionCache,
    /// A queue of statements that are needed to be evaluated
    /// before current statement in order to be correct.
    pub stmt_queue: VecDeque<FragmentKind>,
    /// The metadata of the function signature that is currently being translated.
    pub fun_frag_sig: Option<FunctionFragmentSignature>,
    /// Used to determine the value or array being evaluated.
    pub value_id: usize,
    /// Determines whether the current context is a context in bash's `eval`.
    pub eval_ctx: bool,
    /// Determines whether the current context should be silenced.
    #[context]
    pub silenced: bool,
    /// Determines whether the current context stderr should be silenced.
    #[context]
    pub suppress: bool,
    /// Determines whether the current context should use sudo.
    #[context]
    pub sudoed: bool,
    /// The current indentation level.
    pub indent: i64,
    /// Determines if minify flag was set.
    pub minify: bool,
    /// Determines whether the current context is an expression context.
    #[context]
    pub expr_ctx: bool,
    /// Determines whether the compiler is in test mode.
    pub test_mode: bool,
    /// The name of the test to run.
    pub test_name: Option<String>,
    /// Whether the sudo preamble is required. Set during translation so
    /// only builtins that actually reach the output pull in their preamble.
    pub sudo_used: bool,
    /// Whether the shellname preamble is required (see `sudo_used`).
    pub shellname_used: bool,
    /// Whether the shellversion preamble is required (see `sudo_used`).
    pub shellversion_used: bool,
}

impl TranslateMetadata {
    pub fn new(meta: ParserMetadata, options: &CompilerOptions) -> Self {
        let target_shell = AmberCompiler::resolve_target_shell(options.target);
        TranslateMetadata {
            target: TargetShell {
                shell: target_shell,
            },
            arith_module: ArithType::Awk,
            fun_cache: meta.fun_cache,
            fun_frag_sig: None,
            stmt_queue: VecDeque::new(),
            value_id: 0,
            eval_ctx: false,
            silenced: false,
            suppress: false,
            sudoed: false,
            indent: -1,
            minify: options.minify,
            expr_ctx: false,
            test_mode: options.test_mode,
            test_name: options.test_name.clone(),
            sudo_used: false,
            shellname_used: false,
            shellversion_used: false,
        }
    }

    pub fn single_indent() -> String {
        INDENT_SPACES.to_string()
    }

    pub fn gen_indent(&self) -> String {
        INDENT_SPACES.repeat(cmp::max(self.indent, 0) as usize)
    }

    pub fn is_fun_ctx(&self) -> bool {
        self.fun_frag_sig.is_some()
    }

    /// Runs callback with the typechecked variants of a function declaration
    /// temporarily moved out of the function cache
    pub fn with_fun_variants<T>(
        &mut self,
        id: FunctionDeclId,
        f: impl FnOnce(&mut Self, &[Option<FunctionVariant>]) -> T,
    ) -> T {
        let variants = self.fun_cache.take_variants(id);
        let result = f(self, &variants);
        self.fun_cache.restore_variants(id, variants);
        result
    }

    /// Returns a variable with the value. A value that is not a variable of this kind yet, such as
    /// a text that was cast to an array, is stored in a new one
    pub fn store_in_variable(&mut self, name: &str, kind: Type, value: FragmentKind) -> VarExprFragment {
        match value {
            FragmentKind::VarExpr(var) if var.kind.is_array() == kind.is_array() => var,
            value => {
                let stmt = VarStmtFragment::new(name, kind, value).with_global_id(self.gen_value_id());
                self.push_ephemeral_variable(stmt)
            }
        }
    }

    #[inline]
    /// Push an intermediate variable to the render stack and return it's variable expression
    pub fn push_ephemeral_variable(&mut self, statement: VarStmtFragment) -> VarExprFragment {
        let stmt = statement.with_ephemeral(true).with_local(self.is_fun_ctx());
        let expr = VarExprFragment::from_stmt(&stmt);
        self.stmt_queue.push_back(stmt.to_frag());
        expr
    }

    #[inline]
    /// Run callback and capture the statements that were queued during its run
    pub fn capture_stmt_queue<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> (Vec<FragmentKind>, T) {
        let saved = std::mem::take(&mut self.stmt_queue);
        let out = f(self);
        let stmts = std::mem::replace(&mut self.stmt_queue, saved).into();
        (stmts, out)
    }

    pub fn increase_indent(&mut self) {
        self.indent += 1;
    }

    pub fn decrease_indent(&mut self) {
        self.indent -= 1;
    }

    pub fn gen_value_id(&mut self) -> usize {
        let id = self.value_id;
        self.value_id += 1;
        id
    }

    pub fn gen_silent(&self) -> FragmentKind {
        if self.silenced {
            raw_fragment!(">/dev/null 2>&1")
        } else {
            FragmentKind::Empty
        }
    }

    pub fn gen_suppress(&self) -> FragmentKind {
        if self.suppress {
            raw_fragment!("2>/dev/null")
        } else {
            FragmentKind::Empty
        }
    }

    pub fn gen_sudo_prefix(&mut self) -> FragmentKind {
        if self.sudoed {
            self.sudo_used = true;
            let var_name = "__sudo";
            let var_expr = VarExprFragment::new(var_name, Type::Text).with_quotes(false);
            var_expr.to_frag()
        } else {
            FragmentKind::Empty
        }
    }

    // Returns the appropriate amount of quotes with escape symbols.
    // This helps to avoid problems with `eval` expressions.
    pub fn gen_quote(&self) -> &'static str {
        if self.eval_ctx {
            "\\\""
        } else {
            "\""
        }
    }

    pub fn gen_dollar(&self) -> &'static str {
        if self.eval_ctx {
            "\\$"
        } else {
            "$"
        }
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::ShellType;

    #[test]
    fn shell_type_from_str_accepts_all_supported_targets() {
        assert_eq!(ShellType::from_str("bash"), Ok(ShellType::BashModern));
        assert_eq!(ShellType::from_str("bash-4.3"), Ok(ShellType::BashModern));
        assert_eq!(ShellType::from_str("bash-3.2"), Ok(ShellType::BashLegacy));
        assert_eq!(ShellType::from_str("zsh"), Ok(ShellType::Zsh));
        assert_eq!(ShellType::from_str("ksh"), Ok(ShellType::Ksh));
    }

    #[test]
    fn shell_type_canonical_name_can_be_parsed_back() {
        for shell in [ShellType::BashModern, ShellType::BashLegacy, ShellType::Zsh, ShellType::Ksh] {
            assert_eq!(ShellType::from_str(shell.canonical_name()), Ok(shell));
            assert_eq!(shell.to_string(), shell.canonical_name());
        }
    }

    #[test]
    fn shell_type_from_str_rejects_invalid_target() {
        assert_eq!(
            ShellType::from_str("fish"),
            Err(
                "invalid shell target 'fish', expected one of: bash, bash-4.3, bash-3.2, zsh, ksh"
                    .to_string()
            )
        );
    }
}

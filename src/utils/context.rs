use super::cc_flags::CCFlags;
use crate::compiler::SourcePath;
use crate::modules::function::core::signature::FunctionSignature;
use crate::modules::types::Type;
use crate::modules::SymbolName;
use crate::utils::ParserMetadata;
use amber_meta::ContextHelper;
use heraclitus_compiler::prelude::*;
use std::collections::{BTreeMap, HashMap};

// Rule set for variable warnings
// Unused variable warning is enabled by default
#[derive(Clone, Debug)]
pub struct VariableDeclWarn {
    pub pos: Option<PositionInfo>,
    pub on_unused: bool,
    pub on_unmodified: bool,
}

impl VariableDeclWarn {
    pub fn new(pos: PositionInfo) -> Self {
        Self {
            pos: Some(pos),
            on_unused: true,
            on_unmodified: false,
        }
    }

    pub fn from_token(meta: &mut ParserMetadata, token: impl Into<Option<Token>>) -> Self {
        Self::new(PositionInfo::from_token(meta, token.into()))
    }

    pub fn warn_when_unmodified(mut self, warn: bool) -> Self {
        self.on_unmodified = warn;
        self
    }

    pub fn warn_when_unused(mut self, warn: bool) -> Self {
        self.on_unused = warn;
        self
    }
}

#[derive(Clone, Debug)]
pub struct VariableDecl {
    pub name: SymbolName,
    pub kind: Type,
    pub global_id: Option<usize>,
    pub is_ref: bool,
    pub is_const: bool,
    pub is_used: bool,
    pub is_modified: bool,
    pub is_public: bool,
    pub warn: Option<VariableDeclWarn>,
}

impl VariableDecl {
    pub fn new(name: String, kind: Type) -> Self {
        Self {
            name: SymbolName::from_declaration(name),
            kind,
            global_id: None,
            is_ref: false,
            is_const: false,
            is_used: false,
            is_modified: false,
            is_public: false,
            warn: None,
        }
    }

    pub fn with_const(mut self, is_const: bool) -> Self {
        self.is_const = is_const;
        self
    }

    pub fn with_ref(mut self, is_ref: bool) -> Self {
        self.is_ref = is_ref;
        self
    }

    pub fn with_warn(mut self, warn: VariableDeclWarn) -> Self {
        self.warn = Some(warn);
        self
    }

    pub fn with_public(mut self, is_public: bool) -> Self {
        self.is_public = is_public;
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScopeUnit {
    pub vars: HashMap<String, VariableDecl>,
    pub funs: HashMap<String, FunctionSignature>,
}

/// Perform methods just on the scope
impl ScopeUnit {
    pub fn new() -> ScopeUnit {
        ScopeUnit::default()
    }

    /* Variables */

    /// Persists a variable declaration in the scope under its reachable name (`name.used`)
    pub fn add_var(&mut self, var: VariableDecl) -> bool {
        self.vars.insert(var.name.used.clone(), var).is_none()
    }

    /// Fetches a variable declaration from the scope
    pub fn get_var(&self, name: &str) -> Option<&VariableDecl> {
        self.vars.get(name)
    }

    /// Gets all the variable names in the scope
    pub fn get_var_names(&self) -> Vec<&String> {
        self.vars.keys().collect()
    }

    /* Functions */

    /// Persists a function declaration in the scope under its reachable name (`name.used`)
    pub fn add_fun(&mut self, fun: FunctionSignature) -> bool {
        self.funs.insert(fun.name.used.clone(), fun).is_none()
    }

    /// Fetches a function declaration from the scope
    pub fn get_fun(&self, name: &str) -> Option<&FunctionSignature> {
        self.funs.get(name)
    }

    /// Gets all the function names in the scope
    pub fn get_fun_names(&self) -> Vec<&String> {
        self.funs.keys().collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct GlobalScope {
    pub vars: HashMap<String, (usize, VariableDecl)>,
    pub funs: HashMap<String, FunctionSignature>,
    pub next_var_order: usize,
    /// Only globals whose types changed need historical declarations.
    previous_types: HashMap<String, Vec<(usize, VariableDecl)>>,
}

/// Module-level scope shared by all declarations and functions in one file.
/// Global variables carry a monotonic declaration order so functions only see
/// variables declared before them without cloning the entire scope per function.
impl GlobalScope {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn var_watermark(&self) -> usize {
        self.next_var_order
    }

    /// Persists a global variable declaration under its reachable name (`name.used`)
    pub fn add_var(&mut self, var: VariableDecl) -> bool {
        if self.vars.contains_key(&var.name.used) {
            return false;
        }
        let order = self.next_var_order;
        self.next_var_order += 1;
        self.vars.insert(var.name.used.clone(), (order, var));
        true
    }

    /// Fetches a global variable visible before `watermark` (or any global when `None`)
    pub fn get_var(&self, name: &str, watermark: Option<usize>) -> Option<&VariableDecl> {
        let (order, current) = self.vars.get(name)?;
        if let Some(limit) = watermark {
            if *order >= limit {
                return None;
            }
            // The first change after the function declaration saved its visible type.
            if let Some((_, previous)) = self
                .previous_types
                .get(name)
                .and_then(|history| history.iter().find(|(at, _)| *at >= limit))
            {
                return Some(previous);
            }
        }
        Some(current)
    }

    /// Records a module-level inference event for the variable and all its aliases.
    pub fn update_var_type(&mut self, id: usize, kind: &Type) {
        let at = self.next_var_order;
        for (name, (_, var)) in &mut self.vars {
            if var.global_id == Some(id) && var.kind != *kind {
                self.previous_types
                    .entry(name.clone())
                    .or_default()
                    .push((at, var.clone()));
                var.kind = kind.clone();
                self.next_var_order = at + 1;
            }
        }
    }

    /// Mutably fetches a global variable visible before `watermark` (or any global when `None`)
    pub fn get_var_mut(&mut self, name: &str, watermark: Option<usize>) -> Option<&mut VariableDecl> {
        self.vars
            .get_mut(name)
            .and_then(|(order, var)| watermark.map_or(true, |limit| *order < limit).then_some(var))
    }

    /// Gets all global variable names visible before `watermark`
    pub fn get_var_names(&self, watermark: Option<usize>) -> impl Iterator<Item = &String> {
        self.vars
            .iter()
            .filter(move |(_, (order, _))| watermark.map_or(true, |limit| *order < limit))
            .map(|(name, _)| name)
    }

    /// Persists a global function declaration under its reachable name (`name.used`)
    pub fn add_fun(&mut self, fun: FunctionSignature) -> bool {
        if self.funs.contains_key(&fun.name.used) {
            return false;
        }
        self.funs.insert(fun.name.used.clone(), fun);
        true
    }

    /// Fetches a global function declaration
    pub fn get_fun(&self, name: &str) -> Option<&FunctionSignature> {
        self.funs.get(name)
    }

    /// Gets all global function names
    pub fn get_fun_names(&self) -> impl Iterator<Item = &String> {
        self.funs.keys()
    }
}

/// Lightweight declaration-site environment stored per function in `FunctionCache`.
/// Functions reference their declaring file's shared `GlobalScope` instead of
/// snapshotting the full `Context` (`O(1)` memory per declaration instead of `O(N)`).
#[derive(Clone, Debug, Default)]
pub struct FunctionEnv {
    /// Index of the declaring file in `ImportCache::files`
    pub file_id: usize,
    /// Only global variables with `decl_order < var_watermark` are visible inside the body
    pub var_watermark: usize,
    /// Compiler flags attached to the function declaration (`#[...]`)
    pub cc_flags: CCFlags,
}

#[derive(Clone, Debug, ContextHelper)]
pub struct Context {
    /// The current index in the expression
    pub index: usize,
    /// The expression to be parsed
    pub expr: Vec<Token>,
    /// Index of the active file in `ImportCache::files`
    pub file_id: usize,
    /// The path of the file
    pub path: SourcePath,
    /// Local scopes saved in the context (empty at module/global scope)
    pub scopes: Vec<ScopeUnit>,
    /// Optional visibility watermark for global variables when inside a function body
    pub var_watermark: Option<usize>,
    /// Global declarations refined while checking this specialization only.
    pub inferred_globals: HashMap<String, VariableDecl>,
    /// A trace of the current position in the file
    pub trace: Vec<PositionInfo>,
    /// Determines if the context is in a function
    pub is_fun_ctx: bool,
    /// Determines if the context is in a loop
    #[context]
    pub is_loop_ctx: bool,
    /// Determines if the context is in the main block
    pub is_main_ctx: bool,
    /// Determines if the context is in a trust block
    #[context]
    pub is_trust_ctx: bool,
    /// Determines if the context is in a sudo block
    #[context]
    pub is_sudo_ctx: bool,
    /// Determines if the context is in a test block
    pub is_test_ctx: bool,
    /// This is an ordered map of all the public variables in the file
    pub pub_vars: BTreeMap<String, VariableDecl>,
    /// This is an ordered map of all the public functions in the file
    pub pub_funs: BTreeMap<String, FunctionSignature>,
    /// The return type of the currently parsed function
    pub fun_ret_type: Option<Type>,
    /// List of compiler flags
    #[context]
    pub cc_flags: CCFlags,
}

// FIXME: Move the scope related structures to the separate file
impl Context {
    pub fn new(path: SourcePath, expr: Vec<Token>) -> Self {
        Self {
            index: 0,
            expr,
            file_id: 0,
            path,
            scopes: vec![],
            inferred_globals: HashMap::new(),
            var_watermark: None,
            trace: vec![],
            is_fun_ctx: false,
            is_loop_ctx: false,
            is_main_ctx: false,
            is_trust_ctx: false,
            is_sudo_ctx: false,
            is_test_ctx: false,
            pub_funs: BTreeMap::new(),
            pub_vars: BTreeMap::new(),
            fun_ret_type: None,
            cc_flags: CCFlags::empty(),
        }
    }

    pub fn with_file_id(mut self, file_id: usize) -> Self {
        self.file_id = file_id;
        self
    }

    pub fn for_function(
        file_id: usize,
        path: SourcePath,
        trace: Vec<PositionInfo>,
        var_watermark: usize,
        cc_flags: CCFlags,
    ) -> Self {
        Self {
            index: 0,
            expr: Vec::new(),
            file_id,
            path,
            scopes: vec![],
            inferred_globals: HashMap::new(),
            var_watermark: Some(var_watermark),
            trace,
            is_fun_ctx: true,
            is_loop_ctx: false,
            is_main_ctx: false,
            is_trust_ctx: false,
            is_sudo_ctx: false,
            is_test_ctx: false,
            pub_funs: BTreeMap::new(),
            pub_vars: BTreeMap::new(),
            fun_ret_type: None,
            cc_flags,
        }
    }

    pub fn file_import(mut self, trace: &[PositionInfo], position: PositionInfo) -> Self {
        // Initialize the trace
        self.trace = trace.to_vec();
        // Push the position to the trace
        self.trace.push(position);
        self
    }
}

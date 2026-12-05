use super::cc_flags::CCFlags;
use crate::compiler::SourcePath;
use crate::modules::function::core::signature::FunctionSignature;
use crate::modules::types::Type;
use crate::modules::SymbolName;
use crate::utils::ParserMetadata;
use amber_meta::ContextHelper;
use heraclitus_compiler::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};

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
    pub needs_array_reconstruct: bool,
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
            needs_array_reconstruct: true,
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

#[derive(Clone, Debug, ContextHelper)]
pub struct Context {
    /// The current index in the expression
    pub index: usize,
    /// The expression to be parsed
    pub expr: Vec<Token>,
    /// The path of the file
    pub path: SourcePath,
    /// Scopes saved in the context
    pub scopes: Vec<ScopeUnit>,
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
    pub cc_flags: HashSet<CCFlags>,
}

// FIXME: Move the scope related structures to the separate file
impl Context {
    pub fn new(path: SourcePath, expr: Vec<Token>) -> Self {
        Self {
            index: 0,
            expr,
            path,
            scopes: vec![],
            trace: vec![],
            is_fun_ctx: false,
            is_loop_ctx: false,
            is_main_ctx: false,
            is_trust_ctx: false,
            is_test_ctx: false,
            pub_funs: BTreeMap::new(),
            pub_vars: BTreeMap::new(),
            fun_ret_type: None,
            cc_flags: HashSet::new(),
        }
    }

    pub fn file_import(mut self, trace: &[PositionInfo], position: PositionInfo) -> Self {
        // Initialize the trace
        self.trace = trace.to_vec();
        // Push the position to the trace
        self.trace.push(position);
        self
    }

    /// Clones the context as a snapshot, leaving out what a snapshot doesn't need
    /// such as token stream (self.expr)
    pub fn clone_snapshot(&mut self) -> Self {
        let expr = std::mem::take(&mut self.expr);
        let context = self.clone();
        self.expr = expr;
        context
    }
}

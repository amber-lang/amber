use std::collections::{BTreeSet, HashMap};

use crate::compiler::{AmberCompiler, CompilerOptions, SourcePath};
use crate::modules::block::Block;
use crate::modules::function::core::signature::{
    FunctionDeclId, FunctionSignature, FunctionVariant, FunctionVariantId, VariantArg,
};
use crate::modules::types::Type;
use crate::utils::context::{Context, FunctionEnv, ScopeUnit, VariableDecl};
use crate::utils::function_cache::FunctionCache;
use crate::utils::import_cache::ImportCache;
use crate::utils::TargetShell;
use amber_meta::ContextManager;
use heraclitus_compiler::prelude::*;

#[derive(Debug, ContextManager)]
pub struct ParserMetadata {
    /// Used for debugging by Heraclitus
    pub debug: Option<usize>,
    /// Cache of already imported modules
    pub import_cache: ImportCache,
    /// Cache of already parsed functions
    pub fun_cache: FunctionCache,
    /// Global function id
    pub fun_id: usize,
    /// Global variable id
    pub var_id: usize,
    /// Context of the parser
    #[context]
    pub context: Context,
    /// List of all failure messages, each with the import cache id of the file that reported it
    pub messages: Vec<(usize, Message)>,
    /// Show standard library usage in documentation
    pub doc_usage: bool,
    /// List of function variants that are currently being typechecked in Monomorphiser
    pub fun_variants_in_typecheck: HashMap<(FunctionDeclId, Vec<VariantArg>), FunctionVariantId>,
    /// List of test names found in the file
    pub test_names: Vec<String>,
    /// Stack of narrowed types for control flow analysis
    #[context]
    pub narrowed_types: Vec<HashMap<String, Type>>,
    /// Suppress warnings during monomorphic function re-typechecking
    #[context]
    pub suppress_warnings: bool,
    /// Skip persisting function variants during first-pass typechecking
    /// First pass is used for typechecking a function with declared and not concrete types
    /// This is used to generally assess if a function is valid and emit errors if it is not
    #[context]
    pub first_pass_ctx: bool,
    /// Contains information about specified target output
    /// Only used at the `typecheck` layer
    pub target: Option<TargetShell>,
}

impl ParserMetadata {
    pub fn add_message(&mut self, message: Message) {
        // Skip warnings if we're in a suppressed context
        if self.suppress_warnings && matches!(message.kind, MessageType::Warning) {
            return;
        }
        let file = self.import_cache.get_path_id(&self.context.path)
            .expect("Reporting file must already be in the import cache");
        self.messages.push((file, message));
    }
}

// Implement context methods
impl ParserMetadata {
    pub fn new(tokens: Vec<Token>, path: SourcePath, code: impl Into<String>) -> Self {
        ParserMetadata {
            debug: None,
            import_cache: ImportCache::new(path.clone(), code.into()),
            fun_cache: FunctionCache::new(),
            fun_id: 0,
            var_id: 0,
            context: Context::new(path, tokens),
            messages: Vec::new(),
            doc_usage: false,
            fun_variants_in_typecheck: HashMap::new(),
            test_names: Vec::new(),
            narrowed_types: Vec::new(),
            suppress_warnings: false,
            first_pass_ctx: false,
            target: None,
        }
    }

    pub fn with_target_shell(&mut self, options: &CompilerOptions) {
        let target_shell = AmberCompiler::resolve_target_shell(options.target);
        self.target = Some(TargetShell {
            shell: target_shell,
        });
    }

    /* Scopes */

    /// Determines if the parser is in the global scope
    pub fn is_global_scope(&self) -> bool {
        self.context.scopes.is_empty()
    }

    /// Returns the global variable declaration watermark of the active file
    pub fn current_global_var_watermark(&self) -> usize {
        self.import_cache
            .get_global_scope(self.context.file_id)
            .var_watermark()
    }

    fn get_global_var(&self, name: &str) -> Option<&VariableDecl> {
        self.context.inferred_globals.get(name).or_else(|| {
            self.import_cache
                .get_global_scope(self.context.file_id)
                .get_var(name, self.context.var_watermark)
        })
    }

    fn get_global_var_mut(&mut self, name: &str) -> Option<&mut VariableDecl> {
        let file_id = self.context.file_id;
        if let Some(inferred) = self.context.inferred_globals.get_mut(name) {
            return Some(inferred);
        }
        let watermark = self.context.var_watermark;
        self.import_cache
            .get_global_scope_mut(file_id)
            .get_var_mut(name, watermark)
    }

    fn get_global_fun(&self, name: &str) -> Option<&FunctionSignature> {
        self.import_cache
            .get_global_scope(self.context.file_id)
            .get_fun(name)
    }

    /// Pushes a new scope to the stack
    pub fn with_push_scope<B>(&mut self, predicate: bool, mut body: B) -> SyntaxResult
    where
        B: FnMut(&mut Self) -> SyntaxResult,
    {
        if predicate {
            self.context.scopes.push(ScopeUnit::new());
        }
        let result = body(self);
        if predicate {
            let scope = self.context.scopes.pop().unwrap();
            // Check for unused variables and const correctness
            for (_, mut var) in scope.vars {
                if let Some(warn) = var.warn.as_mut() {
                    if warn.on_unused && !var.is_used && !var.name.used.starts_with('_') {
                        let message = Message::new_warn_at_position(self, warn.pos.take().unwrap())
                            .message(format!("Unused variable '{}'", var.name.used));
                        self.add_message(message);
                    } else if !var.is_const && !var.is_modified && warn.on_unmodified {
                        let message = Message::new_warn_at_position(self, warn.pos.take().unwrap())
                            .message(format!(
                                "Variable '{}' is never modified, consider using 'const'",
                                var.name.used
                            ));
                        self.add_message(message);
                    }
                }
            }
        }
        result
    }

    /* Variables */

    /// Generate a new global variable id
    pub fn gen_var_id(&mut self) -> usize {
        let id = self.var_id;
        self.var_id += 1;
        id
    }

    /// Adds a variable to the current scope
    pub fn add_var(&mut self, mut var: VariableDecl) -> Option<usize> {
        let global_id = self.gen_var_id();
        var.global_id = Some(global_id);
        if var.is_public {
            self.context.pub_vars.insert(var.name.used.clone(), var.clone());
        }
        if let Some(scope) = self.context.scopes.last_mut() {
            scope.add_var(var);
        } else {
            let file_id = self.context.file_id;
            self.import_cache
                .get_global_scope_mut(file_id)
                .add_var(var);
        }
        Some(global_id)
    }

    /// Gets a variable from the current scope or any parent scope
    pub fn get_var(&self, name: &str) -> Option<&VariableDecl> {
        self.context
            .scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get_var(name))
            .or_else(|| self.get_global_var(name))
    }

    /// Gets a variable from the current scope
    pub fn get_var_in_current_scope(&self, name: &str) -> Option<&VariableDecl> {
        match self.context.scopes.last() {
            Some(scope) => scope.get_var(name),
            None => self.get_global_var(name),
        }
    }

    /// Gets variable names
    pub fn get_var_names(&self) -> BTreeSet<&String> {
        let global_vars = self
            .import_cache
            .get_global_scope(self.context.file_id)
            .get_var_names(self.context.var_watermark);
        self.context
            .scopes
            .iter()
            .rev()
            .flat_map(|scope| scope.get_var_names())
            .chain(global_vars)
            .collect()
    }

    /// Returns a variable and marks it as used
    pub fn get_var_used(&mut self, name: &str) -> Option<&VariableDecl> {
        self.mark_var_used(name);
        self.get_var(name)
    }

    /// Marks a variable as used
    fn mark_var_used(&mut self, name: &str) {
        for scope in self.context.scopes.iter_mut().rev() {
            if let Some(var) = scope.vars.get_mut(name) {
                var.is_used = true;
                return;
            }
        }
        if let Some(var) = self.get_global_var_mut(name) {
            var.is_used = true;
        }
    }

    /// Marks a variable as modified
    pub fn mark_var_modified(&mut self, name: &str) {
        for scope in self.context.scopes.iter_mut().rev() {
            if let Some(var) = scope.vars.get_mut(name) {
                var.is_modified = true;
                var.needs_array_reconstruct = true;
                return;
            }
        }
    }

    /// Marks a variable (specifically array reference) as array reconstruct needed
    pub fn mark_var_reconstruct(&mut self, name: &str, needs_reconstruct: bool) {
        for scope in self.context.scopes.iter_mut().rev() {
            if let Some(var) = scope.vars.get_mut(name) {
                var.needs_array_reconstruct = needs_reconstruct;
                return;
            }
        }
        if let Some(var) = self.get_global_var_mut(name) {
            var.is_modified = true;
        }
    }

    /// Updates the type of a variable, every alias that refers to it and exported variables with `pub import`
    pub fn update_var_type(&mut self, name: &str, new_type: Type) {
        let global_id = if let Some(var) = self
            .context
            .scopes
            .iter_mut()
            .rev()
            .find_map(|scope| scope.vars.get_mut(name))
        {
            match var.global_id {
                Some(id) => id,
                None => {
                    var.kind = new_type;
                    return;
                }
            }
        } else if let Some(var) = self.get_global_var_mut(name) {
            match var.global_id {
                Some(id) => id,
                None => {
                    var.kind = new_type;
                    return;
                }
            }
        } else {
            return;
        };
        // Update original variable and all aliases already declared with the new variable type
        for scope in self.context.scopes.iter_mut() {
            for var in scope.vars.values_mut() {
                if var.global_id == Some(global_id) {
                    var.kind = new_type.clone();
                }
            }
        }
        let file_id = self.context.file_id;
        if let Some(limit) = self.context.var_watermark {
            // Keep refinements across nested blocks, but discard them with this specialization.
            let globals = self.import_cache.get_global_scope(file_id);
            for (name, (order, var)) in &globals.vars {
                if *order < limit && var.global_id == Some(global_id) {
                    let inferred = self
                        .context
                        .inferred_globals
                        .entry(name.clone())
                        .or_insert_with(|| var.clone());
                    inferred.kind = new_type.clone();
                }
            }
            return;
        }
        self.import_cache
            .get_global_scope_mut(file_id)
            .update_var_type(global_id, &new_type);
        // Exported variables must also match the type
        for var in self.context.pub_vars.values_mut() {
            if var.global_id == Some(global_id) {
                var.kind = new_type.clone();
            }
        }
    }

    /* Functions */

    /// Generate a new global function id
    pub fn gen_fun_id(&mut self) -> FunctionDeclId {
        let id = self.fun_id;
        self.fun_id += 1;
        FunctionDeclId::new(id)
    }

    /// Registers a freshly declared function in the current scope and adds
    /// a new cache entry with the declaration-time environment and body.
    /// Returns false if function under such name already exists in the scope
    pub fn declare_function(&mut self, fun: FunctionSignature, env: FunctionEnv, block: Block) -> bool {
        let id = fun.id;
        // Add the function to the public function list
        if fun.is_public {
            self.context.pub_funs.insert(fun.name.used.clone(), fun.clone());
        }
        // Add the function to the current scope
        let added = if let Some(scope) = self.context.scopes.last_mut() {
            scope.add_fun(fun)
        } else {
            let file_id = self.context.file_id;
            self.import_cache
                .get_global_scope_mut(file_id)
                .add_fun(fun)
        };
        if added {
            // Add the function to the function cache
            self.fun_cache.add_declaration(id, env, block);
        }
        added
    }

    /// Adds a function declaration that was already parsed - this function is probably imported.
    pub fn add_fun_declaration_existing(&mut self, visible_name: String, mut fun: FunctionSignature) -> bool {
        // TODO (performance): The name is copied again for each map key below and `fun` is cloned
        // for `pub_funs`. Free once names are interned (see `SymbolName`).
        fun.name.used = visible_name;
        // Add the function to the public function list
        if fun.is_public {
            self.context.pub_funs.insert(fun.name.used.clone(), fun.clone());
        }
        // Add the function to the current scope
        if let Some(scope) = self.context.scopes.last_mut() {
            scope.add_fun(fun)
        } else {
            let file_id = self.context.file_id;
            self.import_cache
                .get_global_scope_mut(file_id)
                .add_fun(fun)
        }
    }

    /// Adds a variable declaration that was already parsed (this variable is probably imported)
    pub fn add_var_declaration_existing(&mut self, visible_name: String, mut var: VariableDecl) -> Option<usize> {
        // TODO (performance): The name is copied again for each map key below and `var` is cloned
        // for `pub_vars`. Free once names are interned (see `SymbolName`).
        var.name.used = visible_name;
        let global_id = self.gen_var_id();
        if var.is_public {
            self.context.pub_vars.insert(var.name.used.clone(), var.clone());
        }
        let added = if let Some(scope) = self.context.scopes.last_mut() {
            scope.add_var(var)
        } else {
            let file_id = self.context.file_id;
            self.import_cache
                .get_global_scope_mut(file_id)
                .add_var(var)
        };
        added.then_some(global_id)
    }

    /// Persists a monomorphized variant in the cache and returns its id.
    pub fn add_fun_variant(
        &mut self,
        id: FunctionDeclId,
        variant: FunctionVariant,
    ) -> Option<FunctionVariantId> {
        self.fun_cache.insert_reserved_variant(id, variant)
    }

    /// Gets a function declaration from the current scope or any parent scope
    pub fn get_fun_declaration(&self, name: &str) -> Option<&FunctionSignature> {
        self.context
            .scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get_fun(name))
            .or_else(|| self.get_global_fun(name))
    }

    /// Gets a function from the current scope
    pub fn get_function_in_current_scope(&self, name: &str) -> Option<&FunctionSignature> {
        match self.context.scopes.last() {
            Some(scope) => scope.get_fun(name),
            None => self.get_global_fun(name),
        }
    }

    /// Gets function names
    pub fn get_fun_names(&self) -> BTreeSet<&String> {
        let global_funs = self
            .import_cache
            .get_global_scope(self.context.file_id)
            .get_fun_names();
        self.context
            .scopes
            .iter()
            .rev()
            .flat_map(|scope| scope.get_fun_names())
            .chain(global_funs)
            .collect()
    }

    pub fn get_narrowed_type(&self, name: &str) -> Option<&Type> {
        self.narrowed_types
            .iter()
            .rev()
            .find_map(|map| map.get(name))
    }

    pub fn with_narrowed_scope<B>(
        &mut self,
        facts: HashMap<String, Type>,
        mut body: B,
    ) -> SyntaxResult
    where
        B: FnMut(&mut Self) -> SyntaxResult,
    {
        self.narrowed_types.push(facts);
        let result = body(self);
        self.narrowed_types.pop();
        result
    }
}

impl Metadata for ParserMetadata {
    fn get_token_at(&self, index: usize) -> Option<Token> {
        self.context.expr.get(index).cloned()
    }

    fn get_index(&self) -> usize {
        self.context.index
    }

    fn set_index(&mut self, index: usize) {
        self.context.index = index
    }

    fn get_debug(&mut self) -> Option<usize> {
        self.debug
    }

    fn set_debug(&mut self, indent: usize) {
        self.debug = Some(indent)
    }

    fn get_path(&self) -> Option<&str> {
        match &self.context.path {
            SourcePath::Stdin => None,
            path => Some(path.to_string()),
        }
    }

    fn get_code(&self) -> &str {
        self.import_cache.get_code(&self.context.path)
            .expect("Invalid file path has been provided to parser metadata")
    }

    fn get_trace(&self) -> Vec<PositionInfo> {
        self.context.trace.clone()
    }
}

use super::context::Context;
use crate::modules::{block::Block, types::Type};
use std::collections::HashMap;

/// Only references inherit constness. By-value parameters own a mutable copy.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VariantArg {
    pub kind: Type,
    pub const_ref: bool,
}

impl VariantArg {
    pub fn by_type(kind: Type) -> Self {
        Self {
            kind,
            const_ref: false,
        }
    }
}

#[derive(Clone, Debug)]
/// This is a compiled function instance
pub struct FunctionInstance {
    pub variant_id: usize,
    pub args: Vec<VariantArg>,
    pub args_global_ids: Vec<Option<usize>>,
    pub returns: Type,
    pub block: Block,
}

#[derive(Debug)]
/// This is a cached data representing a function
pub struct FunctionCacheEntry {
    next_variant_id: usize,
    /// The monomorphic variants of the function
    pub instances: Vec<FunctionInstance>,
    /// The context that preserves the function's scope
    pub context: Context,
    /// The block of the function
    pub block: Block,
    /// Whether the first-pass typecheck with declared types has already been done
    pub first_pass_done: bool,
}

#[derive(Debug, Default)]
// This is a map of all generated functions based on their invocations
pub struct FunctionCache {
    pub funs: HashMap<usize, FunctionCacheEntry>,
}

impl FunctionCache {
    pub fn new() -> FunctionCache {
        FunctionCache::default()
    }

    /// Adds a new function declaration to the cache
    pub fn add_declaration(&mut self, id: usize, context: Context, block: Block) {
        self.funs.insert(
            id,
            FunctionCacheEntry {
                next_variant_id: 0,
                instances: Vec::new(),
                context,
                block,
                first_pass_done: false,
            },
        );
    }

    // Recursive calls can finish a different specialization before their caller.
    pub fn reserve_variant_id(&mut self, id: usize) -> usize {
        let entry = self.funs.get_mut(&id).expect("Function not found in cache");
        let variant_id = entry.next_variant_id;
        entry.next_variant_id += 1;
        variant_id
    }

    pub fn add_instance(&mut self, id: usize, fun: FunctionInstance) {
        let entry = self.funs.get_mut(&id).expect("Function not found in cache");
        entry.instances.push(fun);
    }

    /// Gets all the function instances of a function declaration
    pub fn get_instances_cloned(&self, id: usize) -> Option<Vec<FunctionInstance>> {
        self.funs.get(&id).map(|f| f.instances.clone())
    }

    /// Gets all the function instances of a function declaration as a reference
    pub fn get_instances(&self, id: usize) -> Option<&Vec<FunctionInstance>> {
        self.funs.get(&id).map(|f| &f.instances)
    }

    /// Gets the context of a function declaration
    pub fn get_context(&self, id: usize) -> Option<&Context> {
        self.funs.get(&id).map(|f| &f.context)
    }

    /// Gets the block of a function declaration
    pub fn get_block(&self, id: usize) -> Option<&Block> {
        self.funs.get(&id).map(|f| &f.block)
    }

    /// Checks if the first-pass typecheck has been done for a function
    pub fn is_first_pass_done(&self, id: usize) -> bool {
        self.funs.get(&id).is_some_and(|f| f.first_pass_done)
    }

    /// Marks the first-pass typecheck as done for a function
    pub fn set_first_pass_done(&mut self, id: usize) {
        if let Some(entry) = self.funs.get_mut(&id) {
            entry.first_pass_done = true;
        }
    }
}

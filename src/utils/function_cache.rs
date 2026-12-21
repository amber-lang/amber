use super::context::FunctionEnv;
use crate::modules::block::Block;
use crate::modules::function::core::signature::{
    FunctionDeclId, FunctionVariant, FunctionVariantId,
};
use std::collections::HashMap;

#[derive(Debug)]
/// Everything the compiler remembers about one declared function.
pub struct FunctionCacheEntry {
    /// The monomorphic variants produced by call sites so far, indexed by variant id
    /// A variant is None if it's still being typechecked
    pub variants: Vec<Option<FunctionVariant>>,
    /// Lightweight declaration-site environment referencing the declaring file's shared GlobalScope
    pub env: FunctionEnv,
    /// The pristine declaration body, used as the template for each new variant
    pub block: Block,
    /// Whether the first-pass typecheck with declared types has already been done
    pub first_pass_done: bool,
}

#[derive(Debug, Default)]
// This is a map of all generated functions based on their calls
pub struct FunctionCache {
    pub funs: HashMap<FunctionDeclId, FunctionCacheEntry>,
}

impl FunctionCache {
    pub fn new() -> FunctionCache {
        FunctionCache::default()
    }

    /// Adds a new function declaration to the cache
    pub fn add_declaration(&mut self, id: FunctionDeclId, env: FunctionEnv, block: Block) {
        self.funs.insert(
            id,
            FunctionCacheEntry {
                variants: Vec::new(),
                env,
                block,
                first_pass_done: false,
            },
        );
    }

    /// Claims the next variant id of a function declaration before its variant is typechecked.
    pub fn reserve_variant_id(&mut self, id: FunctionDeclId) -> Option<FunctionVariantId> {
        let entry = self.funs.get_mut(&id)?;
        entry.variants.push(None);
        Some(FunctionVariantId::new(entry.variants.len() - 1))
    }

    /// Stores a typechecked variant in the slot it reserved.
    pub fn insert_reserved_variant(
        &mut self,
        id: FunctionDeclId,
        fun: FunctionVariant,
    ) -> Option<FunctionVariantId> {
        let entry = self.funs.get_mut(&id)?;
        let variant_id = fun.id;
        let slot = entry
            .variants
            .get_mut(variant_id.as_usize())
            .expect("Function variant id was never reserved");
        *slot = Some(fun);
        Some(variant_id)
    }

    /// Gets the typechecked variants of a function declaration, in id order
    pub fn get_variants(
        &self,
        id: FunctionDeclId,
    ) -> Option<impl Iterator<Item = &FunctionVariant>> {
        self.funs.get(&id).map(|f| f.variants.iter().flatten())
    }

    /// Moves the variants of a function declaration out of the cache, in id order
    pub fn take_variants(&mut self, id: FunctionDeclId) -> Vec<Option<FunctionVariant>> {
        self.funs
            .get_mut(&id)
            .map(|entry| std::mem::take(&mut entry.variants))
            .unwrap_or_default()
    }

    /// Puts back the variants previously moved out
    pub fn restore_variants(&mut self, id: FunctionDeclId, variants: Vec<Option<FunctionVariant>>) {
        if let Some(entry) = self.funs.get_mut(&id) {
            entry.variants = variants;
        }
    }

    /// Gets function declaration's environment
    pub fn get_env(&self, id: FunctionDeclId) -> Option<&FunctionEnv> {
        self.funs.get(&id).map(|f| &f.env)
    }

    /// Gets the block of a function declaration
    pub fn get_block(&self, id: FunctionDeclId) -> Option<&Block> {
        self.funs.get(&id).map(|f| &f.block)
    }

    /// Checks if the first-pass typecheck has been done for a function
    pub fn is_first_pass_done(&self, id: FunctionDeclId) -> bool {
        self.funs.get(&id).is_some_and(|f| f.first_pass_done)
    }

    /// Marks the first-pass typecheck as done for a function
    pub fn set_first_pass_done(&mut self, id: FunctionDeclId) {
        if let Some(entry) = self.funs.get_mut(&id) {
            entry.first_pass_done = true;
        }
    }
}

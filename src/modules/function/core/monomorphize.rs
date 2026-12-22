//! Amber's functions are monomorphised.
//! Monomorphization is turning declared function into one concrete variant
//! based on argument types and reference constness at the call site. Because function parameters
//! can be generic (or accept a set of types), Amber generates as many function declaration
//! variants as many they were used in the code to preserve the correct type resolution in shell script.

use crate::compiler::SourcePath;
use crate::modules::block::Block;
use ordinal::ToOrdinal as _;
use crate::modules::function::core::signature::{
    FunctionParam, FunctionSignature, FunctionVariant, FunctionVariantId, VariantArg,
};
use crate::modules::typecheck::TypeCheckModule;
use crate::modules::types::Type;
use crate::utils::context::{Context, VariableDecl, VariableDeclWarn};
use crate::utils::{pluralize, ParserMetadata};
use heraclitus_compiler::prelude::*;
use itertools::izip;

/// The outcome of resolving a function call to a concrete function variant with its return type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedCall {
    pub return_type: Type,
    pub variant_id: FunctionVariantId,
}

/// Determines if a newly typechecked variant should be persisted in cache or discarded (dry run).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Persistence {
    Cache,
    Discard,
}

impl Persistence {
    pub fn from_meta(meta: &ParserMetadata) -> Self {
        if !meta.first_pass_ctx {
            Persistence::Cache
        } else {
            Persistence::Discard
        }
    }
}

pub struct Monomorphizer<'a> {
    meta: &'a mut ParserMetadata,
    signature: &'a FunctionSignature,
    args: &'a [VariantArg],
    fun_call_tok: Option<Token>,
}

impl<'a> Monomorphizer<'a> {
    pub fn new(
        meta: &'a mut ParserMetadata,
        signature: &'a FunctionSignature,
        args: &'a [VariantArg],
        fun_call_tok: Option<Token>,
    ) -> Self {
        Monomorphizer {
            meta,
            signature,
            args,
            fun_call_tok,
        }
    }

    /// Typecheck the function body against types of provided function arguments.
    /// Once done, can then persist newly typechecked function variant into cache.
    pub fn run(mut self, persistence: Persistence) -> Result<ResolvedCall, Failure> {
        self.check_arity()?;
        self.check_arg_types()?;

        // TODO (performance): Every run deep-copies the function's declaration context
        // and its whole body (AST), because typechecking mutates both. The body copy
        // grows with the function size (~55 KB for a 23-statement body) and is paid on
        // every run, including the warm-up `Persistence::Discard` runs whose result is
        // thrown away. Both copies are also made before the recursive-call check below,
        // so recursive calls clone everything just to return early.
        let mut context = self
            .meta
            .fun_cache
            .get_context(self.signature.id)
            .expect("Function was never declared")
            .clone();
        let mut block = self
            .meta
            .fun_cache
            .get_block(self.signature.id)
            .expect("Function was never declared")
            .clone()
            .with_needs_noop()
            .with_no_syntax();

        // If this funtion is recursively calling itself,
        // we don't want to typecheck it again
        if let Some(variant) = self.get_variant_reserved() {
            return Ok(ResolvedCall {
                return_type: self.signature.returns.clone(),
                variant_id: variant,
            });
        }

        // Reserve this variant so that it doesn't get typechecked again if this function is recursive
        let (variant, global_ids) = self.with_reserved_variant(persistence, |this, variant| {
            this.add_forward_function_declarations(&mut context);
            let global_ids = this.typecheck_body(&mut context, &mut block)?;
            Ok((variant, global_ids))
        })?;

        // Adopt the inferred return type when the declaration left it generic
        let returns = if let Type::Generic = self.signature.returns {
            context.fun_ret_type.clone().unwrap_or(Type::Null)
        } else {
            self.signature.returns.clone()
        };

        if returns != Type::Null && !block.terminates_control_flow() {
            return error!(
                self.meta,
                self.fun_call_tok.clone(),
                format!(
                    "Function '{}' can reach the end of its body without returning a value of type '{}'",
                    self.signature.name.used, returns
                )
            );
        }

        match persistence {
            // Used for a warm-up typecheck mainly checking for general issues such as unused variables.
            Persistence::Discard => Ok(ResolvedCall {
                return_type: returns,
                variant_id: FunctionVariantId::new(0),
            }),
            // Saves the typechecked AST with its metadata such as inferenced types etc.
            Persistence::Cache => {
                let monomorph = FunctionVariant {
                    // Recursive calls in the body already point at this reserved id
                    id: variant,
                    args: self.args.to_vec(),
                    param_global_ids: global_ids,
                    returns: returns.clone(),
                    body: block,
                };
                match self.meta.add_fun_variant(self.signature.id, monomorph) {
                    Some(variant) => Ok(ResolvedCall {
                        return_type: returns,
                        variant_id: variant,
                    }),
                    None => unreachable!("Function was never declared"),
                }
            }
        }
    }

    fn check_arity(&mut self) -> Result<(), Failure> {
        if self.signature.total_arity() == self.args.len() {
            return Ok(());
        }
        let message = arity_mismatch(self.signature, self.args.len());
        error!(self.meta, self.fun_call_tok.clone(), message)
    }

    /// Check if provided argument types match defined parameter types
    fn check_arg_types(&mut self) -> Result<(), Failure> {
        if !self.signature.is_fully_typed() {
            return Ok(());
        }
        for (index, (param, given)) in
            izip!(self.signature.params.iter(), self.args.iter()).enumerate()
        {
            if !given.kind.is_allowed_in(&param.kind) {
                let message = argument_type_mismatch(self.signature, index, param, &given.kind);
                return error!(self.meta, self.fun_call_tok.clone(), message);
            }
        }
        Ok(())
    }

    /// Returns the already reserved function variant if it's already being typechecked.
    fn get_variant_reserved(&self) -> Option<FunctionVariantId> {
        self.meta
            .fun_variants_in_typecheck
            .get(&(self.signature.id, self.args.to_vec()))
            .copied()
    }

    /// Marks this function variant as being typechecked while callback is called
    fn with_reserved_variant<T>(
        &mut self,
        persistence: Persistence,
        f: impl FnOnce(&mut Self, FunctionVariantId) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let variant = self.reserve_variant(persistence);
        let result = f(self, variant);
        self.release_variant();
        result
    }

    /// Claim the variant id before typechecking, so recursive calls can see it
    fn reserve_variant(&mut self, persistence: Persistence) -> FunctionVariantId {
        let variant = match persistence {
            Persistence::Cache => self
                .meta
                .fun_cache
                .reserve_variant_id(self.signature.id)
                .expect("Function was never declared"),
            // A discarded variant is never stored, so its id is never used
            Persistence::Discard => FunctionVariantId::new(0),
        };
        self.meta
            .fun_variants_in_typecheck
            .insert((self.signature.id, self.args.to_vec()), variant);
        variant
    }

    // Release function variant from the map holding currently typechecked ones
    fn release_variant(&mut self) {
        self.meta
            .fun_variants_in_typecheck
            .remove(&(self.signature.id, self.args.to_vec()));
    }

    /// Add all declared functions after the original function was declared,
    /// to bring them into the function context. This allows to call functions
    /// that were defined AFTER the declaration of the called function.
    fn add_forward_function_declarations(&mut self, context: &mut Context) {
        let funcall_global_scope = self
            .meta
            .context
            .scopes
            .first()
            .expect("Call site context must have a global scope");
        let fundecl_global_scope = context
            .scopes
            .first_mut()
            .expect("Function declaration context must have a global scope");
        for (name, decl) in &funcall_global_scope.funs {
            if !fundecl_global_scope.funs.contains_key(name) {
                fundecl_global_scope.funs.insert(name.clone(), decl.clone());
            }
        }
    }

    /// Typecheck the body inside the function's own context, with the arguments
    /// bound as local variables of the concrete provided types.
    fn typecheck_body(
        &mut self,
        context: &mut Context,
        block: &mut Block,
    ) -> Result<Vec<Option<usize>>, Failure> {
        // Capture trace, path and the error position
        let caller_trace = self.meta.context.trace.clone();
        let caller_path = self.meta.context.path.clone();
        let fun_call_pos = self
            .fun_call_tok
            .as_ref()
            .map(|tok| PositionInfo::from_token(self.meta, Some(tok.clone())));

        // Warnings should be displayed only if this is a first pass typecheck
        // It's is to avoid duplicate warning messages
        let should_suppress = self.meta.fun_cache.is_first_pass_done(self.signature.id);
        let signature = self.signature;
        let args = self.args;
        let mut global_ids = Vec::with_capacity(signature.params.len());

        self.meta.with_suppress_warnings(should_suppress, |meta| {
            // Swap the contexts to use the function context
            meta.with_context_ref(context, |meta| {
                // Create a sub context for new variables in function
                meta.with_push_scope(true, |meta| {
                    // Inside its own body, the function is called by its declared name, not the caller's alias
                    let mut own_signature = signature.clone();
                    own_signature.name.used.clone_from(&own_signature.name.declared);
                    // Add the function itself to the scope to allow recursion
                    meta.context
                        .scopes
                        .last_mut()
                        .unwrap()
                        .add_fun(own_signature);

                    for (arg, param) in izip!(args, &signature.params) {
                        let var = VariableDecl::new(param.name.clone(), arg.kind.clone())
                            .with_const(arg.const_ref)
                            .with_warn(VariableDeclWarn::from_token(
                                meta,
                                self.fun_call_tok.clone(),
                            ))
                            .with_ref(param.is_ref);
                        global_ids.push(meta.add_var(var));
                    }
                    // Set the expected return type if specified
                    if signature.returns != Type::Generic {
                        meta.context.fun_ret_type = Some(signature.returns.clone());
                    }
                    // Typecheck the function body without the types narrowed at the call site,
                    // because they belong to the caller's variables
                    let result =
                        meta.with_narrowed_types_ref(&mut Vec::new(), |meta| block.typecheck(meta));
                    if let Err(failure) = result {
                        return Err(prepend_call_site_trace(
                            failure,
                            &caller_trace,
                            &caller_path,
                            &meta.context.path,
                            fun_call_pos.as_ref(),
                        ));
                    }
                    Ok(())
                })
            })
        })?;

        Ok(global_ids)
    }
}

/// Rewrites an error's trace so it reads from the caller down into the callee,
/// which is what makes cross-file failures point at the right `import`.
fn prepend_call_site_trace(
    failure: Failure,
    caller_trace: &[PositionInfo],
    caller_path: &SourcePath,
    callee_path: &SourcePath,
    call_site: Option<&PositionInfo>,
) -> Failure {
    match failure {
        Failure::Loud(mut msg) => {
            let mut new_trace = Vec::new();
            if caller_path != callee_path {
                new_trace.extend(caller_trace.to_vec());
            }
            if let Some(pos) = call_site {
                new_trace.push(pos.clone());
            }
            new_trace.extend(msg.trace);
            msg.trace = new_trace;
            Failure::Loud(msg)
        }
        other => other,
    }
}

pub fn arity_mismatch(fun: &FunctionSignature, given: usize) -> String {
    let min_args = fun.required_arity();
    let max_args = fun.total_arity();

    let (bound, expected) = if min_args == max_args {
        ("", min_args)
    } else if given < min_args {
        ("at least ", min_args)
    } else {
        ("at most ", max_args)
    };

    // Determine the correct grammar
    let txt_arguments = pluralize(expected, "argument", "arguments");
    let txt_given = pluralize(given, "was given", "were given");
    format!(
        "Function '{}' expects {bound}{expected} {txt_arguments}, but {given} {txt_given}",
        fun.name.used
    )
}

pub fn argument_type_mismatch(
    fun: &FunctionSignature,
    index: usize,
    param: &FunctionParam,
    given: &Type,
) -> String {
    let arg_name = &param.name;
    let arg_type = &param.kind;
    let fun_name = &fun.name.used;
    let ordinal = (index + 1).to_ordinal_string();
    format!("{ordinal} argument '{arg_name}' of function '{fun_name}' expects type '{arg_type}', but '{given}' was given")
}

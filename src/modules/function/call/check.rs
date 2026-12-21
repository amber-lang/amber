use crate::modules::block::Block;
use crate::modules::expression::expr::{Expr, ExprType};
use crate::modules::function::core::monomorphize::{Monomorphizer, Persistence, ResolvedCall};
use crate::modules::function::core::signature::{FunctionParam, FunctionSignature, VariantArg};
use crate::modules::statement::stmt::StmtType;
use crate::modules::types::{Type, Typed};
use ordinal::ToOrdinal as _;
use crate::utils::ParserMetadata;
use heraclitus_compiler::prelude::*;
use similar_string::find_best_similarity;

/// Suggests the closest known function name if such exsits
pub fn similar_function_hint(meta: &ParserMetadata, name: &str) -> Option<String> {
    let names = Vec::from_iter(meta.get_fun_names());
    find_best_similarity(name, &names).and_then(|(match_name, score)| {
        (score >= 0.75).then(|| format!("Did you mean '{match_name}'?"))
    })
}

pub fn ref_argument_is_not_a_variable(
    fun: &FunctionSignature,
    index: usize,
    param: &FunctionParam,
) -> String {
    let arg_name = &param.name;
    let fun_name = &fun.name.used;
    let ordinal = (index + 1).to_ordinal_string();
    format!("Cannot pass {ordinal} argument '{arg_name}' as a reference to the function '{fun_name}' because it is not a variable")
}

/// Looks up the function by name, suggesting a close match when it is unknown.
pub fn resolve_function(
    meta: &ParserMetadata,
    tok: Option<Token>,
    name: &str,
) -> Result<FunctionSignature, Failure> {
    match meta.get_fun_declaration(name) {
        // TODO (performance): The `fun_decl` signature is cloned because the caller keeps using it
        // across `&mut meta` calls (`resolve_variant` needs both at once), so a reference into
        // `meta` can't be returned. A clone costs ~7 allocations (~1.8 KB, more with default
        // values) but happens once per call site. Storing signatures as `Rc<FunctionSignature>`
        // would make this clone a reference-count increment, if profiling shows it matters.
        Some(fun_decl) => Ok(fun_decl.clone()),
        None => {
            let message = format!("Function '{name}' does not exist");
            // Find other similar function if one exists
            match similar_function_hint(meta, name) {
                Some(comment) => error!(meta, tok, message, comment),
                None => error!(meta, tok, message),
            }
        }
    }
}

/// Resolve types and reference constness for specialization. Keep extra
/// arguments so the monomorphizer can report an arity mismatch.
pub fn resolve_arguments(
    meta: &mut ParserMetadata,
    fun: &FunctionSignature,
    args: &mut [Expr],
    tok: Option<Token>,
) -> Result<Vec<VariantArg>, Failure> {
    let mut resolved = Vec::with_capacity(args.len());
    for (index, expr) in args.iter_mut().enumerate() {
        let Some(param) = fun.params.get(index).filter(|param| param.is_ref) else {
            resolved.push(VariantArg::by_type(expr.get_type()));
            continue;
        };
        let Some(ExprType::VariableGet(var)) = &expr.value else {
            let message = ref_argument_is_not_a_variable(fun, index, param);
            return error!(meta, tok, message);
        };

        // Infer the element type of an empty array from the reference parameter.
        if let (Type::Array(inner), Type::Array(expected)) = (&expr.kind, &param.kind) {
            if **inner == Type::Generic && **expected != Type::Generic {
                meta.update_var_type(&var.name.used, param.kind.clone());
                expr.kind = param.kind.clone();
            }
        }
        if !var.is_const {
            meta.mark_var_modified(&var.name.used);
        }
        resolved.push(VariantArg {
            kind: expr.get_type(),
            const_ref: var.is_const,
        });
    }
    Ok(resolved)
}

/// Returns the variant compiled for `args`, monomorphizing one if this argument
/// combination has not been seen before.
pub fn resolve_variant(
    meta: &mut ParserMetadata,
    fun: &FunctionSignature,
    args: &[VariantArg],
    tok: Option<Token>,
) -> Result<ResolvedCall, Failure> {
    let id = fun.id;
    warmup_declared_types_pass(meta, fun, tok.clone());

    // If the function was previously called with the same arguments, reuse the
    // variant that was already compiled for them.
    let cached = meta
        .fun_cache
        .get_variants(id)
        .and_then(|mut variants| variants.find(|variant| variant.args == args))
        .map(|variant| ResolvedCall {
            return_type: variant.returns.clone(),
            variant_id: variant.id,
        });

    // TODO (performance): Variants from the warm-up pass (`Persistence::Discard`) are
    // never cached, so during warm-up every call site re-runs the callee's full
    // monomorphization (clone context and body, typecheck), and the callee's calls do
    // the same. The cost grows exponentially with call depth: in a chain of 6 functions
    // where each calls the next one 3 times, the last function is typechecked 364 times.
    match cached {
        Some(resolved) => Ok(resolved),
        None => {
            let persistence = Persistence::from_meta(meta);
            Monomorphizer::new(meta, fun, args, tok).run(persistence)
        }
    }
}

/// Typechecks the body once against the declared parameter types, before any
/// concrete call is compiled.
fn warmup_declared_types_pass(
    meta: &mut ParserMetadata,
    fun: &FunctionSignature,
    tok: Option<Token>,
) {
    if meta.fun_cache.is_first_pass_done(fun.id) {
        return;
    }
    let declared_args = fun.declared_args();
    let _ = meta.with_first_pass_ctx(true, |meta| {
        Monomorphizer::new(meta, fun, &declared_args, tok.clone())
            .run(Persistence::Discard)
            .map(|_| ())
    });
    meta.fun_cache.set_first_pass_done(fun.id);
}

/// Typechecks the functions declared in `block` that no call has typechecked,
/// against their declared parameter types. A call is what typechecks a function
/// body, so without this the errors in a function that nothing calls are never
/// reported. A function with generic parameters gets its types only from a
/// call, so it stays unchecked.
pub fn typecheck_uncalled_functions(meta: &mut ParserMetadata, block: &Block) -> SyntaxResult {
    for statement in &block.statements {
        let Some(StmtType::FunctionDeclaration(declaration)) = &statement.value else {
            continue;
        };
        if meta.fun_cache.is_first_pass_done(declaration.id) {
            continue;
        }
        if declaration
            .params
            .iter()
            .any(|param| param.kind == Type::Generic)
        {
            continue;
        }
        let Some(fun) = meta.get_fun_declaration(&declaration.name).cloned() else {
            continue;
        };
        let declared_args = fun.declared_args();
        meta.with_first_pass_ctx(true, |meta| {
            Monomorphizer::new(meta, &fun, &declared_args, None)
                .run(Persistence::Discard)
                .map(|_| ())
        })?;
        meta.fun_cache.set_first_pass_done(fun.id);
    }
    Ok(())
}

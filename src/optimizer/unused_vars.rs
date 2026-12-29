//! This optimizer removes unused variables from the AST in cases of:
//! 1. Transitive variables not being used (eg. `a = b; b = c;`)
//! 2. Variables being redeclared in certain scopes (non-conditional blocks)

use amber_meta::ContextManager;
use std::collections::{HashMap, HashSet, VecDeque};

use crate::modules::expression::literal::status::STATUS_VARIABLE;
use crate::modules::prelude::*;
use crate::raw_fragment;
use crate::translate::fragments::interpolable::InterpolablePart;
use crate::translate::fragments::var_expr::VarIndexValue;
use crate::translate::fragments::var_expr::VarRenderType::ArrayKeys;

type VarExprName = String;
type VarStmtName = String;

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
enum CondBlockBehavior {
    Begin,
    End,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
enum SymbolType {
    Expression(VarExprName),
    Statement(VarStmtName, Vec<VarExprName>),
    ConditionalBlock(CondBlockBehavior),
}

#[derive(Debug, Default, ContextManager)]
pub struct UnusedVariablesMetadata {
    symbols: VecDeque<SymbolType>,
    dependent_variables: Vec<VarExprName>,
    used_variables: HashSet<VarExprName>,
    /// Names of variables that appear outside of function bodies
    outer_variables: HashSet<VarStmtName>,
    #[context]
    in_function: bool,
    #[context]
    pub is_var_rhs_ctx: bool,
}

impl UnusedVariablesMetadata {
    pub fn is_var_used(&mut self, name: VarStmtName) -> bool {
        if self.used_variables.contains(&name) {
            return true;
        }
        let mut transitive_variables = HashMap::from([(name.clone(), vec![0_usize])]);
        let mut cond_block_scope: usize = 0;
        for symbol_type in self.symbols.iter() {
            match symbol_type {
                SymbolType::Expression(var_expr) => {
                    if transitive_variables.contains_key(var_expr) {
                        self.used_variables
                            .extend(transitive_variables.keys().cloned());
                        return true;
                    }
                }
                SymbolType::Statement(var_stmt, dependencies) => {
                    // Case when the same variable is self declared (`a=$a`)
                    if transitive_variables.contains_key(var_stmt)
                        && dependencies.contains(var_stmt)
                    {
                        continue;
                    }
                    // Variable statement is being reassigned with some unknown value
                    if let Some(scopes) = transitive_variables.get_mut(var_stmt) {
                        scopes.retain(|&scope| scope != cond_block_scope);
                    }
                    // If dependencies are used by this variable then this variable is also used
                    if dependencies
                        .iter()
                        .any(|dep| transitive_variables.contains_key(dep))
                    {
                        transitive_variables
                            .entry(var_stmt.clone())
                            .or_insert(Vec::new())
                            .push(cond_block_scope);

                        if self.used_variables.contains(var_stmt) {
                            self.used_variables
                                .extend(transitive_variables.keys().cloned());
                            return true;
                        }
                    }
                    // Remove relations to variables that arent used
                    transitive_variables.retain(|_key, field| !field.is_empty());
                }
                SymbolType::ConditionalBlock(CondBlockBehavior::Begin) => {
                    cond_block_scope += 1;
                }
                SymbolType::ConditionalBlock(CondBlockBehavior::End) => {
                    cond_block_scope = cond_block_scope.saturating_sub(1);
                }
            }
        }
        false
    }

    // Remove all symbols until the first variable statement with the given name
    pub fn move_to_var_stmt_init(&mut self, name: &VarStmtName) {
        let mut found = false;
        self.symbols.retain(|usage_type| {
            if let SymbolType::Statement(var_stmt, ..) = usage_type {
                if !found && var_stmt == name {
                    found = true;
                    return false;
                }
            }
            found
        });
    }
}

pub fn remove_unused_variables(ast: &mut FragmentKind) {
    let mut meta = UnusedVariablesMetadata::default();
    collect_variables_outside_functions(ast, &mut meta.outer_variables);
    find_unused_variables(ast, &mut meta);
    remove_non_existing_variables(ast, &mut meta, false);
    mark_unread_declarations(ast);
}

/// Names of variables that appear outside of function bodies. A function
/// body runs whenever the function is called, not where it is declared, so
/// the order of symbols cannot tell whether such a variable assigned inside
/// a function is read later.
fn collect_variables_outside_functions(ast: &FragmentKind, names: &mut HashSet<String>) {
    match ast {
        FragmentKind::Block(block) => {
            for statement in block.statements.iter() {
                collect_variables_outside_functions(statement, names);
            }
        }
        FragmentKind::List(list) => {
            for item in list.values.iter() {
                collect_variables_outside_functions(item, names);
            }
        }
        FragmentKind::Interpolable(interpolable) => {
            for item in interpolable.parts.iter() {
                if let InterpolablePart::Interp(frag) = item {
                    collect_variables_outside_functions(frag, names);
                }
            }
        }
        FragmentKind::Arithmetic(arith) => {
            if let Some(left) = &*arith.left {
                collect_variables_outside_functions(left, names);
            }
            if let Some(right) = &*arith.right {
                collect_variables_outside_functions(right, names);
            }
        }
        FragmentKind::Condition(cond) => {
            if let Some(left) = &*cond.left {
                collect_variables_outside_functions(left, names);
            }
            if let Some(right) = &*cond.right {
                collect_variables_outside_functions(right, names);
            }
        }
        FragmentKind::VarStmt(var_stmt) => {
            names.insert(var_stmt.get_name());
            collect_variables_outside_functions(&var_stmt.value, names);
            if let Some(index) = &var_stmt.index {
                collect_variables_outside_functions(index, names);
            }
        }
        FragmentKind::VarExpr(var_expr) => {
            names.insert(var_expr.get_name());
            if let Some(index) = &var_expr.index {
                match index.as_ref() {
                    VarIndexValue::Index(index) => {
                        collect_variables_outside_functions(index, names)
                    }
                    VarIndexValue::Range(start, end) => {
                        collect_variables_outside_functions(start, names);
                        collect_variables_outside_functions(end, names);
                    }
                }
            }
        }
        FragmentKind::Subprocess(subprocess) => {
            collect_variables_outside_functions(&subprocess.fragment, names)
        }
        FragmentKind::Log(log) => collect_variables_outside_functions(&log.value, names),
        FragmentKind::FunCall(fun) => {
            for arg in fun.args.iter() {
                collect_variables_outside_functions(arg, names);
            }
        }
        FragmentKind::FunDecl(_)
        | FragmentKind::Raw(_)
        | FragmentKind::Comment(_)
        | FragmentKind::Empty => {}
    }
}

// ShellCheck counts only literal `${name}` expansions as variable uses.
// References lowered to bare words (by-reference call arguments, `nameof`)
// or declarations kept for side effects (subprocess values, namerefs,
// return bindings) stay in the output unread; append a no-op expansion
// after such declarations so ShellCheck sees them used (SC2034).
fn mark_unread_declarations(ast: &mut FragmentKind) {
    let mut reads = HashSet::new();
    collect_real_reads(ast, &mut reads);
    let mut touched: HashSet<String> = HashSet::new();
    insert_unread_touches(ast, &reads, &mut touched);
}

fn collect_real_reads(ast: &FragmentKind, reads: &mut HashSet<String>) {
    match ast {
        FragmentKind::Block(block) => {
            for statement in block.statements.iter() {
                collect_real_reads(statement, reads);
            }
        }
        FragmentKind::List(list) => {
            for item in list.values.iter() {
                collect_real_reads(item, reads);
            }
        }
        FragmentKind::Interpolable(interpolable) => {
            for item in interpolable.parts.iter() {
                if let InterpolablePart::Interp(frag) = item {
                    collect_real_reads(frag, reads);
                }
            }
        }
        FragmentKind::Arithmetic(arith) => {
            if let Some(left) = &*arith.left {
                collect_real_reads(left, reads);
            }
            if let Some(right) = &*arith.right {
                collect_real_reads(right, reads);
            }
        }
        FragmentKind::Condition(cond) => {
            if let Some(left) = &*cond.left {
                collect_real_reads(left, reads);
            }
            if let Some(right) = &*cond.right {
                collect_real_reads(right, reads);
            }
        }
        FragmentKind::VarStmt(var_stmt) => {
            collect_real_reads(&var_stmt.value, reads);
            if let Some(index) = &var_stmt.index {
                collect_real_reads(index, reads);
            }
        }
        FragmentKind::VarExpr(var_expr) => {
            if !matches!(
                var_expr.render_type,
                VarRenderType::BashRef | VarRenderType::NameOf
            ) {
                reads.insert(var_expr.get_name());
            }
            if let Some(index) = &var_expr.index {
                match index.as_ref() {
                    VarIndexValue::Index(index) => collect_real_reads(index, reads),
                    VarIndexValue::Range(start, end) => {
                        collect_real_reads(start, reads);
                        collect_real_reads(end, reads);
                    }
                }
            }
        }
        FragmentKind::Subprocess(subprocess) => collect_real_reads(&subprocess.fragment, reads),
        FragmentKind::Log(log) => collect_real_reads(&log.value, reads),
        FragmentKind::FunDecl(fun) => {
            collect_real_reads(&fun.prologue, reads);
            collect_real_reads(&fun.body, reads);
        }
        FragmentKind::FunCall(fun) => {
            for arg in &fun.args {
                collect_real_reads(arg, reads);
            }
        }
        FragmentKind::Raw(_) | FragmentKind::Comment(_) | FragmentKind::Empty => {}
    }
}

fn insert_unread_touches(
    ast: &mut FragmentKind,
    reads: &HashSet<String>,
    touched: &mut HashSet<String>,
) {
    if let FragmentKind::FunDecl(fun) = ast {
        insert_unread_touches(&mut fun.prologue, reads, touched);
        insert_unread_touches(&mut fun.body, reads, touched);
        return;
    }
    if let FragmentKind::Block(block) = ast {
        let mut insertions = vec![];
        for statement in block.statements.iter_mut() {
            insert_unread_touches(statement, reads, touched);
        }
        for (index, statement) in block.statements.iter().enumerate() {
            if let FragmentKind::VarStmt(var_stmt) = statement {
                let name = var_stmt.get_name();
                if var_stmt.operator == "="
                    && var_stmt.index.is_none()
                    && !reads.contains(&name)
                    && touched.insert(name.clone())
                {
                    let expansion = VarExprFragment::new(&name, var_stmt.kind.clone())
                        .with_render_type(if var_stmt.kind.is_array() { ArrayKeys } else { VarRenderType::BashValue })
                        .to_frag();
                    // The touch resets `$?`, so it goes after a status capture
                    let next = block.statements.get(index + 1);
                    let offset = if next.is_some_and(is_status_capture) { 2 } else { 1 };
                    insertions.push((
                        index + offset,
                        ListFragment::new(vec![raw_fragment!(":"), expansion]).with_spaces().to_frag(),
                    ));
                }
            }
        }
        for (index, touch) in insertions.into_iter().rev() {
            block.statements.insert(index, touch);
        }
    }
}

/// Whether the statement captures the exit status of the previous one
fn is_status_capture(statement: &FragmentKind) -> bool {
    matches!(statement, FragmentKind::VarStmt(var_stmt) if var_stmt.get_name() == STATUS_VARIABLE)
}

fn remove_non_existing_variables(
    ast: &mut FragmentKind,
    meta: &mut UnusedVariablesMetadata,
    in_function: bool,
) {
    // A function definition has inner block that we check
    if let FragmentKind::FunDecl(fun) = ast {
        remove_non_existing_variables(&mut fun.prologue, meta, true);
        remove_non_existing_variables(&mut fun.body, meta, true);
        return;
    }
    if let FragmentKind::Block(block) = ast {
        let mut remove_indexes = vec![];
        for (index, statement) in block.statements.iter_mut().enumerate() {
            if let FragmentKind::VarStmt(var_stmt) = statement {
                if should_optimize_var_stmt(var_stmt) {
                    let name = var_stmt.get_name();
                    // A global assigned in a function is visible after every
                    // call of the function
                    let is_outer_variable = in_function && meta.outer_variables.contains(&name);
                    meta.move_to_var_stmt_init(&name);
                    // Always run the usage analysis: it records the variable as
                    // used, which keeps its later assignments alive
                    let is_used = meta.is_var_used(name);
                    if !is_outer_variable && !is_used {
                        remove_indexes.push(index);
                    }
                }
            } else {
                remove_non_existing_variables(statement, meta, in_function);
            }
        }
        // Remove variables that are not used
        for index in remove_indexes.iter().rev() {
            block.statements.remove(*index);
        }
    }
}

fn should_optimize_var_stmt(var_stmt: &VarStmtFragment) -> bool {
    // Refs cannot be optimized because they mutate external environment that could be used later on
    !var_stmt.is_ref
        && var_stmt.optimize_unused
        && var_stmt.index.is_none()
        && var_stmt.operator == "="
        && !var_stmt.value.is_mutating()
}

fn find_unused_variables(ast: &FragmentKind, meta: &mut UnusedVariablesMetadata) {
    match ast {
        FragmentKind::Block(block) => {
            if block.is_conditional {
                meta.symbols
                    .push_back(SymbolType::ConditionalBlock(CondBlockBehavior::Begin));
            }
            for statement in block.statements.iter() {
                find_unused_variables(statement, meta);
            }
            if block.is_conditional {
                meta.symbols
                    .push_back(SymbolType::ConditionalBlock(CondBlockBehavior::End));
            }
        }
        FragmentKind::List(list) => {
            for item in list.values.iter() {
                find_unused_variables(item, meta);
            }
        }
        FragmentKind::Interpolable(interpolable) => {
            for item in interpolable.parts.iter() {
                if let InterpolablePart::Interp(frag) = item {
                    find_unused_variables(frag, meta);
                }
            }
        }
        FragmentKind::Arithmetic(arith) => {
            if let Some(left) = &*arith.left {
                find_unused_variables(left, meta);
            }
            if let Some(right) = &*arith.right {
                find_unused_variables(right, meta);
            }
        }
        FragmentKind::Condition(cond) => {
            if let Some(left) = &*cond.left {
                find_unused_variables(left, meta);
            }
            if let Some(right) = &*cond.right {
                find_unused_variables(right, meta);
            }
        }
        FragmentKind::VarStmt(var_stmt) => {
            if should_optimize_var_stmt(var_stmt) {
                meta.with_is_var_rhs_ctx(true, |meta| {
                    find_unused_variables(&var_stmt.value, meta);
                });
                let dependencies = std::mem::take(&mut meta.dependent_variables);
                let name = var_stmt.get_name();
                // A global assigned in a function is always kept, so the
                // variables its value depends on are read
                if meta.in_function && meta.outer_variables.contains(&name) {
                    for dependency in dependencies.iter() {
                        meta.symbols
                            .push_back(SymbolType::Expression(dependency.clone()));
                    }
                }
                meta.symbols
                    .push_back(SymbolType::Statement(name, dependencies));
            } else {
                find_unused_variables(&var_stmt.value, meta);
                if let Some(index) = &var_stmt.index {
                    find_unused_variables(index, meta);
                }
            }
        }
        FragmentKind::VarExpr(var_expr) => {
            // A function can be called anywhere, so a global read inside of
            // it may observe any write to that global
            let name = var_expr.get_name();
            if meta.in_function && meta.outer_variables.contains(&name) {
                meta.used_variables.insert(name.clone());
            }
            if meta.is_var_rhs_ctx {
                meta.dependent_variables.push(name);
            } else {
                meta.symbols.push_back(SymbolType::Expression(name));
            }
            if let Some(index) = &var_expr.index {
                match index.as_ref() {
                    VarIndexValue::Index(index) => find_unused_variables(index, meta),
                    VarIndexValue::Range(start, end) => {
                        find_unused_variables(start, meta);
                        find_unused_variables(end, meta);
                    }
                }
            }
        }
        FragmentKind::Subprocess(subprocess) => {
            find_unused_variables(&subprocess.fragment, meta);
        }
        FragmentKind::Log(log) => find_unused_variables(&log.value, meta),
        FragmentKind::FunDecl(fun) => {
            meta.with_in_function(true, |meta| {
                find_unused_variables(&fun.prologue, meta);
                find_unused_variables(&fun.body, meta);
            });
        }
        // A variable read only as a call argument is still a variable in use
        FragmentKind::FunCall(fun) => {
            for arg in fun.args.iter() {
                find_unused_variables(arg, meta);
            }
        }
        FragmentKind::Raw(_) | FragmentKind::Comment(_) | FragmentKind::Empty => {}
    }
}

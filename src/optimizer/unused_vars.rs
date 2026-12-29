//! This optimizer removes variable assignments whose value is never read:
//! 1. The variable is not read anywhere, or only by variables that are
//!    themselves unused (eg. `a = 1; b = a;`)
//! 2. The variable is assigned again before it is read (eg. `a = 1; a = 2;`).
//!    This is decided only for statements that directly follow each other.
//!    A nested block in between may be a branch, a loop body or an early exit,
//!    so past it the assignment is kept if the variable is read anywhere at all.

use amber_meta::ContextManager;
use std::collections::{HashMap, HashSet, VecDeque};

use crate::modules::expression::literal::status::STATUS_VARIABLE;
use crate::modules::prelude::*;
use crate::translate::fragments::interpolable::InterpolablePart;
use crate::translate::fragments::var_expr::VarIndexValue;

type VarName = String;

/// Assignment that can be removed if its value is never read
#[derive(Debug, Clone, PartialEq, Eq)]
struct Assignment {
    name: VarName,
    /// Variables that the assigned value is computed from
    dependencies: Vec<VarName>,
    /// Declares a local variable, which would become global without it
    is_declaration: bool,
    /// Global assigned in a function, which is visible after every call of it
    is_global_side_effect: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SymbolType {
    /// Variable is read
    Read(VarName),
    /// Variable is assigned
    Assignment(Assignment),
    /// Retain the position for the removal pass, but drop the dependency edges.
    DeadAssignment,
    /// Block that may run any number of times begins or ends
    BlockBoundary { in_function: bool },
}

#[derive(Debug, Default, ContextManager)]
pub struct UnusedVariablesMetadata {
    symbols: Vec<SymbolType>,
    dependent_variables: Vec<VarName>,
    /// Variables that can be read at any time, eg. by a function call or by name
    escaping_variables: HashSet<VarName>,
    used_variables: HashSet<VarName>,
    /// Names of variables that appear outside of function bodies
    outer_variables: HashSet<VarName>,
    #[context]
    in_function: bool,
    #[context]
    is_var_rhs_ctx: bool,
}

impl UnusedVariablesMetadata {
    fn read_variable(&mut self, name: VarName) {
        if self.is_var_rhs_ctx {
            self.dependent_variables.push(name);
        } else {
            self.symbols.push(SymbolType::Read(name));
        }
    }

    /// Whether the variable is read anywhere, directly or by other used variables.
    /// Valid once `mark_used_variables` was called.
    #[cfg(test)]
    pub fn is_var_used(&mut self, name: VarName) -> bool {
        self.used_variables.contains(&name)
    }

    fn mark_used_variables(&mut self) {
        self.used_variables.clear();
        let mut dependencies_of: HashMap<&VarName, Vec<&VarName>> = HashMap::new();
        let mut pending: Vec<&VarName> = vec![];
        for symbol in self.symbols.iter() {
            match symbol {
                SymbolType::Read(name) => pending.push(name),
                SymbolType::Assignment(assignment) => {
                    if assignment.is_global_side_effect {
                        pending.extend(&assignment.dependencies);
                    }
                    dependencies_of
                        .entry(&assignment.name)
                        .or_default()
                        .extend(&assignment.dependencies);
                }
                SymbolType::DeadAssignment | SymbolType::BlockBoundary { .. } => {}
            }
        }
        while let Some(name) = pending.pop() {
            if self.used_variables.insert(name.clone()) {
                pending.extend(dependencies_of.get(name).into_iter().flatten());
            }
        }
    }

    /// Tells for each assignment, in source order, whether its value may be read
    fn find_used_assignments(&mut self) -> VecDeque<bool> {
        // Removing a dependency can make another assignment unread, which
        // can expose an earlier overwrite. Each retry drops at least one edge.
        loop {
            self.mark_used_variables();
            if !self.mark_dead_assignments() {
                break;
            }
        }
        std::mem::take(&mut self.symbols)
            .into_iter()
            .filter_map(|symbol| match symbol {
                SymbolType::Assignment(_) => Some(true),
                SymbolType::DeadAssignment => Some(false),
                _ => None,
            })
            .collect()
    }

    /// Returns whether the dependency graph changed.
    fn mark_dead_assignments(&mut self) -> bool {
        // Variables assigned again before being read, with no block in between
        let mut overwritten: HashSet<VarName> = HashSet::new();
        let mut removed_dependencies = false;
        for symbol in self.symbols.iter_mut().rev() {
            match symbol {
                SymbolType::Read(name) => {
                    overwritten.remove(name);
                }
                SymbolType::Assignment(assignment) => {
                    let name = &assignment.name;
                    let is_kept_when_overwritten =
                        assignment.is_declaration || self.escaping_variables.contains(name);
                    let is_used = assignment.is_global_side_effect
                        || self.used_variables.contains(name)
                            && (is_kept_when_overwritten || !overwritten.contains(name));
                    if is_used {
                        if !assignment.is_global_side_effect {
                            overwritten.insert(name.clone());
                        }
                        for dependency in assignment.dependencies.iter() {
                            overwritten.remove(dependency);
                        }
                    } else {
                        removed_dependencies |= !assignment.dependencies.is_empty();
                        *symbol = SymbolType::DeadAssignment;
                    }
                }
                SymbolType::DeadAssignment => {}
                // Declaring a function does not run its body
                SymbolType::BlockBoundary { in_function: true } => {
                    overwritten.retain(|name| self.outer_variables.contains(name));
                }
                SymbolType::BlockBoundary { in_function: false } => overwritten.clear(),
            }
        }
        removed_dependencies
    }
}

pub fn remove_unused_variables(ast: &mut FragmentKind) {
    let mut meta = UnusedVariablesMetadata::default();
    collect_variables_outside_functions(ast, &mut meta.outer_variables);
    record_assignments(ast, &mut meta);
    let mut used_assignments = meta.find_used_assignments();
    remove_unused_assignments(ast, &mut used_assignments);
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
            if !is_name_reference(var_expr) {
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
                    let expansion = if var_stmt.kind.is_native_array() {
                        format!("{name}[@]")
                    } else {
                        name
                    };
                    // The touch resets `$?`, so it goes after a status capture
                    let next = block.statements.get(index + 1);
                    let offset = if next.is_some_and(is_status_capture) {
                        2
                    } else {
                        1
                    };
                    insertions.push((
                        index + offset,
                        RawFragment::from(format!(": \"${{{expansion}}}\"")).to_frag(),
                    ));
                }
            }
        }
        for (index, touch) in insertions.into_iter().rev() {
            block.statements.insert(index, touch);
        }
    }
}

/// Whether the statement starts by capturing the exit status of the previous one
fn is_status_capture(statement: &FragmentKind) -> bool {
    match statement {
        FragmentKind::VarStmt(var_stmt) => var_stmt.get_name() == STATUS_VARIABLE,
        // The capture and the `?` check that follows it are grouped in a block
        FragmentKind::Block(block) => block.statements.first().is_some_and(is_status_capture),
        _ => false,
    }
}

/// Visits the assignments in the same order as `record_assignments`
fn remove_unused_assignments(ast: &mut FragmentKind, used_assignments: &mut VecDeque<bool>) {
    match ast {
        FragmentKind::FunDecl(fun) => {
            remove_unused_assignments(&mut fun.prologue, used_assignments);
            remove_unused_assignments(&mut fun.body, used_assignments);
        }
        FragmentKind::Block(block) => {
            block.statements.retain_mut(|statement| match statement {
                FragmentKind::VarStmt(var_stmt) if should_optimize_var_stmt(var_stmt) => {
                    used_assignments.pop_front().unwrap_or(true)
                }
                _ => {
                    remove_unused_assignments(statement, used_assignments);
                    true
                }
            });
        }
        _ => {}
    }
}

/// Whether the variable is passed by its name instead of by its value
fn is_name_reference(var_expr: &VarExprFragment) -> bool {
    matches!(
        var_expr.render_type,
        VarRenderType::BashRef | VarRenderType::NameOf
    )
}

fn should_optimize_var_stmt(var_stmt: &VarStmtFragment) -> bool {
    // Refs cannot be optimized because they mutate external environment that could be used later on
    !var_stmt.is_ref
        && var_stmt.optimize_unused
        && var_stmt.index.is_none()
        && var_stmt.operator == "="
        && !var_stmt.value.is_mutating()
}

/// Records in the metadata the assignments that can be removed. They are direct
/// statements of blocks and function bodies. Any other fragment is only
/// searched for reads.
fn record_assignments(ast: &FragmentKind, meta: &mut UnusedVariablesMetadata) {
    match ast {
        FragmentKind::FunDecl(fun) => {
            meta.with_in_function(true, |meta| {
                record_assignments(&fun.prologue, meta);
                record_assignments(&fun.body, meta);
            });
        }
        FragmentKind::Block(block) => {
            // A block that is neither conditional nor indented only groups statements
            let has_boundary = block.is_conditional || block.increase_indent;
            let in_function = meta.in_function;
            if has_boundary {
                meta.symbols.push(SymbolType::BlockBoundary { in_function });
            }
            for statement in block.statements.iter() {
                match statement {
                    FragmentKind::VarStmt(var_stmt) if should_optimize_var_stmt(var_stmt) => {
                        record_assignment(var_stmt, meta);
                    }
                    _ => record_assignments(statement, meta),
                }
            }
            if has_boundary {
                meta.symbols.push(SymbolType::BlockBoundary { in_function });
            }
        }
        _ => record_reads(ast, meta),
    }
}

fn record_assignment(var_stmt: &VarStmtFragment, meta: &mut UnusedVariablesMetadata) {
    meta.with_is_var_rhs_ctx(true, |meta| {
        record_reads(&var_stmt.value, meta);
    });
    let name = var_stmt.get_name();
    let is_global_side_effect = meta.in_function && meta.outer_variables.contains(&name);
    let dependencies = std::mem::take(&mut meta.dependent_variables);
    meta.symbols.push(SymbolType::Assignment(Assignment {
        name,
        dependencies,
        is_declaration: var_stmt.is_local,
        is_global_side_effect,
    }));
}

fn record_reads(ast: &FragmentKind, meta: &mut UnusedVariablesMetadata) {
    match ast {
        FragmentKind::Block(block) => {
            for statement in block.statements.iter() {
                record_reads(statement, meta);
            }
        }
        FragmentKind::List(list) => {
            for item in list.values.iter() {
                record_reads(item, meta);
            }
        }
        FragmentKind::Interpolable(interpolable) => {
            for item in interpolable.parts.iter() {
                if let InterpolablePart::Interp(frag) = item {
                    record_reads(frag, meta);
                }
            }
        }
        FragmentKind::Arithmetic(arith) => {
            if let Some(left) = &*arith.left {
                record_reads(left, meta);
            }
            if let Some(right) = &*arith.right {
                record_reads(right, meta);
            }
        }
        FragmentKind::Condition(cond) => {
            if let Some(left) = &*cond.left {
                record_reads(left, meta);
            }
            if let Some(right) = &*cond.right {
                record_reads(right, meta);
            }
        }
        FragmentKind::VarStmt(var_stmt) => {
            // This write survives optimization. A compound or indexed write
            // needs the old value, and a function write needs its local binding.
            let name = var_stmt.get_name();
            let needs_local_binding = meta.in_function
                && !var_stmt.is_local
                && !var_stmt.is_ref
                && !meta.outer_variables.contains(&name);
            if var_stmt.operator != "=" || var_stmt.index.is_some() || needs_local_binding {
                meta.read_variable(name);
            }
            record_reads(&var_stmt.value, meta);
            if let Some(index) = &var_stmt.index {
                record_reads(index, meta);
            }
        }
        FragmentKind::VarExpr(var_expr) => {
            // A function can be called anywhere, so a global read inside of
            // it may observe any write to that global. The same applies to
            // a variable that is referred to by its name. The status variable
            // is a global shared by all functions.
            let name = var_expr.get_name();
            let is_outer_variable = meta.in_function
                && (name == STATUS_VARIABLE || meta.outer_variables.contains(&name));
            if is_outer_variable || is_name_reference(var_expr) {
                meta.escaping_variables.insert(name.clone());
            }
            meta.read_variable(name);
            if let Some(index) = &var_expr.index {
                match index.as_ref() {
                    VarIndexValue::Index(index) => record_reads(index, meta),
                    VarIndexValue::Range(start, end) => {
                        record_reads(start, meta);
                        record_reads(end, meta);
                    }
                }
            }
        }
        FragmentKind::Subprocess(subprocess) => {
            record_reads(&subprocess.fragment, meta);
        }
        FragmentKind::Log(log) => record_reads(&log.value, meta),
        FragmentKind::FunDecl(fun) => {
            record_reads(&fun.prologue, meta);
            record_reads(&fun.body, meta);
        }
        // A variable read only as a call argument is still a variable in use
        FragmentKind::FunCall(fun) => {
            for arg in fun.args.iter() {
                record_reads(arg, meta);
            }
        }
        FragmentKind::Raw(_) | FragmentKind::Comment(_) | FragmentKind::Empty => {}
    }
}

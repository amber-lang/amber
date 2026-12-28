//! This optimizer reduces ephemeral variables to the variables that use them.
//! Ephemeral variable is a variable that is created internally by a compiler
//! just to hold a value for a single expression. Variable statements are
//! marked as ephemeral by the compiler in a case when we create an additional
//! variable just to hold a temporary value.
//!
//! We handle two cases:
//! 1. (eph = 5; var = eph) -> (var = 5)
//! 2. (eph1 = 5; eph2 = eph1; var = eph2) -> (var = 5)

use crate::modules::prelude::*;

/// Moves the value of the first statement into the second one, if the first one
/// is an ephemeral variable that the second one only copies
fn inline_ephemeral_variable(statements: &mut [FragmentKind]) -> bool {
    let [FragmentKind::VarStmt(first), FragmentKind::VarStmt(second), ..] = statements else {
        return false;
    };
    let FragmentKind::VarExpr(expression) = second.value.as_ref() else {
        return false;
    };
    let is_regular_variable = !expression.is_length
        && !expression.is_ref
        && !expression.is_array_to_string
        && expression.index.is_none();
    let can_inline = first.is_ephemeral
        && first.get_name() == expression.get_name()
        && is_regular_variable;
    if can_inline {
        second.value = first.value.clone();
    }
    can_inline
}

pub fn remove_ephemeral_variables(ast: &mut FragmentKind) {
    // Function bodies hold ephemeral variables too
    if let FragmentKind::FunDecl(fun) = ast {
        remove_ephemeral_variables(&mut fun.prologue);
        remove_ephemeral_variables(&mut fun.body);
        return;
    }
    if let FragmentKind::Block(block) = ast {
        let mut i = 0;
        while i < block.statements.len() {
            if inline_ephemeral_variable(&mut block.statements[i..]) {
                block.statements.remove(i);
                // Check the same position again, so chains collapse in O(n) time
                continue;
            }
            i += 1;
        }

        // Recursively optimize nested blocks
        for item in &mut block.statements {
            remove_ephemeral_variables(item);
        }
    }
}

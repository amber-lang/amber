//! The outer array stays native. Each inner array occupies one shell word,
//! with each element prefixed by its character count and a colon. Packing
//! one level at a time also works for deeper arrays, including empty rows.
use crate::fragments;
use crate::modules::prelude::*;
use crate::modules::types::Type;

/// Save the helper's output before translating another call that might overwrite it.
fn capture(meta: &mut TranslateMetadata, name: &str, kind: Type) -> FragmentKind {
    let output = VarExprFragment::new(name, kind.clone()).to_frag();
    let stmt =
        VarStmtFragment::new("AMBER_ARRAY", kind, output).with_global_id(meta.gen_value_id());
    meta.push_ephemeral_variable(stmt).to_frag()
}

/// Convert an element to a single word for storage in a container.
pub fn pack(meta: &mut TranslateMetadata, value: FragmentKind, kind: &Type) -> FragmentKind {
    if !kind.is_array() {
        return value;
    }
    meta.array_used = true;
    meta.stmt_queue
        .push_back(fragments!("__amber_array_pack ", value));
    capture(meta, "AMBER_PACKED", Type::Text)
}

/// Restore a single stored element to its native representation.
pub fn unpack(meta: &mut TranslateMetadata, value: FragmentKind, kind: &Type) -> FragmentKind {
    if !kind.is_array() {
        return value;
    }
    meta.array_used = true;
    meta.stmt_queue
        .push_back(fragments!("__amber_array_unpack ", value));
    capture(meta, "AMBER_UNPACKED", kind.clone())
}

/// Loops and destructuring must unpack in the body, after the source has
/// been assigned and, for failable expressions, only on success.
pub fn assign_element(meta: &mut TranslateMetadata, mut stmt: VarStmtFragment) -> FragmentKind {
    if !stmt.kind.is_array() {
        return stmt.to_frag();
    }
    meta.array_used = true;
    let output = VarExprFragment::new("AMBER_UNPACKED", stmt.kind.clone()).to_frag();
    let word = std::mem::replace(&mut *stmt.value, output);
    BlockFragment::new(
        vec![fragments!("__amber_array_unpack ", word), stmt.to_frag()],
        false,
    )
    .to_frag()
}

/// Format inner arrays as bracketed, space-separated rows for text output.
pub fn display(meta: &mut TranslateMetadata, value: FragmentKind, mut kind: &Type) -> FragmentKind {
    let mut depth = 0;
    while let Type::Array(inner) = kind {
        depth += 1;
        kind = inner;
    }
    if depth < 2 {
        return value;
    }
    meta.array_used = true;
    meta.stmt_queue.push_back(fragments!(
        crate::raw_fragment!("__amber_array_display {depth} "),
        value
    ));
    capture(meta, "AMBER_DISPLAY", Type::Text)
}

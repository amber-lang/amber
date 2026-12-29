//! Nested arrays are scalar heap IDs. A flat array crosses the native shell
//! boundary only when stored as a child or consumed as a whole value.
use crate::modules::expression::expr::{Expr, ExprType};
use crate::modules::prelude::*;
use crate::modules::types::Type;
use crate::translate::fragments::var_expr::format_position;
use crate::utils::ShellType;
use crate::{fragments, raw_fragment};

pub fn call(meta: &mut TranslateMetadata, name: &str, args: Vec<FragmentKind>) {
    meta.array_used = true;
    let mut parts = vec![raw_fragment!("__amber_{name}")];
    parts.extend(args);
    meta.stmt_queue
        .push_back(ListFragment::new(parts).with_spaces().to_frag());
}

pub fn capture(meta: &mut TranslateMetadata, name: &str, kind: Type) -> FragmentKind {
    let output = VarExprFragment::new(name, kind.clone()).to_frag();
    let stmt =
        VarStmtFragment::new("AMBER_ARRAY", kind, output).with_global_id(meta.gen_value_id());
    meta.push_ephemeral_variable(stmt).to_frag()
}

/// A literal already owns its handle. Other expressions can alias an existing
/// binding, including through a conditional or an indexed read.
pub fn share(meta: &mut TranslateMetadata, expr: &Expr, value: &FragmentKind) {
    if expr.kind.is_handle() && !matches!(expr.value, Some(ExprType::Array(_))) {
        call(meta, "share", vec![value.clone()]);
    }
}

pub fn create(meta: &mut TranslateMetadata, args: Vec<FragmentKind>, kind: Type) -> FragmentKind {
    call(meta, "array_new", args);
    capture(meta, "AMBER_ID", kind)
}

/// Reading another subscript or the length can use a row ID directly.
pub fn handle(meta: &mut TranslateMetadata, expr: &Expr) -> Option<FragmentKind> {
    if let Some(ExprType::Parentheses(group)) = &expr.value {
        return handle(meta, &group.value);
    }
    if let Some(ExprType::Access(access)) = &expr.value {
        if let Some(value) = access.read_stored(meta) {
            return Some(value);
        }
    }
    expr.kind
        .is_handle()
        .then(|| expr.translate_eval(meta, false))
}

pub fn element(meta: &mut TranslateMetadata, expr: &Expr) -> FragmentKind {
    if expr.kind.is_array() {
        if let Some(value) = handle(meta, expr) {
            if !matches!(expr.value, Some(ExprType::Array(_))) {
                call(meta, "share", vec![value.clone()]);
            }
            return value;
        }
        let value = expr.translate_eval(meta, false);
        // Preserve the subscripts of sparse native arrays on import.
        // Under emulate ksh, zsh arrays are always dense.
        if !matches!(meta.target.shell, ShellType::Zsh) {
            if let FragmentKind::VarExpr(var) = &value {
                if var.index.is_none() && matches!(expr.value, Some(ExprType::VariableGet(_))) {
                    let keys = var
                        .clone()
                        .with_render_type(VarRenderType::ArrayKeys)
                        .to_frag();
                    call(meta, "array_import", vec![keys, value]);
                    return capture(meta, "AMBER_ID", Type::Int);
                }
            }
        }
        return create(meta, vec![value], Type::Int);
    }
    expr.translate_eval(meta, false)
}

pub fn location(index: &Expr) -> FragmentKind {
    let location = format_position(index.position.as_ref()).unwrap_or_else(|| "unknown".into());
    raw_fragment!("'{}'", location.replace('\'', "'\\''"))
}

pub fn materialize(meta: &mut TranslateMetadata, value: FragmentKind, kind: &Type) -> FragmentKind {
    if !kind.is_native_array() {
        return value;
    }
    call(meta, "array_export", vec![value, fragments!("read")]);
    let output = VarExprFragment::new("AMBER_ITEMS", kind.clone())
        .with_render_type(VarRenderType::ArrayWithKeys)
        .to_frag();
    let stmt = VarStmtFragment::new("AMBER_ROW", kind.clone(), output)
        .with_global_id(meta.gen_value_id());
    meta.push_ephemeral_variable(stmt)
        .with_render_type(VarRenderType::ArrayWithKeys)
        .to_frag()
}

pub fn snapshot(meta: &mut TranslateMetadata, value: FragmentKind, children: bool) -> VarExprFragment {
    let mode = if children { "share" } else { "read" };
    call(meta, "array_export", vec![value, raw_fragment!("{mode}")]);
    VarExprFragment::new("AMBER_ITEMS", Type::array_of(Type::Int))
}

pub fn assign_element(meta: &mut TranslateMetadata, mut stmt: VarStmtFragment) -> FragmentKind {
    if !stmt.kind.is_native_array() {
        return stmt.to_frag();
    }
    meta.array_used = true;
    let output = VarExprFragment::new("AMBER_ITEMS", stmt.kind.clone())
        .with_render_type(VarRenderType::ArrayWithKeys)
        .to_frag();
    let id = std::mem::replace(&mut *stmt.value, output);
    BlockFragment::new(
        vec![
            fragments!("__amber_array_export ", id, " read"),
            stmt.to_frag(),
        ],
        false,
    )
    .to_frag()
}

pub fn shape(mut kind: &Type) -> FragmentKind {
    let mut shape = String::new();
    while let Type::Array(inner) = kind {
        shape.push('a');
        kind = inner;
    }
    raw_fragment!("{shape}")
}

pub fn display(meta: &mut TranslateMetadata, value: FragmentKind, kind: &Type) -> FragmentKind {
    if !kind.is_handle() {
        return value;
    }
    call(meta, "display", vec![shape(kind), value]);
    capture(meta, "AMBER_DISPLAY", Type::Text)
}

pub fn compare(
    meta: &mut TranslateMetadata,
    left: &Expr,
    right: &Expr,
    negate: bool,
) -> FragmentKind {
    let args = vec![
        shape(&left.kind),
        left.translate(meta),
        right.translate(meta),
    ];
    call(meta, "compare", args);
    let result = capture(meta, "AMBER_EQUAL", Type::Bool);
    if negate {
        ArithmeticFragment::new(None, ArithOp::Not, result).to_frag()
    } else {
        result
    }
}

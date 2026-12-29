//! Tests of fragments that are not reached by a script on the default target
use crate::modules::prelude::*;
use crate::modules::types::Type;
use crate::translate::compute::ArithOp;
use crate::translate::fragments::interpolable::{
    InterpolableFragment, InterpolablePart, InterpolableRenderType,
};
use crate::translate::fragments::log::LogFragment;
use crate::translate::fragments::var_expr::{format_position, VarExprFragment};
use crate::translate::fragments::var_stmt::VarStmtFragment;
use crate::compiler::{AmberCompiler, CompilerOptions, SourcePath};
use crate::modules::condition::failure_handler::FailureHandler;
use crate::modules::statement::comment_doc::CommentDoc;
use crate::utils::{ParserMetadata, ShellType, TranslateMetadata};
use heraclitus_compiler::prelude::{Failure, Position, PositionInfo, SyntaxModule};

fn metadata(target: ShellType) -> TranslateMetadata {
    let meta = ParserMetadata::new(vec![], SourcePath::Stdin, "");
    let options = CompilerOptions::default().with_target(Some(target));
    TranslateMetadata::new(meta, &options)
}

fn raw(text: &str) -> FragmentKind {
    RawFragment::new(text).to_frag()
}

fn command() -> FragmentKind {
    SubprocessFragment::new(raw("date")).to_frag()
}

fn text(parts: Vec<InterpolablePart>, render_type: InterpolableRenderType) -> InterpolableFragment {
    InterpolableFragment::new(parts, render_type)
}

fn render(fragment: FragmentKind) -> String {
    fragment.to_string(&mut metadata(ShellType::BashModern))
}

#[test]
fn statements_run_the_commands_of_their_values() {
    let wrap: [fn(FragmentKind) -> FragmentKind; 3] = [
        |value| VarStmtFragment::new("a", Type::Text, value).to_frag(),
        |value| BlockFragment::new(vec![raw(":"), value], false).to_frag(),
        |value| LogFragment::new(value).to_frag(),
    ];
    for wrap in wrap {
        assert!(wrap(command()).is_mutating());
        assert!(wrap(command()).is_running_command());
        assert!(!wrap(raw("1")).is_mutating());
        assert!(!wrap(raw("1")).is_running_command());
    }
}

#[test]
fn log_uses_printf_when_echo_could_change_the_text() {
    let literal = |parts| text(parts, InterpolableRenderType::StringLiteral);
    let part = |value: &str| InterpolablePart::String(value.to_string());
    let log = |value: InterpolableFragment| render(LogFragment::new(value.to_frag()).to_frag());

    assert_eq!(log(literal(vec![part("a")])), "echo \"a\"");
    // The value could start with a dash
    assert!(log(literal(vec![InterpolablePart::Interp(raw("$a"))])).starts_with("printf"));
    assert!(log(literal(vec![])).starts_with("printf"));
    assert!(log(text(vec![part("a")], InterpolableRenderType::GlobalContext)).starts_with("printf"));
    // An empty list has nothing that could be changed
    assert!(render(LogFragment::new(ListFragment::new(vec![]).to_frag()).to_frag()).starts_with("echo"));
}

#[test]
fn command_text_inside_of_another_is_not_quoted() {
    let part = |value: &str| InterpolablePart::String(value.to_string());
    let inner = text(vec![part("ls -l")], InterpolableRenderType::GlobalContext).to_frag();
    let outer = text(
        vec![part("sudo "), InterpolablePart::Interp(inner)],
        InterpolableRenderType::GlobalContext,
    );
    assert_eq!(render(outer.with_quotes(false).to_frag()), "sudo ls -l");
}

#[test]
fn single_quotes_are_closed_after_a_value_at_the_end() {
    let command = text(
        vec![
            InterpolablePart::String("echo '".to_string()),
            InterpolablePart::Interp(raw("$a")),
        ],
        InterpolableRenderType::GlobalContext,
    );
    assert_eq!(render(command.with_quotes(false).to_frag()), "echo ''\"$a\"");
}

#[test]
fn arithmetic_joins_conditions() {
    let join = |op| render(ArithmeticFragment::new(raw("1"), op, raw("0")).to_frag());
    assert_eq!(join(ArithOp::And), "\"$(( 1 && 0 ))\"");
    assert_eq!(join(ArithOp::Or), "\"$(( 1 || 0 ))\"");
}

#[test]
fn end_of_file_has_no_position_to_report() {
    let mut position = PositionInfo::at_pos(Some("main.ab"), (3, 7), 0, 1);
    assert_eq!(format_position(Some(&position)).as_deref(), Some("main.ab:3:7"));
    position.position = Position::EOF;
    assert_eq!(format_position(Some(&position)), None);
}

#[test]
fn reference_to_a_reference_depends_on_the_shell() {
    let render = |target| {
        let mut meta = metadata(target);
        VarExprFragment::new("a", Type::Text)
            .with_ref(true)
            .with_quotes(false)
            .render_variable_reference(&mut meta)
    };
    assert_eq!(render(ShellType::BashModern), "${!a}");
    assert_eq!(render(ShellType::BashLegacy), "${a}");
    assert_eq!(render(ShellType::Ksh), "${!a}");
    assert_eq!(render(ShellType::Zsh), "${(P)a}");
}

#[test]
fn value_of_an_undeclared_reference_depends_on_the_shell() {
    let render = |target| {
        VarExprFragment::new("a", Type::Text)
            .with_ref(true)
            .with_declared(false)
            .to_frag()
            .to_string(&mut metadata(target))
    };
    assert_eq!(render(ShellType::BashModern), "\"${!a}\"");
    assert_eq!(render(ShellType::BashLegacy), "\"${!a}\"");
    assert_eq!(render(ShellType::Zsh), "\"${(P)a}\"");
    // It is a part of a text for `eval`
    assert_eq!(render(ShellType::Ksh), r#"\"\${${a}}\""#);
}

#[test]
fn commands_are_escaped_inside_of_eval() {
    let mut meta = metadata(ShellType::BashLegacy);
    meta.eval_ctx = true;
    assert_eq!(command().to_string(&mut meta), r#"\"\$(eval \"date\")\""#.replace(r#"eval \"date\""#, "eval \"date\""));
}

#[test]
fn syntax_that_does_not_match_fails_quietly() {
    let parse = |code: &str| {
        let options = CompilerOptions::default();
        let compiler = AmberCompiler::new(code.to_string(), SourcePath::Stdin, options);
        let tokens = compiler.tokenize().expect("Failed to read the code");
        ParserMetadata::new(tokens, SourcePath::Stdin, code)
    };
    // Other syntax can still match these tokens
    let handler = FailureHandler::new().parse(&mut parse("echo(1)"));
    assert!(matches!(handler, Err(Failure::Quiet(_))));
    let comment = CommentDoc::new().parse(&mut parse(""));
    assert!(matches!(comment, Err(Failure::Quiet(_))));
}

#[test]
fn undeclared_array_reference_is_set_with_eval_on_ksh() {
    let render = |target| {
        VarStmtFragment::new("a", Type::array_of(Type::Int), raw("1"))
            .with_ref(true)
            .with_declared(false)
            .to_frag()
            .to_string(&mut metadata(target))
    };
    assert_eq!(render(ShellType::BashModern), "a=(1)");
    assert_eq!(render(ShellType::Ksh), "eval \"a=(1)\"");
}

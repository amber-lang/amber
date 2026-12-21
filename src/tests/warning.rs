/// Tests for Amber scripts that check for warning messages.
use super::script_test;
use super::TestOutcomeTarget;
use test_generator::test_resources;

/// Autoload the Amber test files in warning, match the output in the comment
#[test_resources("src/tests/warning/*.ab")]
fn test_warning(input: &str) {
    script_test(input, TestOutcomeTarget::Success);
}

#[test]
fn target_dependent_dead_code_warnings() {
    use crate::compiler::{AmberCompiler, CompilerOptions};
    use crate::utils::ShellType;
    use crate::SourcePath;

    for target in [ShellType::BashModern, ShellType::BashLegacy, ShellType::Zsh, ShellType::Ksh] {
        for (condition, expected_warnings) in [
            (r#"shellname() == "bash""#, 0),
            (r#"shellname() != "bash""#, 0),
            (r#"not (shellname() == "bash")"#, 0),
            (r#"true and (shellname() == "bash")"#, 0),
            (r#"false or (shellname() == "bash")"#, 0),
            (r#"(shellname() == "bash") and false"#, 1),
            (r#"false and (shellname() == "bash")"#, 1),
            (r#"(shellname() == "bash") or true"#, 1),
            (r#"true or (shellname() == "bash")"#, 1),
        ] {
            let code = format!(
                "if {condition} {{ echo(\"yes\") }} else {{ echo(\"no\") }}"
            );
            let options = CompilerOptions::default().with_target(Some(target));
            let (warnings, _) = AmberCompiler::new(code, SourcePath::Stdin, options).compile().unwrap();
            assert_eq!(warnings.len(), expected_warnings, "{condition} on {target:?}");
        }

        let code = r#"if {
            shellname() == "bash": echo("bash")
            shellname() == "zsh": echo("zsh")
            shellname() == "ksh": echo("ksh")
            else { echo("other") }
        }"#;
        let options = CompilerOptions::default().with_target(Some(target));
        let (warnings, _) = AmberCompiler::new(code.into(), SourcePath::Stdin, options).compile().unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}

#[test]
fn warnings_follow_source_order() {
    use crate::compiler::{AmberCompiler, CompilerOptions};
    use crate::SourcePath;
    use heraclitus_compiler::prelude::Position;

    let code = r#"main {
        let name = "x"
        let score = 123
        let value = 123
        echo(name)
        echo(score)
        let simple = "Hello"
        let long = "The quick brown fox"
        let mixed = "a {value}"
        let unused_a = 1
        let unused_b = 2
    }"#;
    // The unsorted order comes from hash maps, so try a few times to catch it
    for _ in 0..10 {
        let options = CompilerOptions::default();
        let (warnings, _) = AmberCompiler::new(code.into(), SourcePath::Stdin, options)
            .compile()
            .unwrap();
        let rows: Vec<usize> = warnings
            .iter()
            .map(|warning| match warning.trace.first().map(|pos| &pos.position) {
                Some(Position::Pos(row, _)) => *row,
                other => panic!("Warning without a row: {other:?}"),
            })
            .collect();
        assert!(rows.len() >= 6, "Expected several warnings, got {rows:?}");
        let mut sorted = rows.clone();
        sorted.sort();
        assert_eq!(rows, sorted, "Warnings are not in source order");
    }
}

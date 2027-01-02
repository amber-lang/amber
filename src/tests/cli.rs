// Tests for the amber CLI binary functionality using internal APIs.
// These tests use internal compilation and execution functions instead of
// relying on the external binary, making them more reliable and faster.

use std::fs::copy;
use crate::compiler::{AmberCompiler, CompilerOptions, SourcePath};
use crate::testing::get_tests_to_run;
use crate::TestCommand;
use std::path::{Path, PathBuf};

// Test that the bash error code is forwarded to the exit code of amber.
#[test]
fn bash_error_exit_code() {
    // Amber code
    let amber_code = r#"
        main {
            $ notexistingcommand $?
        }
        "#;

    // Amber compiler setup and parse
    let options = CompilerOptions::default();
    let compiler = AmberCompiler::new(amber_code.to_string(), SourcePath::Stdin, options);
    let (messages, bash_code) = compiler.compile().unwrap();

    // Assert no warnings
    assert_eq!(messages.len(), 0);

    // Execute the bash code and check the exit status
    let exit_status = AmberCompiler::execute(bash_code, vec![]).unwrap();
    assert_eq!(exit_status.code(), Some(127));
}

// Test that the main arguments are passed correctly
#[test]
fn main_args_passed_correctly() {
    // Amber code
    let amber_code = r#"
        main(args) {
            for arg in args {
                echo(arg)
            }
        }
        "#;

    // Amber compiler setup and parse
    let options = CompilerOptions::default();
    let compiler = AmberCompiler::new(amber_code.to_string(), SourcePath::Stdin, options);
    let (messages, bash_code) = compiler.compile().unwrap();

    // Assert no warnings
    assert_eq!(messages.len(), 0);

    // Prepend arguments to the bash code to simulate passing arguments
    // We use `set --` to set positional parameters
    let bash_code_with_args = format!("set -- one two three\n{}", bash_code);

    // Execute the bash code and check the output
    let output = AmberCompiler::find_shell(None)
        .expect("Failed to find shell")
        .arg("-c")
        .arg(bash_code_with_args)
        .output()
        .expect("Failed to execute shell");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.trim().lines().collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[1], "one");
    assert_eq!(lines[2], "two");
    assert_eq!(lines[3], "three");
}

#[test]
fn test_filtering() {
    let input = PathBuf::from("src/tests/validity");

    // Filter by test name "foo"
    let command = TestCommand {
        input: input.clone(),
        args: vec![],
        no_proc: vec![],
        target: None,
        test_case: Some("foo".to_string()),
    };
    let tests = get_tests_to_run(&command)
        .map_err(|e| format!("{:?}", e))
        .expect("Failed to get tests");

    // Should find test 'foo' from test_named_syntax.ab
    let found = tests.iter().any(|(path, name, _)| {
        path.to_string_lossy().contains("test_named_syntax") && name == "foo"
    });
    assert!(found, "Should find test 'foo' in test_named_syntax.ab");

    // Also verify we filtered out everything that doesn't match "foo"
    for (path, name, _) in &tests {
        let display = if name.is_empty() {
            format!("{}", path.display())
        } else {
            format!("{} ({})", path.display(), name)
        };
        assert!(
            display.contains("foo"),
            "Test {} should contain 'foo'",
            display
        );
    }
}

#[test]
fn test_input_prompt_stdin() {
    // Amber code using input_prompt
    let amber_code = r#"
        import { input_prompt } from "std/env"
        
        main {
            const name = input_prompt("Enter name: ")
            echo("Hello {name}")
        }
        "#;

    // Amber compiler setup and parse
    let options = CompilerOptions::default();
    let compiler = AmberCompiler::new(amber_code.to_string(), SourcePath::Stdin, options);
    let (messages, bash_code) = compiler.compile().unwrap();

    // Assert no warnings
    if !messages.is_empty() {
        for msg in messages {
            println!("{:?}", msg);
        }
        panic!("Compilation failed with warnings/errors");
    }

    // Execute the bash code with stdin input
    // We pipe "World" into the process
    let mut child = AmberCompiler::find_shell(None)
        .expect("Failed to find shell")
        .arg("-c")
        .arg(bash_code)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("Failed to spawn shell");

    {
        use std::io::Write;
        // We run this in a block to ensure stdin is closed after writing
        let stdin = child.stdin.as_mut().expect("Failed to open stdin");
        stdin
            .write_all(b"World\n")
            .expect("Failed to write to stdin");
    }

    let output = child.wait_with_output().expect("Failed to read stdout");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Hello World"));
}

#[test]
fn test_input_hidden_stdin() {
    // Amber code using input_hidden
    let amber_code = r#"
        import { input_hidden } from "std/env"
        
        main {
            const secret = input_hidden("Enter secret: ")
            echo("Secret: {secret}")
        }
        "#;

    // Amber compiler setup and parse
    let options = CompilerOptions::default();
    let compiler = AmberCompiler::new(amber_code.to_string(), SourcePath::Stdin, options);
    let (messages, bash_code) = compiler.compile().unwrap();

    // Assert no warnings
    if !messages.is_empty() {
        for msg in messages {
            println!("{:?}", msg);
        }
        panic!("Compilation failed with warnings/errors");
    }

    // Execute the bash code with stdin input
    // We pipe "SecretCode" into the process
    let mut child = AmberCompiler::find_shell(None)
        .expect("Failed to find shell")
        .arg("-c")
        .arg(bash_code)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("Failed to spawn shell");

    {
        use std::io::Write;
        // We run this in a block to ensure stdin is closed after writing
        let stdin = child.stdin.as_mut().expect("Failed to open stdin");
        stdin
            .write_all(b"SecretCode\n")
            .expect("Failed to write to stdin");
    }

    let output = child.wait_with_output().expect("Failed to read stdout");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Secret: SecretCode"));
}

#[test]
fn test_input_confirm_stdin() {
    // Amber code using input_confirm
    let amber_code = r#"
        import { input_confirm } from "std/env"
        
        main {
            if input_confirm("Continue?", false) {
                echo("Continued")
            } else {
                echo("Aborted")
            }
        }
        "#;

    // Amber compiler setup and parse
    let options = CompilerOptions::default();
    let compiler = AmberCompiler::new(amber_code.to_string(), SourcePath::Stdin, options);
    let (messages, bash_code) = compiler.compile().unwrap();

    // Assert no warnings
    if !messages.is_empty() {
        for msg in messages {
            println!("{:?}", msg);
        }
        panic!("Compilation failed with warnings/errors");
    }

    // Execute the bash code with stdin input
    // We pipe "y" into the process
    let mut child = AmberCompiler::find_shell(None)
        .expect("Failed to find shell")
        .arg("-c")
        .arg(bash_code)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("Failed to spawn shell");

    {
        use std::io::Write;
        // We run this in a block to ensure stdin is closed after writing
        let stdin = child.stdin.as_mut().expect("Failed to open stdin");
        stdin.write_all(b"y").expect("Failed to write to stdin");
    }

    let output = child.wait_with_output().expect("Failed to read stdout");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Continued"));
}

use assert_cmd::Command;
use predicates::prelude::*;
use std::sync::OnceLock;
use tempfile::{NamedTempFile, TempDir};

/// Builds the binary next to the binary of the tests and returns its path. The target directory
/// can be changed, and `cargo llvm-cov` measures only the binaries in its own one.
fn amber_bin() -> PathBuf {
    static AMBER_BIN: OnceLock<PathBuf> = OnceLock::new();

    AMBER_BIN
        .get_or_init(|| {
            let test_bin = std::env::current_exe().expect("Failed to locate the binary of the tests");
            let target_dir = test_bin
                .ancestors()
                // Cargo puts it in `deps` or `build` of the directory of the profile
                .find(|dir| dir.ends_with("deps") || dir.ends_with("build"))
                .and_then(|dir| dir.parent()?.parent())
                .expect("Failed to locate the target directory");
            let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
            let status = std::process::Command::new(cargo)
                .args(["build", "--quiet", "--bin", "amber", "--target-dir"])
                .arg(target_dir)
                .status()
                .expect("Failed to build amber binary for CLI tests");
            assert!(
                status.success(),
                "Failed to build amber binary for CLI tests"
            );
            target_dir
                .join("debug/amber")
                .with_extension(std::env::consts::EXE_EXTENSION)
        })
        .clone()
}

#[test]
fn test_cli_error_invalid_command() {
    let mut cmd = Command::new(amber_bin());
    cmd.arg("g-e").assert().failure().stderr(
        predicate::str::contains("Unknown command: g-e")
            .or(predicate::str::contains("File not found: g-e")),
    );
}

#[test]
fn test_cli_typo_suggestion() {
    Command::new(amber_bin()).arg("buid").assert().failure().stderr(
        predicate::str::contains("Unknown command: buid")
            .and(predicate::str::contains("Did you mean 'build'?")),
    );

    // Try the same mistakes with every command
    use clap::CommandFactory;
    let cli = crate::Cli::command();
    let commands: Vec<_> = cli.get_subcommands().map(|command| command.get_name()).collect();
    for command in &commands {
        let (start, last) = command.split_at(command.len() - 1);
        let (beginning, previous) = start.split_at(start.len() - 1);
        for typo in [
            start.to_string(),
            format!("{command}{last}"),
            format!("{beginning}{last}{previous}"),
        ] {
            assert_eq!(crate::find_similar_command(&typo, &commands), Some(*command), "{typo}");
        }
    }

    // Names of scripts are not commands
    for script in ["script.ab", "main", "ab"] {
        Command::new(amber_bin())
            .arg(script)
            .assert()
            .failure()
            .stderr(predicate::str::contains("Did you mean").not());
    }
}

#[test]
fn test_cli_script_with_subcommand() {
    let script = "src/tests/validity/hello_world.ab";
    Command::new(amber_bin())
        .args([script, "eval", "echo(\"from eval\")"])
        .assert()
        .failure()
        .stdout("")
        .stderr(
            predicate::str::contains(format!("Cannot use the script '{script}' and the command 'eval' together"))
                .and(predicate::str::contains(format!("amber run {script} eval"))),
        );
    // An option before the script can have the name of a command as its value
    Command::new(amber_bin())
        .args(["--no-proc", "run", "it's my script.ab", "eval", "echo(1)"])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("and the command 'eval' together")
                .and(predicate::str::contains(r"amber run 'it'\''s my script.ab' eval")),
        );
    // Other arguments still belong to the script
    Command::new(amber_bin()).args([script, "other"]).assert().success();
}

#[test]
fn test_cli_file_starting_with_dash() {
    let mut cmd = Command::new(amber_bin());

    let temp_file = NamedTempFile::new().expect("Failed to create temp file");
    let amber_code = r#"
        main {
            echo("Hello from dash file")
        }
        "#;

    std::fs::write(temp_file.path(), amber_code).expect("Failed to write test file");

    let output = cmd.arg(temp_file.path()).assert().success();
    let _ = temp_file.close();

    output.stderr(predicate::str::contains("Hello from dash file").not());
}
#[test]
fn test_cli_no_arguments_shows_help() {
    let mut cmd = Command::new(amber_bin());
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("Usage: amber"));
}

#[test]
fn test_cli_stdin_execution() {
    let mut cmd = Command::new(amber_bin());

    let amber_code = r#"
        main {
            echo("Hello from stdin")
        }
        "#;

    cmd.arg("-")
        .write_stdin(amber_code)
        .assert()
        .success()
        .stdout(predicate::str::contains("Hello from stdin"));
}

#[test]
fn test_cli_unknown_option_rejected() {
    let mut cmd = Command::new(amber_bin());
    cmd.arg("--unknown-option")
        .assert()
        .failure()
        .stderr(predicate::str::contains("unknown"));
}

#[test]
fn test_cli_target_build_zsh_shebang() {
    let mut cmd = Command::new(amber_bin());
    cmd.args([
        "build",
        "src/tests/validity/hello_world.ab",
        "-",
        "--target",
        "zsh",
    ])
    .assert()
    .success()
    .stdout(predicate::str::starts_with("#!/usr/bin/env zsh"));
}

#[test]
fn test_cli_top_level_target_build_zsh_shebang() {
    let mut cmd = Command::new(amber_bin());
    cmd.args([
        "--target",
        "zsh",
        "build",
        "src/tests/validity/hello_world.ab",
        "-",
    ])
    .assert()
    .success()
    .stdout(predicate::str::starts_with("#!/usr/bin/env zsh"));
}

#[test]
fn test_cli_subcommand_target_overrides_top_level_target() {
    let mut cmd = Command::new(amber_bin());
    cmd.args([
        "--target",
        "bash",
        "build",
        "src/tests/validity/hello_world.ab",
        "-",
        "--target",
        "zsh",
    ])
    .assert()
    .success()
    .stdout(predicate::str::starts_with("#!/usr/bin/env zsh"));
}

#[test]
fn test_cli_target_build_ksh_shebang() {
    let mut cmd = Command::new(amber_bin());
    cmd.args([
        "build",
        "src/tests/validity/hello_world.ab",
        "-",
        "--target",
        "ksh",
    ])
    .assert()
    .success()
    .stdout(predicate::str::starts_with("#!/usr/bin/env ksh"));
}

#[test]
fn test_cli_target_invalid_value() {
    let mut cmd = Command::new(amber_bin());
    cmd.args([
        "build",
        "src/tests/validity/hello_world.ab",
        "-",
        "--target",
        "fish",
    ])
    .assert()
    .failure()
    .stderr(predicate::str::contains(
        "invalid value 'fish' for '--target <TARGET>'",
    ));
}

#[test]
fn test_cli_unreadable_script() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("script.ab");
    std::fs::write(&file, [0xff, 0xfe]).expect("Failed to write the script");
    for command in ["run", "build", "check", "docs", "test"] {
        Command::new(amber_bin())
            .arg(command)
            .arg(&file)
            .assert()
            .failure()
            .stderr(predicate::str::contains("stream did not contain valid UTF-8"));
    }
}

#[test]
fn test_cli_missing_script() {
    for command in ["run", "docs", "test"] {
        Command::new(amber_bin())
            .args([command, "missing_script.ab"])
            .assert()
            .failure()
            .stderr(predicate::str::contains("Could not read 'missing_script.ab': No such file or directory"));
    }
}

#[test]
fn test_cli_errors_name_the_file() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("binary.ab");
    std::fs::write(&file, b"\xff").expect("Failed to write a file");
    for path in [dir.path(), file.as_path()] {
        for command in ["run", "check", "docs"] {
            Command::new(amber_bin())
                .arg(command)
                .arg(path)
                .assert()
                .failure()
                .stderr(predicate::str::contains(format!("Could not read '{}': ", path.display())));
        }
    }
    Command::new(amber_bin())
        .args(["run", "-"])
        .write_stdin(vec![0xff])
        .assert()
        .failure()
        .stderr(predicate::str::contains("Could not read the standard input: "));
    Command::new(amber_bin())
        .args(["build", "src/tests/validity/hello_world.ab"])
        .arg(dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains(format!("Could not write '{}': ", dir.path().display())));
}

#[test]
fn test_cli_docs_of_standard_input() {
    let dir = TempDir::new().expect("Failed to create a directory");
    std::fs::write(dir.path().join("other.ab"), "/// From a file\npub fun other(): Null {}\n")
        .expect("Failed to write a script");
    let code = "import * from \"./other.ab\"\n/// From the input\npub fun first(): Null {}\n";
    let docs = |args: &[&str]| {
        Command::new(std::path::absolute(amber_bin()).expect("Failed to locate amber binary"))
            .current_dir(dir.path())
            .args(args)
            .write_stdin(code)
            .assert()
            .success()
    };
    docs(&["docs", "-", "-"])
        .stdout(predicate::str::contains("From the input").and(predicate::str::contains("From a file")));
    docs(&["docs", "-"]);
    let text = std::fs::read_to_string(dir.path().join("docs/STDIN.md")).expect("Failed to read the docs");
    assert!(text.contains("From the input"), "{text}");
    assert!(dir.path().join("docs/other.md").is_file());

    // Importing a file that collides with `STDIN.md` fails when writing to a directory
    std::fs::write(dir.path().join("STDIN.ab"), "/// From another file\npub fun another(): Null {}\n")
        .expect("Failed to write a script");
    Command::new(std::path::absolute(amber_bin()).expect("Failed to locate amber binary"))
        .current_dir(dir.path())
        .args(["docs", "-"])
        .write_stdin("import * from \"./STDIN.ab\"\n/// From the input\npub fun first(): Null {}\n")
        .assert()
        .failure()
        .stderr(predicate::str::contains("Cannot generate docs for standard input"));
}

#[test]
fn test_cli_build_into_missing_directory() {
    let dir = TempDir::new().expect("Failed to create a directory");
    Command::new(amber_bin())
        .args(["build", "-"])
        .arg(dir.path().join("missing/script.sh"))
        .write_stdin("echo(1)")
        .assert()
        .failure()
        .stderr(predicate::str::contains("No such file or directory"));
}

#[test]
fn test_cli_docs_of_invalid_script() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("script.ab");
    std::fs::write(&file, "let let = 1").expect("Failed to write the script");
    Command::new(amber_bin())
        .arg("docs")
        .arg(&file)
        .arg("-")
        .assert()
        .failure()
        .stderr(predicate::str::contains("Identifier 'let' is a reserved keyword"));
}

/// Creates a directory with an executable that replaces a program
#[cfg(unix)]
fn fake_program(name: &str, script: &str) -> TempDir {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new().expect("Failed to create a directory");
    let path = dir.path().join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect("Failed to write the program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .expect("Failed to make the program executable");
    dir
}

#[cfg(unix)]
fn path_with(dir: &TempDir) -> String {
    format!("{}:{}", dir.path().display(), std::env::var("PATH").unwrap_or_default())
}

#[cfg(unix)]
#[test]
fn test_cli_failed_postprocessor() {
    let program = fake_program("bshchk", "cat > /dev/null\necho 'broken program' >&2\nexit 1");
    Command::new(amber_bin())
        .env("PATH", path_with(&program))
        .args(["build", "src/tests/validity/hello_world.ab", "-"])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("Postprocessor 'bshchk' failed")
                .and(predicate::str::contains("broken program")),
        );
}

#[cfg(unix)]
#[test]
fn test_cli_docker_strategy() {
    let program = fake_program("docker", "printf '%s ' \"$1\" \"$2\" \"$3\" \"$4\" \"$5\"");
    // `docker exec` gets `-i` once, so scripts can read the input
    for args in ["exec box bash", "exec -i box bash"] {
        Command::new(amber_bin())
            .env("PATH", path_with(&program))
            .env("AMBER_TEST_STRATEGY", "docker")
            .env("AMBER_TEST_ARGS", args)
            .args(["eval", "echo(1)"])
            .assert()
            .success()
            .stdout(predicate::str::contains("exec -i box bash -c"));
    }
}

#[test]
fn test_cli_no_shell_in_path() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("tests.ab");
    std::fs::write(&file, "test \"first\" {\n    echo(1)\n}\n").expect("Failed to write the tests");
    let amber = || {
        let mut command = Command::new(amber_bin());
        command.env_remove("AMBER_TEST_STRATEGY").env_remove("AMBER_SHELL").env("PATH", dir.path());
        command
    };
    amber()
        .args(["eval", "echo(1)"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("Failed to find shell"));
    amber()
        .arg("test")
        .arg(&file)
        .assert()
        .failure()
        .stdout(predicate::str::contains("Failed to find shell command"));
}

#[test]
fn test_cli_missing_shell() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("tests.ab");
    std::fs::write(&file, "test \"first\" {\n    echo(1)\n}\n").expect("Failed to write the tests");
    let amber = || {
        let mut command = Command::new(amber_bin());
        command.env_remove("AMBER_TEST_STRATEGY").env("AMBER_SHELL", "/missing/shell");
        command
    };
    for args in [["eval", "echo(1)"], ["run", "src/tests/validity/hello_world.ab"]] {
        amber()
            .args(args)
            .assert()
            .failure()
            .stderr(predicate::str::contains("Could not run the shell '/missing/shell': "));
    }
    amber()
        .arg("test")
        .arg(&file)
        .assert()
        .failure()
        .stdout(predicate::str::contains("Error executing shell"));
}

// Windows always runs `bash.exe`
#[cfg(not(windows))]
#[test]
fn test_cli_missing_target_shell() {
    let dir = TempDir::new().expect("Failed to create a directory");
    for shell in ["zsh", "ksh"] {
        Command::new(amber_bin())
            .env_remove("AMBER_TEST_STRATEGY")
            .env_remove("AMBER_SHELL")
            .env("PATH", dir.path())
            .args(["run", "--target", shell, "src/tests/validity/hello_world.ab"])
            .assert()
            .failure()
            .stderr(predicate::str::contains(format!("Could not run the shell '{shell}'")));
    }
}

#[cfg(unix)]
#[test]
fn test_cli_exit_code_of_killed_script() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("script.ab");
    for (code, expected) in [("trust $ kill -9 \\$\\$ $", 137), ("trust $ kill -15 \\$\\$ $", 143), ("exit(42)", 42)] {
        std::fs::write(&file, code).expect("Failed to write the script");
        Command::new(amber_bin()).args(["run", "--no-proc", "*"]).arg(&file).assert().code(expected);
        Command::new(amber_bin()).args(["eval", code]).assert().code(expected);
        for shell in ["bash", "zsh", "ksh"] {
            if std::process::Command::new(shell).args(["-c", ":"]).output().is_err() {
                continue;
            }
            let amber = || {
                let mut command = Command::new(amber_bin());
                command.env_remove("AMBER_TEST_STRATEGY").env_remove("AMBER_SHELL");
                command
            };
            amber().args(["run", "--no-proc", "*", "--target", shell]).arg(&file).assert().code(expected);
            amber().args(["eval", "--target", shell, code]).assert().code(expected);
        }
    }
}

#[test]
fn test_cli_target_alias_bash_maps_to_bash_shebang() {
    let mut cmd = Command::new(amber_bin());
    cmd.args([
        "build",
        "src/tests/validity/hello_world.ab",
        "-",
        "--target",
        "bash",
    ])
    .assert()
    .success()
    .stdout(predicate::str::starts_with("#!/usr/bin/env bash"));
}

#[test]
fn test_cli_bash_32_variable_ref_runtime() {
    let mut cmd = Command::new(amber_bin());
    cmd.env("AMBER_SHELL", "/bin/bash")
        .args([
            "src/tests/validity/variable_ref_set_number.ab",
            "--target",
            "bash-3.2",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("42\n42"));
}

#[test]
fn test_cli_bash_32_array_ref_runtime() {
    let mut cmd = Command::new(amber_bin());
    cmd.env("AMBER_SHELL", "/bin/bash")
        .args([
            "src/tests/validity/array_assign_by_ref.ab",
            "--target",
            "bash-3.2",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("1 2 42 4 5\n1 2 42 4 5"));
}

#[test]
fn test_cli_bash_32_swap_ref_runtime() {
    let mut cmd = Command::new(amber_bin());
    cmd.env("AMBER_SHELL", "/bin/bash")
        .args([
            "src/tests/validity/function_ref_swap.ab",
            "--target",
            "bash-3.2",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("24\n12"));
}

#[test]
fn test_cli_bash_32_nested_ref_runtime() {
    let mut cmd = Command::new(amber_bin());
    cmd.env("AMBER_SHELL", "/bin/bash")
        .args([
            "src/tests/validity/variable_ref_nested.ab",
            "--target",
            "bash-3.2",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("John\n1\n2\n3"));
}

/// Runs amber with a shell that reports the given Bash version and prints the code it is given.
#[cfg(not(windows))]
fn code_executed_by_bash(version: &str, args: &[&str]) -> String {
    let output = Command::new(amber_bin())
        .env("AMBER_SHELL", "src/tests/utils/fake_bash")
        .env("FAKE_BASH_VERSION", version)
        .env_remove("AMBER_TEST_TARGET")
        .env_remove("AMBER_TEST_STRATEGY")
        .args(args)
        .output()
        .expect("Failed to run amber");
    String::from_utf8(output.stdout).unwrap()
}

#[cfg(not(windows))]
#[test]
fn test_cli_execution_targets_the_installed_bash_version() {
    let file = "src/tests/validity/variable_ref_set_number.ab";
    let eval_code = "fun set(ref a) { a = 1 }\nlet b = 0\nset(b)";
    for args in [vec![file], vec!["run", file], vec!["eval", eval_code]] {
        let code = code_executed_by_bash("3 2", &args);
        assert!(code.contains("eval ") && !code.contains("local -n"), "{args:?}: {code}");
        let code = code_executed_by_bash("5 3", &args);
        assert!(code.contains("local -n"), "{args:?}: {code}");
    }
}

#[cfg(not(windows))]
#[test]
fn test_cli_execution_keeps_an_explicit_target() {
    let file = "src/tests/validity/variable_ref_set_number.ab";
    let code = code_executed_by_bash("3 2", &["run", "--target", "bash-4.3", file]);
    assert!(code.contains("local -n"), "{code}");
}

#[test]
fn test_cli_build_dir_no_output() {
    let tmp_dir = TempDir::new().expect("Failed to create temp dir");

    let variable_path = tmp_dir.path().join("variable.ab");
    copy(Path::new("src/tests/validity/variable.ab"), &variable_path).unwrap();
    let while_loop_path = tmp_dir.path().join("while_loop.ab");
    copy(Path::new("src/tests/validity/while_loop.ab"), &while_loop_path).unwrap();

    let mut cmd = Command::new(amber_bin());
    cmd.env("AMBER_SHELL", "/bin/bash")
        .args([
            "build",
            tmp_dir.path().to_str().unwrap(),
        ])
        .assert()
        .success();

    assert!(variable_path.with_extension("sh").is_file());
    assert!(while_loop_path.with_extension("sh").is_file());

    let _ = tmp_dir.close();
}

#[test]
fn test_cli_build_dir_with_output_dir() {
    let tmp_dir = TempDir::new().expect("Failed to create temp dir");

    let mut cmd = Command::new(amber_bin());
    cmd.env("AMBER_SHELL", "/bin/bash")
        .args([
            "build",
            "src/tests/validity/test_files",
            tmp_dir.path().to_str().unwrap()
        ])
        .assert()
        .success();

    assert!(tmp_dir.path().join(Path::new("str/trim.sh")).is_file());
    assert!(tmp_dir.path().join(Path::new("import_mutable_attribute_source.sh")).is_file());
    assert!(tmp_dir.path().join(Path::new("import_public_variable_source.sh")).is_file());
    assert!(tmp_dir.path().join(Path::new("is_even.sh")).is_file());

    let _ = tmp_dir.close();
}

#[test]
fn test_cli_build_dir_invalid_output() {
    let mut cmd = Command::new(amber_bin());
    cmd.env("AMBER_SHELL", "/bin/bash")
        .args([
            "build",
            "src/tests/validity/no_output",
            "src/tests/validity/text.ab"
        ])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("ERROR").and(predicate::str::contains(
            "Output 'src/tests/validity/text.ab' is not a directory",
        )));
}

#[test]
fn test_cli_build_dir_missing_output() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let output = dir.path().join("missing");
    Command::new(amber_bin())
        .args(["build", "src/tests/validity/no_output"])
        .arg(&output)
        .assert()
        .failure()
        .stderr(predicate::str::contains(format!(
            "Output directory '{}' does not exist (create it first)",
            output.display()
        )));
}

#[test]
fn test_cli_build_dir_without_amber_files() {
    let dir = TempDir::new().expect("Failed to create a directory");
    std::fs::write(dir.path().join("script.amber"), "echo(1)").expect("Failed to write a file");
    Command::new(amber_bin())
        .arg("build")
        .arg(dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains(format!("No Amber files found in '{}'", dir.path().display())));
}

#[test]
fn test_cli_build_invalid_input() {
    let mut cmd = Command::new(amber_bin());
    cmd.env("AMBER_SHELL", "/bin/bash")
        .args(["build", "DO_NOT_EXIST"])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("Input 'DO_NOT_EXIST' does not exist"));
}

#[test]
fn test_cli_build_minified() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("script.ab");
    std::fs::write(&file, "// A note\necho(1)\n").expect("Failed to write the script");
    let build = |args: &[&str]| Command::new(amber_bin()).arg("build").args(args).arg(&file).arg("-").assert().success();
    build(&[]).stdout(predicate::str::contains("# A note"));
    build(&["--minify"]).stdout(predicate::str::contains("# A note").not());
}

#[test]
fn test_cli_build_stdin_not_text() {
    Command::new(amber_bin())
        .args(["build", "-", "-"])
        .write_stdin(vec![0xff])
        .assert()
        .failure()
        .stderr(predicate::str::contains("valid UTF-8"));
}

#[cfg(target_os = "linux")]
#[test]
fn test_cli_import_from_home_folder_with_unsupported_name() {
    use std::os::unix::ffi::OsStrExt;
    Command::new(amber_bin())
        .env("HOME", std::ffi::OsStr::from_bytes(b"/tmp/\xff"))
        .args(["eval", "import * from \"~/script.ab\""])
        .assert()
        .failure()
        .stderr(predicate::str::contains("Path is not valid UTF-8"));
}

#[test]
fn test_cli_build_stdin() {
    let amber_code = r#"
        main {
            echo("Hello from stdin")
        }
        "#;

    let mut cmd = Command::new(amber_bin());
    cmd.env("AMBER_SHELL", "/bin/bash")
        .args(["build", "-"])
        .write_stdin(amber_code)
        .assert()
        .success()
        .stdout(predicate::str::contains("Hello from stdin"));
}

#[test]
fn test_cli_check() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("script.ab");
    // The code is only checked, not executed
    std::fs::write(&file, "echo(\"Hello\")\n").expect("Failed to write the script");
    Command::new(amber_bin()).arg("check").arg(&file).assert().success().stdout("");

    std::fs::write(&file, "echo(missing)\n").expect("Failed to write the script");
    Command::new(amber_bin())
        .arg("check")
        .arg(&file)
        .assert()
        .failure()
        .stderr(predicate::str::contains("Variable 'missing' does not exist"));
}

#[test]
fn test_cli_check_unclosed_text_names_the_file() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let imported = dir.path().join("imported.ab");
    std::fs::write(&imported, "echo(\"a\n").expect("Failed to write a script");
    let main = dir.path().join("main.ab");
    std::fs::write(&main, "import * from \"./imported.ab\"\n").expect("Failed to write a script");

    for script in [&imported, &main] {
        Command::new(amber_bin())
            .arg("check")
            .arg(script)
            .assert()
            .failure()
            .stderr(
                predicate::str::contains("Unclosed string literal")
                    .and(predicate::str::contains("imported.ab:1:6")),
            );
    }
}

#[test]
fn test_cli_check_missing_file() {
    Command::new(amber_bin())
        .args(["check", "missing_script.ab"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("No such file or directory"));
}

#[test]
fn test_cli_docs() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("library.ab");
    std::fs::write(&file, "/// Says hello\npub fun hello(): Null {\n    echo(\"Hello\")\n}\n")
        .expect("Failed to write the library");
    Command::new(amber_bin())
        .arg("docs")
        .arg(&file)
        .arg("-")
        .assert()
        .success()
        .stdout(predicate::str::contains("Says hello").and(predicate::str::contains("fun hello()")));
}

#[test]
fn test_cli_docs_of_several_files() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let library = dir.path().join("library");
    std::fs::create_dir(&library).expect("Failed to create a directory");
    std::fs::write(dir.path().join("outside.ab"), "/// Out of the directory\npub fun outside(): Null {}\n")
        .expect("Failed to write a script");
    std::fs::write(library.join("other.ab"), "/// Next to the script\npub fun other(): Null {}\n")
        .expect("Failed to write a script");
    let main = library.join("main.ab");
    std::fs::write(
        &main,
        "// A comment\nimport { math_abs } from \"std/math\"\nimport { outside } from \"../outside.ab\"\n\
         import { other } from \"./other.ab\"\n/// The main function\npub fun start(): Null {}\n\
         const a = 1\necho(a + 1)\nlen([a])\n",
    )
    .expect("Failed to write a script");

    Command::new(amber_bin()).arg("docs").arg(&main).assert().success();
    let docs = library.join("docs");
    let text = std::fs::read_to_string(docs.join("main.md")).expect("Failed to read the docs");
    assert!(text.contains("The main function"), "{text}");
    let text = std::fs::read_to_string(docs.join("other.md")).expect("Failed to read the docs");
    assert!(text.contains("Next to the script"), "{text}");
    // Neither the standard library nor the files outside of the directory
    let count = std::fs::read_dir(&docs).expect("Failed to list the docs").count();
    assert_eq!(count, 2);

    // A file is in the place of the output directory
    Command::new(amber_bin())
        .arg("docs")
        .arg(&main)
        .arg("other.ab")
        .assert()
        .failure()
        .stderr(predicate::str::contains("Couldn't create directory"));
}

#[test]
fn test_cli_completion() {
    Command::new(amber_bin())
        .arg("completion")
        .assert()
        .success()
        .stdout(predicate::str::contains("complete -F _amber").and(predicate::str::contains("grammar-ebnf")));
}

#[test]
fn test_cli_grammar_ebnf() {
    let dir = TempDir::new().expect("Failed to create a directory");
    Command::new(std::path::absolute(amber_bin()).expect("Failed to locate amber binary"))
        .current_dir(dir.path())
        .arg("grammar-ebnf")
        .assert()
        .success();
    let grammar = std::fs::read_to_string(dir.path().join("grammar.ebnf"))
        .expect("Failed to read the grammar");
    assert_eq!(grammar, crate::utils::grammar_ebnf::generate_grammar_ebnf());
}

#[test]
fn test_cli_test() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("tests.ab");
    std::fs::write(&file, "test \"passes\" {\n    echo(\"Hello\")\n}\n").expect("Failed to write the tests");
    let test = || {
        let mut command = Command::new(amber_bin());
        command.arg("test").arg(&file).assert()
    };
    test().success().stdout(predicate::str::contains("1 tests passed"));

    std::fs::write(&file, "test \"fails\" {\n    fail 3\n}\n").expect("Failed to write the tests");
    test().failure();
}

#[test]
fn test_cli_test_of_invalid_files() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("tests.ab");
    std::fs::write(&file, "test \"first\" {\n    missing()\n}\n").expect("Failed to write the tests");
    Command::new(amber_bin())
        .arg("test")
        .arg(&file)
        .assert()
        .failure()
        .stdout(predicate::str::contains("Function 'missing' does not exist"));

    std::fs::write(&file, b"\xff").expect("Failed to write the tests");
    Command::new(amber_bin())
        .arg("test")
        .arg(dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains(format!("Could not read '{}': ", file.display())));
}

#[cfg(unix)]
#[test]
fn test_cli_test_directory_that_contains_itself() {
    let dir = TempDir::new().expect("Failed to create a directory");
    std::os::unix::fs::symlink(dir.path(), dir.path().join("again")).expect("Failed to create a link");
    Command::new(amber_bin())
        .arg("test")
        .arg(dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("File system loop found"));
}

#[test]
fn test_cli_unknown_dashed_input() {
    Command::new(amber_bin())
        .args(["--", "-missing"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("Unknown command or invalid option: -missing"));
}

#[test]
fn test_cli_eval() {
    let mut cmd = Command::new(amber_bin());
    cmd.args([
        "eval",
        r#"echo("Hello world")"#,
    ])
    .assert()
    .success()
    .stdout(predicate::str::starts_with("Hello world"));
}

/// Builds a script with the environment variable and prints the result to the standard output
fn build_with_env(name: &str, value: &str) -> assert_cmd::assert::Assert {
    Command::new(amber_bin())
        .env(name, value)
        .args(["build", "-", "-"])
        .write_stdin("const unused = 1\necho(\"Hello\")\n")
        .assert()
}

#[test]
fn test_cli_header_and_footer_variables() {
    let dir = TempDir::new().expect("Failed to create a directory");
    let file = dir.path().join("template.sh");
    std::fs::write(&file, "# Made for {{ shell }}\n").expect("Failed to write the template");
    let path = file.to_string_lossy();
    build_with_env("AMBER_HEADER", &path).success().stdout(predicate::str::starts_with("# Made for "));
    build_with_env("AMBER_FOOTER", &path).success().stdout(predicate::str::contains("# Made for "));
}

#[test]
fn test_cli_missing_header_and_footer() {
    for (name, kind) in [("AMBER_HEADER", "header"), ("AMBER_FOOTER", "footer")] {
        build_with_env(name, "missing_template.sh")
            .failure()
            .stderr(predicate::str::contains(format!(
                "Couldn't read the dynamic {kind} file from path 'missing_template.sh'"
            )));
    }
}

#[test]
fn test_cli_no_optimize_variable() {
    build_with_env("AMBER_NO_OPTIMIZE", "0").success().stdout(predicate::str::contains("unused").not());
    build_with_env("AMBER_NO_OPTIMIZE", "1").success().stdout(predicate::str::contains("unused"));
}

#[test]
fn test_cli_debug_time_variable() {
    build_with_env("AMBER_DEBUG_TIME", "true")
        .success()
        .stdout(predicate::str::contains("Translate").and(predicate::str::contains("ms\t")));
}

#[test]
fn test_cli_debug_parser_variable() {
    build_with_env("AMBER_DEBUG_PARSER", "1").success().stdout(predicate::str::contains("Block"));
}

#[test]
fn test_cli_param_injection() {
    let temp_file = NamedTempFile::new().expect("Failed to create temp file");
    let amber_code = r#"
        main (args) {
            echo(args[1])
        }
        "#;

    std::fs::write(temp_file.path(), amber_code).expect("Failed to write test file");

    let mut cmd = Command::new(amber_bin());
    cmd.args([
        "run",
        temp_file.path().to_str().unwrap(),
        "$HOME"
    ])
    .assert()
    .success()
    .stdout(predicate::str::starts_with("$HOME"));

    let _ = temp_file.close();
}

#[test]
fn test_cli_shebang() {
    let mut cmd = Command::new(amber_bin());
    let output = cmd
        .args([
            "build",
            "src/tests/validity/hello_world.ab",
            "-",
            "--shebang",
            "#!/usr/bin/env nu",
        ])
        .output()
        .expect("Failed to execute command");

    let stdout_str = String::from_utf8(output.stdout).expect("Stdout was not UTF-8");

    let first_line = stdout_str.lines().next().expect("Output was empty");

    assert_eq!(first_line, "#!/usr/bin/env nu");

    let lines = stdout_str.lines();

    let shebang_count = lines.filter(|line| line.starts_with("#!")).count();
    assert_eq!(
        shebang_count, 1,
        "Expected only one shebang line in generated header. Got {}",
        shebang_count
    );
}

#[test]
fn test_cli_shebang_no_value() {
    let mut cmd = Command::new(amber_bin());
    cmd.args(["build", "src/tests/validity/hello_world.ab", "--shebang"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "a value is required for '--shebang <SHEBANG>",
        ));
}

#[test]
fn test_cli_shebang_empty_string() {
    let mut cmd = Command::new(amber_bin());
    let output = cmd
        .args([
            "build",
            "src/tests/validity/hello_world.ab",
            "-",
            "--shebang",
            "",
        ])
        .output()
        .expect("Failed to execute command");

    let stdout_str = String::from_utf8(output.stdout).expect("Stdout was not UTF-8");

    let first_line = stdout_str.lines().next().expect("Output was empty");

  assert!(first_line.starts_with("#!/usr/bin/env"));
}

// Imports starting with `~/` read the module from the HOME folder
#[test]
fn test_cli_import_from_home_folder() {
    let home = TempDir::new().expect("Failed to create home folder");
    let helpers = home.path().join("~");
    std::fs::create_dir_all(&helpers).expect("Failed to create helpers folder");
    std::fs::write(
        helpers.join("math.ab"),
        "pub fun sum(a: Int, b: Int): Int {\n    return a + b\n}\n",
    )
    .expect("Failed to write module");

    let project = TempDir::new().expect("Failed to create project folder");
    let main = project.path().join("main.ab");
    std::fs::write(
        &main,
        "import { sum } from \"~/~/math.ab\"\n\nmain {\n    echo(sum(2, 3))\n}\n",
    )
    .expect("Failed to write main file");

    Command::new(amber_bin())
        .env("HOME", home.path())
        .arg("run")
        .arg(&main)
        .assert()
        .success()
        .stdout(predicate::str::contains("5"));

    for home_value in [None, Some("")] {
        let mut cmd = Command::new(amber_bin());
        if let Some(value) = home_value {
            cmd.env("HOME", value);
        } else {
            cmd.env_remove("HOME");
        }
        cmd.arg("run")
            .arg(&main)
            .assert()
            .failure()
            .stderr(predicate::str::contains("Could not resolve path"))
            .stderr(predicate::str::contains("The HOME environment variable is not set or is empty"));
    }

    // A relative HOME would find the real module in the working directory.
    Command::new(std::path::absolute(amber_bin()).expect("Failed to locate amber binary"))
        .current_dir(home.path())
        .env("HOME", ".")
        .arg("run")
        .arg(&main)
        .assert()
        .failure()
        .stderr(predicate::str::contains("Could not resolve path"))
        .stderr(predicate::str::contains("The HOME environment variable must be an absolute path"));
}

#[test]
fn test_cli_debug_prints_commands() {
    let script = NamedTempFile::with_suffix(".ab").expect("Failed to create a script");
    std::fs::write(script.path(), "main(args) {\n    echo(\"Hello {args[1]}\")\n}\n")
        .expect("Failed to write the script");
    let path = script.path().to_str().unwrap();

    for args in [vec!["run", "--debug", path, "Ada"], vec!["--debug", "run", path, "Ada"], vec!["--debug", path, "Ada"]] {
        Command::new(amber_bin())
            .args(args)
            .assert()
            .success()
            .stdout("Hello Ada\n")
            .stderr(predicate::str::contains("'Hello Ada'"));
    }
    Command::new(amber_bin())
        .args(["run", path, "Ada"])
        .assert()
        .success()
        .stderr("");

    let build = |debug: &[&str]| {
        let output = Command::new(amber_bin())
            .args(["build", path, "-"])
            .args(debug)
            .output()
            .expect("Failed to build the script");
        String::from_utf8(output.stdout).expect("Stdout was not UTF-8")
    };
    assert!(build(&["--debug"]).contains("\nset -x\n"));
    assert!(!build(&[]).contains("set -x"));
    Command::new(amber_bin())
        .args(["--debug", "build", path, "-"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\nset -x\n"));
}

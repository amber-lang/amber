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

fn amber_bin() -> String {
    static BUILD_AMBER_BIN: OnceLock<()> = OnceLock::new();

    BUILD_AMBER_BIN.get_or_init(|| {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
        let status = std::process::Command::new(cargo)
            .args(["build", "--quiet", "--bin", "amber"])
            .status()
            .expect("Failed to build amber binary for CLI tests");
        assert!(
            status.success(),
            "Failed to build amber binary for CLI tests"
        );
    });

    std::env::var("CARGO_BIN_EXE_AMBER").unwrap_or_else(|_| "target/debug/amber".to_string())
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
    let mut cmd = Command::new(amber_bin());
    cmd.arg("buid").assert().failure().stderr(
        predicate::str::contains("Unknown command: buid")
            .and(predicate::str::contains("Did you mean 'build'?")),
    );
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
        .stderr(predicate::str::contains("Output is not a directory"));
}

#[test]
fn test_cli_build_invalid_input() {
    let mut cmd = Command::new(amber_bin());
    cmd.env("AMBER_SHELL", "/bin/bash")
        .args(["build", "DO_NOT_EXIST"])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("Input does not exist"));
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

/// Runs the script with the argument and returns its output
fn run_script_with_arg(code: &str, arg: &str) -> String {
    let options = CompilerOptions::default();
    let compiler = AmberCompiler::new(code.to_string(), SourcePath::Stdin, options);
    let (_, code) = compiler.compile().expect("Failed to compile");
    let output = AmberCompiler::find_shell(None)
        .expect("Failed to find shell")
        .arg("-c")
        .arg(format!("set -- '{arg}'\n{code}"))
        .output()
        .expect("Failed to execute the script");
    assert!(output.status.success());
    String::from_utf8(output.stdout).expect("Stdout was not UTF-8")
}

#[test]
fn script_help_prints_top_doc_comment() {
    let code = r#"#!/usr/bin/env amber
// License

/// Greets a person. It's "simple", costs $0 and `needs` no \ tools.
///
/// Usage: greet.sh NAME
///   NAME  Name of the person

const greeting = "Hello"
echo("Before main")

main(args) {
    echo("{greeting} {args[1]}")
}
"#;
    assert_eq!(
        run_script_with_arg(code, "--help"),
        concat!(
            "Greets a person. It's \"simple\", costs $0 and `needs` no \\ tools.\n",
            "\n",
            "Usage: greet.sh NAME\n",
            "  NAME  Name of the person\n",
        )
    );
    assert_eq!(run_script_with_arg(code, "Ada"), "Before main\nHello Ada\n");
}

#[test]
fn script_help_keeps_own_help_of_script() {
    for check in ["args[1] == \"--help\"", "\"{args[1]} \" == \"--help \""] {
        let code = format!(
            "/// Description\n\nmain(args) {{\n    if {check} {{\n        echo(\"Own help\")\n    }}\n}}\n"
        );
        assert_eq!(run_script_with_arg(&code, "--help"), "Own help\n");
    }
    // A comment is not a check
    let code = "/// Description of --help\n\n// Prints --help\nmain(args) {\n    echo(args[1])\n}\n";
    assert_eq!(run_script_with_arg(code, "--help"), "Description of --help\n");
}

#[test]
fn script_help_keeps_own_help_of_imported_file() {
    let dir = tempfile::tempdir().expect("Failed to create a directory");
    let args = dir.path().join("args.ab");
    let code = format!(
        "/// Description\n\nimport {{ handle_args }} from \"{}\"\nimport {{ lowercase }} from \"std/text\"\n\nmain(args) {{\n    handle_args(lowercase(args[1]))\n}}\n",
        args.display()
    );
    let write = |line: &str| {
        std::fs::write(&args, format!("pub fun handle_args(arg: Text): Null {{\n    {line}\n}}\n"))
            .expect("Failed to write the imported file");
    };
    write("if arg == \"--help\": echo(\"Own help\")");
    assert_eq!(run_script_with_arg(&code, "--help"), "Own help\n");
    write("// Does not handle --help\n    echo(arg)");
    assert_eq!(run_script_with_arg(&code, "--help"), "Description\n");
}

#[test]
fn script_help_needs_script_doc_comment() {
    let main = "main(args) {\n    echo(args[1])\n}\n";
    for top in [
        "",
        "// Regular comment\n\n",
        // Documents the function, not the script
        "/// Says hi\nfun hi() {\n    echo(\"hi\")\n}\n",
        "///\n\n",
        "echo(\"First\")\n\n/// Not at the top\n\n",
    ] {
        let output = run_script_with_arg(&format!("{top}{main}"), "--help");
        assert!(output.ends_with("--help\n"), "{top:?} printed {output:?}");
    }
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

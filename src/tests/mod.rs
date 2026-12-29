extern crate test_generator;
use crate::compiler::{AmberCompiler, CompilerOptions, SourcePath};
use heraclitus_compiler::prelude::Message;
use itertools::Itertools;
use pretty_assertions::assert_eq;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Output, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub mod cli;
pub mod compiling;
pub mod documentation;
mod erroring;
pub mod extra;
mod fragments;
mod functional;
pub mod main_helpers;
pub mod modules;
pub mod grammar_ebnf;
pub mod optimizing;
pub mod postprocessor;
mod runtime;
mod stdlib;
mod test_mode;
mod testing;
pub mod translating;
mod validity;
mod warning;
mod io;

pub mod utils;

#[macro_export]
macro_rules! unwrap_fragment {
    ($expr:expr, $kind:ident) => {{
        match $expr {
            FragmentKind::$kind(fragment) => fragment,
            _ => panic!("Expected FragmentKind::{}", stringify!($kind)),
        }
    }};
}

const SUCCEEDED: &str = "Succeeded";

pub enum TestOutcomeTarget {
    Success,
    Failure,
}

pub fn eval_amber(code: &str) -> Result<(String, ExitStatus), Message> {
    let options = CompilerOptions::default();
    let mut compiler = AmberCompiler::new(code.to_string(), SourcePath::Stdin, options);
    compiler.test_eval()
}

/// A script of a test that runs longer than this hangs
pub const SCRIPT_TIMEOUT: Duration = Duration::from_secs(60);

/// Runs a command and returns its output, or kills it after the timeout and returns `None`
pub fn output_with_timeout(command: &mut Command, timeout: Duration) -> Option<Output> {
    fn read(mut pipe: impl Read + Send + 'static) -> JoinHandle<Vec<u8>> {
        thread::spawn(move || {
            let mut bytes = vec![];
            pipe.read_to_end(&mut bytes).expect("Failed to read the output");
            bytes
        })
    }

    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Failed to run the shell");
    // The pipes are read at the same time, because the script waits when one of them is full
    let stdout = read(child.stdout.take().unwrap());
    let stderr = read(child.stderr.take().unwrap());
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("Failed to wait for the shell") {
            break status;
        }
        if start.elapsed() > timeout {
            child.kill().expect("Failed to kill the shell");
            child.wait().expect("Failed to wait for the shell");
            return None;
        }
        thread::sleep(Duration::from_millis(2));
    };
    Some(Output {
        status,
        stdout: stdout.join().unwrap(),
        stderr: stderr.join().unwrap(),
    })
}

/// Tests script output in case of success or failure
pub fn test_amber(code: &str, result: &str, target: TestOutcomeTarget) {
    let evaluated = eval_amber(code);
    match target {
        TestOutcomeTarget::Success => match evaluated {
            Ok((stdout, status)) => {
                assert_eq!(status.code(), Some(extract_exit_code(code)), "output:\n{stdout}");
                let stdout = stdout.trim_end_matches('\n');
                if stdout != SUCCEEDED {
                    let result = result.trim_end_matches('\n');
                    assert_eq!(stdout, result)
                }
            }
            Err(err) => {
                panic!("ERROR: {}", err.message.unwrap())
            }
        },
        TestOutcomeTarget::Failure => match evaluated {
            Ok((stdout, _)) => {
                panic!("Expected error, got: {stdout}")
            }
            Err(err) => {
                let message = err.message.expect("Error message expected");
                assert_eq!(message, result)
            }
        },
    }
}

#[test]
#[should_panic(expected = "output:\nSucceeded")]
fn success_needs_exit_code_zero() {
    test_amber("echo(\"Succeeded\")\nexit(1)", SUCCEEDED, TestOutcomeTarget::Success);
}

#[test]
fn hanging_script_is_killed() {
    let mut command = AmberCompiler::find_shell(None).expect("Failed to find a shell");
    let start = Instant::now();
    let output = output_with_timeout(command.args(["-c", "sleep 30"]), Duration::from_millis(200));
    assert!(output.is_none());
    assert!(start.elapsed() < Duration::from_secs(10));
}

pub fn compile_code<T: Into<String>>(code: T) -> String {
    let options = CompilerOptions::default();
    let compiler = AmberCompiler::new(code.into(), SourcePath::Stdin, options);
    let (_, code) = compiler.compile().unwrap();
    code
}

pub fn eval_bash<T: Into<String>>(code: T) -> (String, String) {
    let mut cmd = AmberCompiler::find_shell(None).expect("Failed to find shell");
    cmd.arg("-c");
    cmd.arg(code.into());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    let output = cmd.spawn().unwrap().wait_with_output().unwrap();

    (
        String::from_utf8(output.stdout).unwrap().trim_end().into(),
        String::from_utf8(output.stderr).unwrap().trim_end().into(),
    )
}

/// Extracts the exit code from a comment such as `// Exits with 1`. A script without it has to succeed
fn extract_exit_code(code: &str) -> i32 {
    code.lines()
        .find_map(|line| line.strip_prefix("// Exits with "))
        .map_or(0, |code| code.trim().parse().expect("The exit code is not a number"))
}

/// Extracts the output from the comment of Amber code
pub fn extract_output(code: impl Into<String>) -> String {
    code.into()
        .lines()
        .skip_while(|line| !line.starts_with("// Output"))
        .skip(1) // skip "// Output" itself
        .take_while(|line| !line.is_empty() && line.starts_with("//"))
        .map(|line| line.trim_start_matches("//").trim())
        .join("\n")
}

/// Extracts the expected output for `family` from `// Output [family]` blocks.
/// Returns None when the file declares no tagged blocks (plain `// Output` format).
/// Panics when tagged blocks are declared but none matches the current target.
pub fn extract_targeted_output(code: &str, family: &str) -> Option<String> {
    let lines: Vec<&str> = code.lines().collect();
    let mut tags: Vec<String> = Vec::new();
    let mut blocks: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        match output_tag(lines[i]) {
            Some(tag) => {
                let mut content: Vec<&str> = Vec::new();
                i += 1;
                while i < lines.len()
                    && lines[i].starts_with("//")
                    && output_tag(lines[i]).is_none()
                {
                    content.push(lines[i].trim_start_matches("//").trim());
                    i += 1;
                }
                tags.push(tag.clone());
                blocks.push((tag, content.join("\n")));
            }
            None => i += 1,
        }
    }
    if blocks.is_empty() {
        return None;
    }
    match blocks.into_iter().find(|(tag, _)| tag == family) {
        Some((_, content)) => Some(content),
        None => panic!(
            "per-target output declared for [{}] but no block for target '{family}'",
            tags.join(", ")
        ),
    }
}

fn output_tag(line: &str) -> Option<String> {
    let tag = line
        .strip_prefix("// Output [")?
        .strip_suffix("]")?
        .to_string();
    if tag.is_empty() {
        return None;
    }
    Some(tag)
}

/// Inner test logic for testing script output in case of success or failure
pub fn script_test(input: &str, target: TestOutcomeTarget) {
    let code =
        fs::read_to_string(input).unwrap_or_else(|_| panic!("Failed to open {input} test file"));
    // Per-target `// Output [target]` blocks take precedence over the plain
    // `// Output` block and the .output.txt fallback.
    let family = AmberCompiler::resolve_target_shell(None).family_name();
    let output = match extract_targeted_output(&code, family) {
        Some(targeted) => targeted,
        None => {
            let mut output = extract_output(&code);
            if output.is_empty() {
                let path = PathBuf::from(input.replace(".ab", ".output.txt"));
                output = if path.exists() {
                    fs::read_to_string(&path)
                        .unwrap_or_else(|_| panic!("Failed to open {} test file", path.display()))
                } else {
                    SUCCEEDED.to_string()
                };
            }
            output
        }
    };
    test_amber(&code, &output, target);
}

#[cfg(test)]
mod test {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn test_extract_output() {
        assert_eq!(
            extract_output(
                r#"
some header
// some comment
// Output
// expected
// output

theres more code
not output

// Output
// another output is invalid

        "#
            ),
            "expected\noutput"
        );
    }

    #[test]
    fn test_extract_targeted_output() {
        let code = "\nsome code\n// Output [bash]\n// 1\n// Output [zsh]\n// 0\n// Output [ksh]\n// 0\n\nmore code\n";
        assert_eq!(extract_targeted_output(code, "bash").as_deref(), Some("1"));
        assert_eq!(extract_targeted_output(code, "zsh").as_deref(), Some("0"));
        assert_eq!(extract_targeted_output(code, "ksh").as_deref(), Some("0"));
    }

    #[test]
    fn test_extract_targeted_output_empty_block() {
        let code = "// Output [bash]\n// 1\n// Output [zsh]\n// Output [ksh]\n";
        assert_eq!(extract_targeted_output(code, "bash").as_deref(), Some("1"));
        assert_eq!(extract_targeted_output(code, "zsh").as_deref(), Some(""));
        assert_eq!(extract_targeted_output(code, "ksh").as_deref(), Some(""));
    }

    #[test]
    fn test_extract_targeted_output_plain_format_returns_none() {
        let code = "// Output\n// plain output\n";
        assert_eq!(extract_targeted_output(code, "bash"), None);
    }

    #[test]
    #[should_panic(expected = "no block for target 'ksh'")]
    fn test_extract_targeted_output_missing_family_panics() {
        extract_targeted_output("// Output [bash]\n// 1\n", "ksh");
    }

    #[test]
    fn test_type_has_generic() {
        use crate::modules::types::Type;

        assert!(Type::Generic.has_generic());
        assert!(Type::array_of(Type::Generic).has_generic());
        assert!(Type::Union(vec![Type::Int, Type::Generic]).has_generic());
        assert!(!Type::Int.has_generic());
        assert!(!Type::array_of(Type::Int).has_generic());
        assert!(!Type::Union(vec![Type::Int, Type::Text]).has_generic());
    }

    #[test]
    fn test_export_variable_with_explicit_type_compiles() {
        for code in [
            "pub const arr = [Int]",
            "#[allow_public_mutable]\npub let arr = [Int]",
            "pub const arr = [1, 2]",
        ] {
            let compiler =
                AmberCompiler::new(code.to_string(), SourcePath::Stdin, CompilerOptions::default());
            assert!(
                compiler.compile().is_ok(),
                "expected code to compile:\n{code}"
            );
        }
    }

    #[test]
    fn test_export_variable_with_generic_type_errors() {
        for code in [
            "pub const arr = []",
            "#[allow_public_mutable]\npub let arr = []",
        ] {
            let compiler =
                AmberCompiler::new(code.to_string(), SourcePath::Stdin, CompilerOptions::default());
            let err = compiler
                .compile()
                .expect_err("expected generic export to fail");
            assert_eq!(
                err.message.as_deref(),
                Some("Cannot export variable 'arr' with an unknown type")
            );
        }
    }
}

use crate::compiler::{AmberCompiler, CompilerOptions, SourcePath};
use crate::utils::ShellType;
use std::process::Output;

fn compile_library(source: &str) -> String {
    let compiler = AmberCompiler::new(source.into(), SourcePath::Stdin, CompilerOptions::default());
    compiler.compile().expect("Failed to compile library").1
}

/// Write the compiled file in the runtime environment so sourcing also works in Docker.
fn run_library(before: &str, source: &str, calls: &str) -> Output {
    let library = compile_library(source);
    let script = format!(
        r#"
library=$(mktemp) || exit 1
trap 'rm -f "$library"' EXIT
cat > "$library" <<'AMBER_LIBRARY'
{library}
AMBER_LIBRARY
{before}
. "$library"
{calls}
"#
    );
    AmberCompiler::find_shell(None)
        .expect("Failed to find shell")
        .arg("-c")
        .arg(script)
        .output()
        .expect("Failed to execute the script")
}

fn call_shell_exports(source: &str, calls: &str) -> Output {
    run_library("", source, calls)
}

#[test]
fn sourcing_and_calling_exports_preserves_caller_options() {
    let source = r#"
export fun runtime(): Text { return "{shellname()} {shellversion()[0]}" }
"#;
    let output = run_library(
        "set -eu\nflags=$-\narr=(a b c)\nfirst_index=\"${arr[1]}\"",
        source,
        r#"
[ "$flags" = "$-" ] || exit 11
runtime >/dev/null
[ "$flags" = "$-" ] || exit 12
[ "$first_index" = "${arr[1]}" ] || exit 13
"#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
}

#[test]
fn errexit_respects_default_handlers_and_only_propagates_explicit_failure() {
    let source = r#"
fun helper(): Text {
    const s = $ false $ failed { return "fallback" }
    return s
}
fun failure(): Text? { fail 4 }
export fun handled(x: Text = helper()): Text { return x }
export fun trusted(x: Text = trust failure()): Text { return "[{x}]" }
export fun cmd_default(x: Text = trust $ false $): Text { return "[{x}]" }
let state = "old"
export fun reset(): Null { state = trust $ false $ }
export fun current(): Text { return "<{state}>" }
fun show_status(): Int { return status() }
fun run_exit(code: Int): Int {
    trust $ (exit {code}) $
    return status()
}
export fun status_for_callee(): Int {
    $ (exit 3) $ failed { return show_status() }
    return 0
}
export fun status_on_same_line(): Text {
    trust $ (exit 3) $
    return "{status()}-{status()}-{status() + status()}"
}
export fun multiple_status_calls(): Text {
    return "{run_exit(3)}-{run_exit(5)}-{status()}"
}
export fun failed_param_isolation(): Text {
    $ (exit 3) $ failed(code) {
        trust $ (exit 9) $
        return "{code}-{status()}"
    }
    return "0"
}
export fun explicit_failure(): Null? { fail 7 }
"#;
    let output = run_library(
        "set -eu",
        source,
        r#"
handled
trusted
cmd_default
reset
current
status_for_callee
status_on_same_line
multiple_status_calls
failed_param_isolation
explicit_failure || echo "failed $?"
"#,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"fallback\n[]\n[]\n<>\n3\n3-3-6\n3-5-5\n3-9\nfailed 7\n"
    );
}

#[test]
fn comparison_defaults_quote_substitutions_and_keep_temporaries_local() {
    let code = compile_library(
        r#"
let a = "a"
let b = "b"
export fun nested(s: Text = "res:" + ((a == b) as Text)): Text { return s }
export fun before(ordered: Bool = "a" < "b"): Bool { return ordered }
"#,
    );
    assert!(
        code.lines().any(|line| line.contains(r#""res:""$([["#)),
        "{code}"
    );
    for name in ["__LEFT_COMP_", "__RIGHT_COMP_"] {
        assert!(
            code.lines().any(|line| {
                let line = line.trim_start();
                (line.starts_with("local ") || line.starts_with("typeset ")) && line.contains(name)
            }),
            "{code}"
        );
    }
}

#[test]
fn reject_shell_and_runtime_name_collisions() {
    for (target, names) in [
        (ShellType::Ksh, &["times"][..]),
        (ShellType::Zsh, &["float", "integer"][..]),
        (
            ShellType::BashModern,
            &[
                "__amber_cleanup_locks",
                "help",
                "ulimit",
                "hash",
                "enable",
                "pushd",
                "popd",
            ][..],
        ),
    ] {
        for name in names {
            let source = format!("export fun {name}(): Int {{ return 1 }}");
            let options = CompilerOptions {
                target: Some(target),
                ..Default::default()
            };
            let compiler = AmberCompiler::new(source, SourcePath::Stdin, options);
            assert!(compiler.compile().is_err(), "{target} accepted {name}");
        }
    }
}

#[test]
fn date_export_can_call_std_date_now() {
    let output = call_shell_exports(
        r#"
import { date_now } from "std/date"
export fun date(): Int { return date_now() }
"#,
        "date",
    );
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<i64>()
            .is_ok(),
        "{output:?}"
    );
}

#[test]
fn exported_defaults_use_current_globals_and_preserve_arguments() {
    let output = call_shell_exports(
        r#"
let default = "global"
export fun read_default(value: Text = "arg", later: Text = default): Text {
    return "{value}:{later}:{default}"
}

let greeting = "old"
export fun welcome(name: Text, prefix: Text = greeting, suffix: Text = "!"): Text {
    return "{prefix} {name}{suffix}"
}
greeting = "new"

let values = ["a b", "c"]
export fun join_default(value: Text = "{values}", suffix: Text = "!"): Text {
    return "{value}{suffix}"
}

export fun recover(): Null {
    $ false $ failed {
        echo("handled")
    }
}
"#,
        r#"
set -eu
read_default
read_default x y
welcome 'a b'
welcome '*' '' ''
join_default
recover
"#,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        b"arg:global:global\nx:y:global\nnew a b!\n *\na b c!\nhandled\n"
    );
}

#[test]
fn exported_names_are_scoped_to_the_entry_file() {
    let output = call_shell_exports(
        r#"
import { imported_value } from "src/tests/validity/test_files/exports.ab"

export fun choose(as_text: Bool): Text | Int {
    if as_text: return "text"
    return imported_value()
}
"#,
        r#"
if command -v imported_value >/dev/null 2>&1; then exit 1; fi
choose 1
choose 0
"#,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"text\n17\n");
}

#[test]
fn exported_functions_are_called_from_shell() {
    let code = r#"
fun quoted(name: Text): Text {
    return "<{name}>"
}

export fun greet(name: Text, greeting: Text = "Hello \"$x\""): Null {
    echo("{greeting} {quoted(name)}")
}

pub export fun double(number: Int): Int {
    return number * 2
}

export fun half(number: Num): Num {
    return number / 2
}

export fun small(number: Num = 1.0 / 10000000): Num {
    return number
}

export fun is_before(text: Text, before: Bool = "a" < "b"): Null {
    echo("{text} {before}")
}

export fun list(empty: Bool): [Text] {
    if empty {
        return [Text]
    }
    return ["a b", "c"]
}

export fun answer(): Int {
    return 42
}

export fun check(path: Text): Text? {
    if path == "": fail 7
    return path
}
"#;
    let shell_code = r#"
greet "a b"
greet Ada Hi
greet; echo "status $?"
echo "[$(double 21)]"
list 0
list 1
answer
answer extra; echo "status $?"
greet a b c; echo "status $?"
double 'x[$(echo run >&2)]'; echo "status $?"
double 1.5; echo "status $?"
double -4
double -0
double 010; echo "status $?"
double 99999999999999999999; echo "status $?"
double -99999999999999999999; echo "status $?"
half 5; half -.5; half 1e+2; small
for number in 1e 1-2 .e5 1e5.2 e5 1e--5; do half "$number"; echo "status $?"; done
half 1.2.3; echo "status $?"
half -; echo "status $?"
list true; echo "status $?"
is_before text
check ""; echo "status $?"
check file; echo "status $?"
"#;
    let output = call_shell_exports(code, shell_code);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("answer: expected 0 arguments, got 1"),
        "{stderr}"
    );
    assert!(
        stderr.contains("double: argument 'number' must be of type 'Int'"),
        "{stderr}"
    );
    assert!(!stderr.lines().any(|line| line == "run"));
    assert!(!stderr.contains("truncated"), "{stderr}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        concat!(
            "Hello \"$x\" <a b>\n",
            "Hi <Ada>\n",
            "status 2\n",
            "[42]\n",
            "a b\nc\n",
            "42\nstatus 2\nstatus 2\n",
            "status 2\n",
            "status 2\n",
            "-8\n",
            "0\n",
            "status 2\n",
            "status 2\n",
            "status 2\n",
            "2.5\n-0.25\n50\n1e-07\n",
            "status 2\nstatus 2\nstatus 2\nstatus 2\nstatus 2\nstatus 2\n",
            "status 2\n",
            "status 2\n",
            "status 2\n",
            "text 1\n",
            "status 7\n",
            "file\nstatus 0\n",
        )
    );
}

#[test]
fn exported_commands_do_not_shadow_compiler_and_stdlib_calls() {
    let output = call_shell_exports(
        r#"
import { math_floor } from "std/math"
export fun awk(): Text { return "awk" }
export fun seq(): Text { return "seq" }
export fun paste(): Text { return "paste" }
export fun cat(): Text { return "cat" }
export fun mkfifo(): Text { return "mkfifo" }
export fun mktemp(): Text { return "mktemp" }

export fun half(n: Num): Num { return n / 2 }
export fun floor_value(n: Num): Int { return math_floor(n) }
export fun numbers(n: Int): Null { echo(1..=n) }
export fun read_file(path: Text): [Text]? { return lines(path)? }
export fun print_file(path: Text): Null? {
    for line in lines(path)? { echo(line) }
}
"#,
        r#"
awk
seq
paste
cat
mkfifo
mktemp
half 5
floor_value 3.5
numbers 3
printf 'one\ntwo\n' > "$library"
read_file "$library"
print_file "$library"
"#,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "awk\nseq\npaste\ncat\nmkfifo\nmktemp\n2.5\n3\n1 2 3\none\ntwo\none\ntwo\n"
    );
}

#[test]
fn sudo_lookup_ignores_shell_functions() {
    let output = run_library(
        "set -eu\nshopt -s expand_aliases 2>/dev/null || :\nalias sudo='sudo -n'\ndoas() { echo shadowed; }\nsaved_path=$PATH\nPATH=/nonexistent",
        r#"
export fun doas(): Text { return "exported" }
export fun elevated(): Null? { sudo $ true $? }
"#,
        r#"
PATH=$saved_path
[ -z "$__sudo" ] || exit 1
doas
"#,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"exported\n");
}

#[test]
fn zsh_initialization_preserves_script_name_arguments_and_options() {
    if AmberCompiler::resolve_target_shell(None) != ShellType::Zsh {
        return;
    }
    for declaration in ["", "export fun answer(): Int { return 42 }"] {
        let source = format!(
            r#"{declaration}
main(args) {{
    for arg in args {{ echo("[{{arg}}]") }}
}}"#
        );
        let output = run_library(
            r#"set -- "two words" "" "*"
unsetopt KSH_ARRAYS
original=$0"#,
            &source,
            r#"[[ ! -o KSH_ARRAYS && $0 = "$original" ]] || exit 1
echo "[$library]""#,
        );
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let lines: Vec<_> = stdout.lines().collect();
        assert_eq!(lines.len(), 5, "{stdout}");
        assert_eq!(lines[0], lines[4]);
        assert_eq!(&lines[1..4], &["[two words]", "[]", "[*]"]);
    }
}

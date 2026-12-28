//! Runs the scripts whose code depends on the shell for every target. The other tests use only the
//! target of the shell that runs them.
use super::{extract_output, extract_targeted_output, SUCCEEDED};
use crate::compiler::{AmberCompiler, CompilerOptions, SourcePath};
use crate::utils::ShellType;
use pretty_assertions::assert_eq;
use std::fs;
use std::process::Command;

/// Returns the shell of the target if it is installed
fn find_installed_shell(target: ShellType) -> Option<Command> {
    let name = target.family_name();
    // The `ksh` of macOS is older and does not support everything that the scripts use
    let check = match target {
        ShellType::Ksh => r#"case "${.sh.version}" in *93u+m*) ;; *) exit 1 ;; esac"#,
        _ => ":",
    };
    let output = Command::new(name).args(["-c", check]).output().ok()?;
    output.status.success().then(|| Command::new(name))
}

fn test_scripts_on_target(target: ShellType) {
    let prefixes = [
        "array_",
        "ls",
        "function_ref_",
        "lines_",
        "nameof_",
        "ref_",
        "type_inference_array_",
        "variable_ref_",
    ];
    let is_installed = find_installed_shell(target).is_some();
    let mut count = 0;
    for entry in fs::read_dir("src/tests/validity").expect("Failed to list the scripts") {
        let path = entry.expect("Failed to list the scripts").path();
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        if !name.ends_with(".ab") || !prefixes.iter().any(|prefix| name.starts_with(prefix)) {
            continue;
        }
        count += 1;
        let code = fs::read_to_string(&path).expect("Failed to read the script");
        let mut options = CompilerOptions::default().with_target(Some(target));
        options.no_proc = vec!["*".into()];
        let (_, script) = AmberCompiler::new(code.clone(), SourcePath::Stdin, options)
            .compile()
            .unwrap_or_else(|err| panic!("{name} on {target}: {:?}", err.message));
        if !is_installed {
            continue;
        }
        let output = find_installed_shell(target)
            .expect("Failed to find the shell")
            .arg("-c")
            .arg(script)
            .output()
            .expect("Failed to run the script");
        let expected = extract_targeted_output(&code, target.family_name())
            .unwrap_or_else(|| extract_output(&code));
        let expected = if expected.is_empty() { SUCCEEDED.to_string() } else { expected };
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stdout = stdout.trim_end_matches('\n');
        // Scripts print this instead when the version of the shell does not support a feature
        if stdout != SUCCEEDED {
            assert_eq!(stdout, expected, "{name} on {target}");
        }
    }
    assert!(count > 0, "No scripts found");
}

#[test]
fn scripts_work_on_bash_32() {
    test_scripts_on_target(ShellType::BashLegacy);
}

#[test]
fn scripts_work_on_zsh() {
    test_scripts_on_target(ShellType::Zsh);
}

#[test]
fn scripts_work_on_ksh() {
    test_scripts_on_target(ShellType::Ksh);
}

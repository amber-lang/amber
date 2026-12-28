#![cfg(test)]
extern crate test_generator;
use super::test_amber;
use super::TestOutcomeTarget;
use crate::compiler::AmberCompiler;
use crate::tests::compile_code;
use std::fs;
use std::process::Stdio;
use std::time::Duration;

fn http_server() {
    use tiny_http::{Response, Server};

    let server = Server::http("127.0.0.1:8081").expect("Can't bind to 127.0.0.1:8081");
    if let Some(req) = server.incoming_requests().next() {
        req.respond(Response::from_string("ok"))
            .expect("Can't respond");
    }
}

#[test]
fn exit_with_code() {
    let code = fs::read_to_string("src/tests/validity/no_output/exit_with_code.ab")
        .expect("Failed to open validity/no_output/exit_with_code.ab test file");

    let code = compile_code(code);
    let mut cmd = AmberCompiler::find_shell(None)
        .expect("Couldn't find shell")
        .arg("-c")
        .arg(code)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("Couldn't spawn shell");

    assert_eq!(
        cmd.wait()
            .expect("Couldn't wait for shell to execute")
            .code(),
        Some(37)
    );
}

#[test]
fn exit_with_no_code() {
    let code = fs::read_to_string("src/tests/validity/no_output/exit_with_no_code.ab")
        .expect("Failed to open validity/no_output/exit_with_no_code.ab test file");

    let code = compile_code(code);
    let mut cmd = AmberCompiler::find_shell(None)
        .expect("Couldn't find shell")
        .arg("-c")
        .arg(code)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("Couldn't spawn shell");

    assert_eq!(
        cmd.wait()
            .expect("Couldn't wait for shell to execute")
            .code(),
        Some(0)
    );
}

#[test]
fn download() {
    let server = std::thread::spawn(http_server);

    let code = fs::read_to_string("src/tests/stdlib/no_output/http_file_download.ab")
        .expect("Failed to open stdlib/no_output/http_file_download.ab test file");

    let expected = [
        "wget [-O] [out/file name.txt] [http://localhost/a.txt]",
        "aria2c [--allow-overwrite=true] [-d] [out] [-o] [file name.txt] [http://localhost/a.txt]",
        "aria2c [--allow-overwrite=true] [-d] [.] [-o] [-file.txt] [http://localhost/a.txt]",
        "aria2c refused out/",
        "ok",
    ]
    .join("\n");

    test_amber(&code, &expected, TestOutcomeTarget::Success);

    std::thread::sleep(Duration::from_millis(150));
    assert!(server.is_finished(), "Server has not stopped!");
}

#[test]
fn temp_dir_create_and_lock_cleanup() {
    let lock = "lock(path)?";
    let create = r#"const dir = temp_dir_create("amber-dir-XXXX", true)?"#;
    for (first, second, exit_code, wrap_cleanup) in [
        (lock, create, 0, false),
        (create, lock, 0, false),
        (create, lock, 0, true),
        (create, "trust $ trap : EXIT $\n    lock(path)?", 37, false),
    ] {
        let extra = if wrap_cleanup {
            r#"trust $ trap 'echo wrapped; __amber_cleanup_dirs' EXIT $
    lock("{root}/second.lock")?"#
        } else {
            ""
        };
        let code = format!(
            r#"import {{ temp_dir_create, file_exists, dir_exists }} from "std/fs"
fun child(): Null {{
    trust temp_dir_create("amber-child-XXXX", true)
}}
main {{
    const root = temp_dir_create("amber-root-XXXX")?
    const path = "{{root}}/test.lock"
    {first}
    {second}
    {extra}
    trust $ ( : $
    lock("{{root}}/child.lock")?
    trust $ : ) $
    if file_exists("{{root}}/child.lock"): echo("Child lock left behind")
    trust $ : && ( {{nameof(child)}} ) $
    if file_exists(path) and dir_exists(dir) {{
        echo(root)
        echo(dir)
    }}
    exit({exit_code})
}}"#
        );
        let (output, status) = super::eval_amber(&code).unwrap();
        assert_eq!(status.code(), Some(exit_code), "{output}");
        let mut paths: Vec<_> = output.lines().collect();
        if wrap_cleanup {
            assert_eq!(paths.pop(), Some("wrapped"), "{output}");
        }
        assert_eq!(paths.len(), 2, "{output}");
        // Run the check in the same environment, including Docker test runs.
        let result = AmberCompiler::find_shell(None)
            .unwrap()
            .args([
                "-c",
                r#"[ ! -e "$1/test.lock" ] && [ ! -d "$2" ] && rmdir "$1""#,
                "check",
            ])
            .args(paths)
            .status()
            .unwrap();
        assert!(result.success(), "{first} followed by {second}");
    }
}

/// Every script has to match a pattern of `test_resources`, or to be used by name in a test or another script
#[test]
fn every_script_is_tested() {
    let mut scripts = vec![];
    let mut sources = vec![];
    for entry in walkdir::WalkDir::new("src/tests") {
        let path = entry.expect("Failed to list the tests").into_path();
        let is_script = path.extension().is_some_and(|extension| extension == "ab");
        if is_script || path.extension().is_some_and(|extension| extension == "rs") {
            // Some scripts are not valid on purpose
            let bytes = fs::read(&path).expect("Failed to read a test");
            sources.push((path.clone(), String::from_utf8_lossy(&bytes).to_string()));
        }
        if is_script {
            scripts.push(path);
        }
    }

    let attribute = regex::Regex::new(r#"#\[test_resources\("([^"]+)"\)\]"#).unwrap();
    let patterns: Vec<_> = sources
        .iter()
        .flat_map(|(_, source)| attribute.captures_iter(source))
        .map(|captures| format!("^{}$", regex::escape(&captures[1]).replace(r"\*", "[^/]*")))
        .map(|pattern| regex::Regex::new(&pattern).unwrap())
        .collect();
    let unused: Vec<_> = scripts
        .iter()
        .filter(|script| {
            let path = script.to_string_lossy().replace('\\', "/");
            let name = script.file_name().unwrap().to_string_lossy().to_string();
            !patterns.iter().any(|pattern| pattern.is_match(&path))
                && !sources.iter().any(|(source, code)| source != *script && code.contains(&name))
        })
        .collect();
    assert!(unused.is_empty(), "Nothing uses these scripts: {unused:?}");
}

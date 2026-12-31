#![cfg(test)]
extern crate test_generator;
use super::{eval_amber, test_amber};
use super::TestOutcomeTarget;
use crate::compiler::AmberCompiler;
use crate::tests::compile_code;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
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
        "curl failed with 22",
        "curl ok",
        "wget failed with 22",
        "wget ok",
        "aria2c failed with 22",
        "aria2c ok",
        "ok",
    ]
    .join("\n");

    test_amber(&code, &expected, TestOutcomeTarget::Success);

    std::thread::sleep(Duration::from_millis(150));
    assert!(server.is_finished(), "Server has not stopped!");
}

/// Answers one request and returns everything that was received
fn receive_request(listener: std::net::TcpListener) -> Vec<u8> {
    use std::io::{Read, Write};

    let (mut stream, _) = listener.accept().expect("Failed to accept a connection");
    stream.set_read_timeout(Some(Duration::from_millis(500))).expect("Failed to set a timeout");
    let mut request = vec![];
    // The client waits for the response, so the end of the request is where it stops sending
    let _ = stream.read_to_end(&mut request);
    stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nreceived").expect("Failed to respond");
    request
}

#[test]
fn fetch_with_socket() {
    if AmberCompiler::resolve_target_shell(None).family_name() != "bash" {
        return;
    }
    // Neither `curl` nor `wget` is available
    let script = |call: &str| {
        format!(
            r#"import {{ fetch }} from "std/http"
import {{ temp_dir_create }} from "std/fs"
main {{
    const dir = temp_dir_create("amber-XXXX", true, true)?
    const old_path = trust $ echo "\$PATH" $
    trust $ for tool in cat sed tr wc; do ln -s "\$(command -v "\$tool")" "{{dir}}"; done $
    trust $ PATH="{{dir}}" $
    const response = {call}?
    trust $ PATH="{{old_path}}" $
    echo(response)
}}"#
        )
    };
    for (path, arguments, line, body) in [
        ("", "", "GET / HTTP/1.1", ""),
        ("/some/page", "", "GET /some/page HTTP/1.1", ""),
        ("", r#", "POST", "héllo\n""#, "POST / HTTP/1.1", "héllo\n"),
    ] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("Failed to start a server");
        let port = listener.local_addr().expect("Failed to get the port").port();
        let server = std::thread::spawn(move || receive_request(listener));
        let code = script(&format!(r#"fetch("http://127.0.0.1:{port}{path}"{arguments})"#));
        test_amber(&code, "received", TestOutcomeTarget::Success);

        let request = String::from_utf8(server.join().expect("The server has failed")).expect("Not a text");
        let (headers, received) = request.split_once("\r\n\r\n").expect("No end of the headers");
        assert_eq!(headers.lines().next(), Some(line));
        assert_eq!(received, body);
        if !body.is_empty() {
            assert!(headers.contains(&format!("content-length: {}", body.len())), "{headers}");
        }
    }

    // Port 80 may be closed, but the address without a port and a path is valid
    let (output, _) = eval_amber(&script(r#"fetch("http://127.0.0.1")"#)).expect("Failed to compile");
    assert!(!output.contains("Index out of bounds"), "{output}");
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

/// Every script has to match a pattern of `test_resources`, or a test has to use it by its path.
/// Scripts that these scripts import are used too
#[test]
fn every_script_is_tested() {
    let mut scripts = HashMap::new();
    let mut tests = vec![];
    for entry in walkdir::WalkDir::new("src/tests") {
        let path = entry.expect("Failed to list the tests").into_path();
        let extension = path.extension().unwrap_or_default().to_string_lossy().to_string();
        if extension != "ab" && extension != "rs" {
            continue;
        }
        // Some scripts are not valid on purpose
        let source = String::from_utf8_lossy(&fs::read(&path).expect("Failed to read a test")).to_string();
        if extension == "rs" {
            tests.push(source);
        } else {
            scripts.insert(path, source);
        }
    }

    let quoted_script = regex::Regex::new(r#""([^"]+\.ab)""#).unwrap();
    let mut queue = vec![];
    for reference in tests.iter().flat_map(|source| quoted_script.captures_iter(source)) {
        let pattern = regex::escape(&reference[1]).replace(r"\*", "[^/]*");
        let pattern = regex::Regex::new(&format!("^{pattern}$")).unwrap();
        queue.extend(scripts.keys().filter(|path| pattern.is_match(&path.to_string_lossy().replace('\\', "/"))).cloned());
    }
    let mut used = HashSet::new();
    while let Some(path) = queue.pop() {
        if !used.insert(path.clone()) {
            continue;
        }
        for import in quoted_script.captures_iter(&scripts[&path]) {
            // The path of an import starts at the script, or at the root of the repository
            let import = import[1].trim_start_matches("./");
            queue.extend([path.with_file_name(import), PathBuf::from(import)].into_iter().filter(|path| scripts.contains_key(path)));
        }
    }
    let unused: Vec<_> = scripts.keys().filter(|path| !used.contains(*path)).collect();
    assert!(unused.is_empty(), "Nothing uses these scripts: {unused:?}");
}

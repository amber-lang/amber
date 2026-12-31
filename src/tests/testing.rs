use crate::testing::{get_tests_to_run, handle_test};
use crate::TestCommand;
use std::path::PathBuf;
use crate::utils::io::find_amber_files;

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_find_amber_files_dir_with_amber_files() {
        let dir = PathBuf::from("src/tests/validity");
        let mut files = vec![];

        let result = find_amber_files(&dir, &mut files);

        assert!(result.is_ok());
        assert!(!files.is_empty());
    }

    #[test]
    fn test_get_tests_to_run_single_file() {
        let test_file = PathBuf::from("src/tests/validity/test_named_syntax.ab");

        let command = TestCommand {
            no_temp_dir: false,
            input: test_file.clone(),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: None,
        };

        let result = get_tests_to_run(&command);

        assert!(result.is_ok());
        let tests = result.unwrap();
        assert!(tests.len() >= 2);
    }

    #[test]
    fn test_get_tests_to_run_with_pattern() {
        let test_file: PathBuf = PathBuf::from("src/tests/validity/test_named_syntax.ab");

        let command = TestCommand {
            no_temp_dir: false,
            input: test_file.clone(),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: Some("foo".to_string()),
        };

        let result = get_tests_to_run(&command);

        let names: Vec<String> = result
            .expect("Failed to get the tests")
            .into_iter()
            .map(|(_, name, _)| name)
            .collect();
        assert!(!names.is_empty());
        assert!(names.iter().all(|name| name.starts_with("foo")), "{names:?}");
    }

    #[test]
    fn test_get_tests_to_run_invalid_file() {
        let command = TestCommand {
            no_temp_dir: false,
            input: PathBuf::from("/non/existent/path.ab"),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: None,
        };

        let result = get_tests_to_run(&command);

        assert!(result.is_err());
    }

    #[test]
    fn test_get_tests_to_run_dir() {
        let test_dir = PathBuf::from("src/tests/validity");

        let command = TestCommand {
            no_temp_dir: false,
            input: test_dir.clone(),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: None,
        };

        let result = get_tests_to_run(&command);

        assert!(result.is_ok());
    }

    #[test]
    fn test_handle_test_with_named_test() {
        let test_file = PathBuf::from("src/tests/validity/test_named_syntax.ab");

        let command = TestCommand {
            no_temp_dir: false,
            input: test_file.clone(),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: None,
        };

        let result = handle_test(command);

        assert_eq!(result.expect("Failed to run the tests"), 0);
    }

    #[test]
    fn test_handle_test_with_get_non_existent_tests_folder() {
        let test_dir = PathBuf::from("/non/existent/directory/abc123");

        let command = TestCommand {
            no_temp_dir: false,
            input: test_dir.clone(),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: None,
        };

        let result = handle_test(command);

        assert!(result.is_ok());
        assert_eq!(result.unwrap(), 1);
    }

    #[test]
    fn test_handle_test_with_empty_output() {
        let test_file = PathBuf::from("src/tests/testing/empty_out.ab");

        let command = TestCommand {
            no_temp_dir: false,
            input: test_file.clone(),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: None,
        };

        let result = handle_test(command);

        assert!(result.is_ok());
        assert_eq!(result.unwrap(), 1);
    }

    #[test]
    fn test_handle_test_with_skipped_message() {
        let test_file = PathBuf::from("src/tests/validity/block_test.ab");

        let command = TestCommand {
            no_temp_dir: false,
            input: test_file.clone(),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: None,
        };

        let result = handle_test(command);

        assert!(result.is_ok());
        assert_eq!(result.unwrap(), 1);
    }

    #[test]
    fn test_handle_test_with_failed_test() {
        let command = TestCommand {
            input: PathBuf::from("src/tests/testing/malformed.ab"),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: None,
        };

        // Without this check, a file that cannot be read would pass too
        assert_eq!(get_tests_to_run(&command).unwrap_or_default().len(), 1);
        assert_eq!(handle_test(command).unwrap(), 1);
    }

    #[test]
    fn test_get_tests_to_run_tokenize_error() {
        let test_file = PathBuf::from("src/tests/testing/tokenize_error.ab");

        let command = TestCommand {
            no_temp_dir: false,
            input: test_file.clone(),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: None,
        };

        let result = get_tests_to_run(&command);

        assert!(result.is_err());
    }

    #[test]
    fn test_handle_test_empty_dir() {
        let temp_empty = tempfile::tempdir().expect("Failed to create a directory");

        let command = TestCommand {
            no_temp_dir: false,
            input: temp_empty.path().to_path_buf(),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: None,
        };

        let result = handle_test(command);

        assert!(result.is_ok());
        assert_eq!(result.unwrap(), 0);
    }

    #[test]
    fn test_handle_test_message_without_text() {
        let test_file = PathBuf::from("src/tests/testing/parse_no_msg.ab");
        let command = TestCommand {
            no_temp_dir: false,
            input: test_file.clone(),
            args: vec![],
            no_proc: Vec::new(),
            target: None,
            test_case: None,
        };

        let result = handle_test(command);

        assert!(result.is_ok());
        assert_eq!(result.unwrap(), 1);
    }
}

#[cfg(unix)]
#[test]
fn test_run_test_working_directory() {
    let current = std::env::current_dir().expect("Failed to get the current directory");
    let run = |shell: &str, no_temp_dir: bool| {
        let output = crate::testing::run_test(std::process::Command::new(shell), "pwd -P", no_temp_dir)
            .expect("Failed to run the test");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    };

    // A relative path of the shell starts from the current directory
    let relative = "../".repeat(current.components().count() - 1) + "bin/sh";
    for shell in ["sh", "/bin/sh", &relative] {
        let dir = run(shell, false);
        assert!(dir.contains("amber-test-"), "{shell} ran in {dir}");
        assert!(!std::path::Path::new(&dir).exists());
    }
    let current = current.canonicalize().expect("Failed to resolve the current directory");
    assert_eq!(run("sh", true), current.to_string_lossy());
}

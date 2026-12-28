use crate::compiler::{AmberCompiler, CompilerOptions, SourcePath};
use crate::TestCommand;
use colored::Colorize;
use heraclitus_compiler::prelude::Message;
use rayon::prelude::*;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use crate::utils::io::find_amber_files;

pub fn get_tests_to_run(
    command: &TestCommand,
) -> Result<Vec<(PathBuf, String, String)>, Vec<Message>> {
    let input_path = &command.input;
    let mut files = vec![];
    if input_path.is_dir() {
        find_amber_files(input_path, &mut files)
            .map_err(|e| vec![Message::new_err_msg(e.to_string())])?;
    } else {
        files.push(input_path.clone());
    }
    files.sort();

    // Discovery phase
    let mut tests = vec![];
    let mut errors = vec![];
    let test_case = &command.test_case;
    for file in &files {
        let read_error = |err: std::io::Error| {
            Message::new_err_msg(format!("Failed to read file {}: {}", file.display(), err))
        };
        let code = match fs::read_to_string(file) {
            Ok(code) => code,
            Err(err) => {
                errors.push(read_error(err));
                continue;
            }
        };
        let source_path = match SourcePath::file(file) {
            Ok(path) => path,
            Err(err) => {
                errors.push(read_error(err));
                continue;
            }
        };

        let options = CompilerOptions::from_args(&command.no_proc, false, true, None)
            .with_target(command.target);
        let compiler = AmberCompiler::new(
            code.clone(),
            source_path,
            options,
        );

        match compiler.tokenize() {
            Ok(tokens) => match compiler.parse(tokens) {
                Ok((_, meta)) => {
                    for name in meta.test_names {
                        if let Some(test_case) = test_case {
                            if !name.trim().starts_with(test_case.trim()) {
                                continue;
                            }
                        }

                        tests.push((file.clone(), name, code.clone()));
                    }
                }
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            },
            Err(e) => {
                errors.push(e);
                continue;
            }
        }
    }

    if !errors.is_empty() {
        return Err(errors);
    }

    Ok(tests)
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|data| data.is_file() && data.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Runs the compiled test. Each test gets an empty temporary directory, so the files that it
/// creates are removed and do not affect the other tests that run at the same time.
pub(crate) fn run_test(mut shell: Command, code: &str, no_temp_dir: bool) -> std::io::Result<Output> {
    if no_temp_dir {
        return shell.arg("-c").arg(code).output();
    }
    // A relative path of the shell, such as `./tools/bash`, would be searched in the new directory,
    // and so would its name if `PATH` contains a relative directory
    let program = Path::new(shell.get_program());
    let program = if program.components().count() > 1 {
        Some(program.to_path_buf())
    } else {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths).map(|dir| dir.join(program)).find(|path| is_executable(path))
        })
    };
    if let Some(program) = program {
        let mut absolute = Command::new(std::path::absolute(program)?);
        absolute.args(shell.get_args());
        shell = absolute;
    }
    let dir = tempfile::Builder::new().prefix("amber-test-").tempdir()?;
    let output = shell.arg("-c").arg(code).current_dir(dir.path()).output();
    let path = dir.path().to_path_buf();
    if let Err(err) = dir.close() {
        eprintln!("Failed to remove the temporary directory {}: {err}", path.display());
    }
    output
}

pub fn handle_test(command: TestCommand) -> Result<i32, Box<dyn Error>> {
    let tests = match get_tests_to_run(&command) {
        Ok(t) => t,
        Err(errors) => {
            for e in errors {
                e.show();
            }
            return Ok(1);
        }
    };

    let total = tests.len();
    if total == 0 {
        println!("No tests found");
        return Ok(0);
    }

    let failed = std::sync::Mutex::new(vec![]);

    tests
        .par_iter()
        .enumerate()
        .for_each(|(i, (file, name, code))| {
            let test_name_display = if name.is_empty() {
                format!("{}", file.display())
            } else {
                format!("{} ({})", file.display(), name)
            };

            let compiler = SourcePath::file(file).map(|source_path| {
                let options =
                    CompilerOptions::from_args(&command.no_proc, false, true, Some(name.clone()))
                        .with_target(command.target);
                AmberCompiler::new(code.clone(), source_path, options)
            });

            let result = match compiler {
                Err(err) => Err(Message::new_err_msg(format!(
                    "Failed to read file {}: {}",
                    file.display(),
                    err
                ))),
                Ok(compiler) => match compiler.compile() {
                    Ok((_, bash_code)) => match AmberCompiler::find_shell(command.target) {
                        Some(shell) => match run_test(shell, &bash_code, command.no_temp_dir) {
                            Ok(output) => {
                                if output.status.success() {
                                    Ok(())
                                } else {
                                    let err_msg = format!(
                                        "{}\n{}",
                                        String::from_utf8_lossy(&output.stdout),
                                        String::from_utf8_lossy(&output.stderr)
                                    )
                                    .trim()
                                    .to_string();
                                    if err_msg.is_empty() {
                                        Err(Message::new_err_msg("(No output)".dimmed().to_string()))
                                    } else {
                                        Err(Message::new_err_msg(err_msg))
                                    }
                                }
                            }
                            Err(e) => Err(Message::new_err_msg(format!(
                                "Error executing shell: {}",
                                e
                            ))),
                        },
                        None => Err(Message::new_err_msg("Failed to find shell command")),
                    },
                    Err(e) => Err(e),
                },
            };

            match result {
                Ok(_) => {
                    println!(
                        "[{}/{}] {} {} ... {}",
                        i + 1,
                        total,
                        "✓".green(),
                        test_name_display,
                        "Success".green()
                    );
                }
                Err(msg) => {
                    println!(
                        "[{}/{}] {} {} ... {}",
                        i + 1,
                        total,
                        "×".red(),
                        test_name_display,
                        "Failed".red()
                    );
                    failed.lock().unwrap().push((i + 1, test_name_display, msg));
                }
            }
        });

    let failed_vec = failed.lock().unwrap();
    if !failed_vec.is_empty() {
        println!();
        for (i, name, msg) in failed_vec.iter() {
            println!("[{i}] {} failed with:", name);
            if let Some(m) = &msg.message {
                println!("{}", m);
            } else {
                msg.show();
            }
            println!();
        }

        println!("{}", "Summary of failed tests:".red());
        for (_, name, _) in failed_vec.iter() {
            println!("{} {}", "×".red(), name);
        }
        println!();
    }

    let passed_count = total - failed_vec.len();
    let failed_count = failed_vec.len();

    if failed_count == 0 {
        println!("{}", " Success ".white().on_green());
    } else {
        println!("{}", " Failure ".white().on_red());
    }
    println!(
        "{} tests passed | {} tests failed",
        passed_count, failed_count
    );

    if failed_count > 0 {
        Ok(1)
    } else {
        Ok(0)
    }
}

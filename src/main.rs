mod compiler;
mod docs;
mod modules;
mod optimizer;
mod rules;
mod stdlib;
mod translate;
mod utils;

pub use crate::utils::grammar_ebnf;
mod testing;

pub mod built_info {
    include!(concat!(env!("OUT_DIR"), "/built.rs"));
}

#[cfg(test)]
pub mod tests;

use crate::compiler::{AmberCompiler, CompilerOptions, SourcePath};
use crate::utils::io::find_amber_files;
use crate::utils::ShellType;
use clap::{Args, CommandFactory, Parser, Subcommand};
use clap_complete::Shell;
use colored::Colorize;
use heraclitus_compiler::prelude::*;
use std::error::Error;
use std::fs::create_dir_all;
use std::io::{prelude::*, stdin};
use std::path::{Path, PathBuf};
use std::{fs, io};

fn get_version() -> &'static str {
    built_info::GIT_VERSION.unwrap_or(built_info::PKG_VERSION)
}

#[derive(Parser, Clone, Debug)]
#[command(version(get_version()))]
struct Cli {
    /// Input filename ('-' to read from stdin)
    input: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<CommandKind>,

    /// Arguments passed to Amber script
    #[arg(trailing_var_arg = true)]
    args: Vec<String>,

    /// Disable a postprocessor
    /// Available postprocessors: 'bshchk'
    /// To select multiple, pass multiple times with different values
    /// Argument also supports a wildcard match, like "*" or "b*chk"
    #[arg(long, verbatim_doc_comment)]
    no_proc: Vec<String>,

    /// Print each command of the script to standard error before it runs
    #[arg(long)]
    debug: bool,

    /// Code generation target shell
    #[arg(long)]
    target: Option<ShellType>,
}

#[derive(Subcommand, Clone, Debug)]
enum CommandKind {
    /// Execute Amber code fragment
    Eval(EvalCommand),
    /// Execute Amber script
    Run(RunCommand),
    /// Check Amber script for errors
    Check(CheckCommand),
    /// Compile Amber script to Bash
    Build(BuildCommand),
    /// Generate Amber script documentation
    Docs(DocsCommand),
    /// Generate Bash completion script
    Completion,
    /// Run Amber tests
    Test(TestCommand),
    /// Generate EBNF grammar
    GrammarEbnf,
}

#[derive(Args, Clone, Debug)]
struct EvalCommand {
    /// Code to evaluate
    code: String,

    /// Code generation target shell
    #[arg(long)]
    target: Option<ShellType>,
}

#[derive(Args, Clone, Debug)]
struct RunCommand {
    /// Input filename ('-' to read from stdin)
    input: PathBuf,

    /// Arguments passed to Amber script
    #[arg(trailing_var_arg = true)]
    args: Vec<String>,

    /// Disable a postprocessor
    /// Available postprocessors: 'bshchk'
    /// To select multiple, pass multiple times with different values
    /// Argument also supports a wildcard match, like "*" or "b*chk"
    #[arg(long, verbatim_doc_comment)]
    no_proc: Vec<String>,

    /// Print each command of the script to standard error before it runs
    #[arg(long)]
    debug: bool,

    /// Code generation target shell
    #[arg(long)]
    target: Option<ShellType>,
}

#[derive(Args, Clone, Debug)]
struct CheckCommand {
    /// Input filename ('-' to read from stdin)
    input: PathBuf,

    /// Disable a postprocessor
    /// Available postprocessors: 'bshchk'
    /// To select multiple, pass multiple times with different values
    /// Argument also supports a wildcard match, like "*" or "b*chk"
    #[arg(long, verbatim_doc_comment)]
    no_proc: Vec<String>,

    /// Code generation target shell
    #[arg(long)]
    target: Option<ShellType>,
}

#[derive(Args, Clone, Debug)]
struct BuildCommand {
    /// Input file or directory name ('-' to read from stdin)
    input: PathBuf,

    /// Output file or directory ('-' to output to stdout)
    output: Option<PathBuf>,

    /// Disable a postprocessor
    /// Available postprocessors: 'bshchk'
    /// To select multiple, pass multiple times with different values
    /// Argument also supports a wildcard match, like "*" or "b*chk"
    #[arg(long, verbatim_doc_comment)]
    no_proc: Vec<String>,

    /// Print each command of the script to standard error before it runs
    #[arg(long)]
    debug: bool,

    /// Minify the output file
    #[arg(long)]
    minify: bool,

    /// Code generation target shell
    #[arg(long)]
    target: Option<ShellType>,

    #[arg(long)]
    shebang: Option<String>,
}

#[derive(Args, Clone, Debug)]
struct DocsCommand {
    /// Input filename ('-' to read from stdin)
    input: PathBuf,

    /// Output directory (relative to input file, default 'docs', '-' to write to stdout)
    output: Option<PathBuf>,

    /// Show standard library usage in documentation
    #[arg(long)]
    usage: bool,
}

#[derive(Args, Clone, Debug)]
pub struct TestCommand {
    /// Input filename or directory ('-' to read from stdin)
    #[arg(default_value = ".")]
    pub input: PathBuf,

    /// Prefix of test case to run
    #[arg(long)]
    pub test_case: Option<String>,

    /// Arguments passed to Amber script
    #[arg(trailing_var_arg = true)]
    pub args: Vec<String>,

    /// Disable a postprocessor
    /// Available postprocessors: 'bshchk'
    /// To select multiple, pass multiple times with different values
    /// Argument also supports a wildcard match, like "*" or "b*chk"
    #[arg(long, verbatim_doc_comment)]
    pub no_proc: Vec<String>,

    /// Code generation target shell
    #[arg(long)]
    pub target: Option<ShellType>,
}

fn create_output(command: &BuildCommand) -> PathBuf {
    if let Some(output) = &command.output {
        output.clone()
    } else if command.input.as_os_str() == "-" {
        command.input.clone()
    } else {
        command.input.with_extension("sh")
    }
}

#[cfg(not(unix))]
fn set_file_permission(_file: &fs::File, _output: String) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
pub(crate) fn set_file_permission(file: &fs::File, path: String) -> io::Result<()> {
    use std::os::unix::prelude::PermissionsExt;
    let mut perm = fs::metadata(path)?.permissions();
    perm.set_mode(0o755);
    file.set_permissions(perm)
}

fn compile_input(input: PathBuf, options: CompilerOptions) -> (String, bool) {
    let input = input.to_string_lossy().to_string();
    let (amber_code, source_path) = if input == "-" {
        let mut code = String::new();
        match stdin().read_to_string(&mut code) {
            Ok(_) => (code, SourcePath::Stdin),
            Err(err) => handle_err(err),
        }
    } else {
        let source_path = match SourcePath::file(&input) {
            Ok(path) => path,
            Err(err) => handle_err(err)
        };
        match fs::read_to_string(&input) {
            Ok(code) => (code, source_path),
            Err(err) => handle_err(err),
        }
    };
    let compiler = AmberCompiler::new(amber_code, source_path, options);
    let (messages, bash_code) = match compiler.compile() {
        Ok(result) => result,
        Err(err) => {
            err.show();
            std::process::exit(1);
        }
    };
    messages.iter().for_each(|m| m.show());
    (bash_code, !messages.is_empty())
}

fn handle_err(err: std::io::Error) -> ! {
    Message::new_err_msg(err.to_string()).show();
    std::process::exit(1);
}

#[inline]
#[allow(unused_must_use)]
pub fn render_dash() {
    let str = "%.s─".dimmed();
    AmberCompiler::execute(format!("printf {str} $(seq 1 $(tput cols))"), vec![]);
    println!();
}

fn execute_output(
    code: String,
    args: Vec<String>,
    messages: bool,
    target: Option<ShellType>,
) -> Result<i32, Box<dyn Error>> {
    if messages {
        render_dash();
    }

    Ok(run_script(code, args, target))
}

/// Runs a compiled script and returns its exit code
fn run_script(code: String, args: Vec<String>, target: Option<ShellType>) -> i32 {
    let status = AmberCompiler::execute_with_target(code, args, target)
        .unwrap_or_else(|err| handle_err(err));
    // Without a code the script was killed by a signal. Shells report it in the same way
    #[cfg(unix)]
    let signal_code = std::os::unix::process::ExitStatusExt::signal(&status).map(|signal| 128 + signal);
    #[cfg(not(unix))]
    let signal_code = None;
    status.code().or(signal_code).unwrap_or(1)
}

pub(crate) fn resolve_command_target(
    command_target: Option<ShellType>,
    cli_target: Option<ShellType>,
) -> Option<ShellType> {
    command_target.or(cli_target)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn write_output(output: PathBuf, code: String) {
    let output = output.to_string_lossy().to_string();
    if output == "-" {
        print!("{code}");
    } else {
        match fs::File::create(&output) {
            Ok(mut file) => {
                write!(file, "{code}").unwrap();
                if let Err(err) = set_file_permission(&file, output) {
                    handle_err(err);
                }
            }
            Err(err) => {
                Message::new_err_msg(err.to_string()).show();
                std::process::exit(1);
            }
        }
    }
}

#[cfg(test)]
fn handle_eval(command: EvalCommand) -> Result<i32, Box<dyn Error>> {
    handle_eval_with_target(command, None)
}

fn handle_eval_with_target(
    command: EvalCommand,
    cli_target: Option<ShellType>,
) -> Result<i32, Box<dyn Error>> {
    let target = AmberCompiler::target_for_execution(resolve_command_target(command.target, cli_target));
    let options = CompilerOptions::default()
        .with_target(target)
        .with_env_vars();
    let compiler = AmberCompiler::new(command.code, SourcePath::Stdin, options);
    match compiler.compile() {
        Ok((messages, code)) => {
            messages.iter().for_each(|m| m.show());
            (!messages.is_empty()).then(render_dash);
            Ok(run_script(code, vec![], target))
        }
        Err(err) => {
            err.show();
            Ok(1)
        }
    }
}

fn handle_docs(command: DocsCommand) -> Result<(), Box<dyn Error>> {
    let input = command.input.to_string_lossy().to_string();
    let code = match fs::read_to_string(&input) {
        Ok(code) => code,
        Err(err) => {
            Message::new_err_msg(err.to_string()).show();
            std::process::exit(1);
        }
    };
    let source_path = match SourcePath::file(&input) {
        Ok(path) => path,
        Err(err) => handle_err(err)
    };
    let options = CompilerOptions::default().with_env_vars();
    let compiler = AmberCompiler::new(code, source_path, options);
    let output = command.output.unwrap_or_else(|| PathBuf::from("docs"));
    let output = output.to_string_lossy().to_string();
    let output = if output != "-" { Some(output) } else { None };
    match compiler.generate_docs(output, command.usage) {
        Ok(_) => Ok(()),
        Err(err) => {
            err.show();
            std::process::exit(1);
        }
    }
}

/// Responsible for executing the build command.
///
/// * `cli_target` Target shell.
fn handle_build(
    command: BuildCommand,
    cli_target: Option<ShellType>,
) -> Result<(), Box<dyn Error>> {
    let target = resolve_command_target(command.target, cli_target);

    let is_stdin = command.input.as_os_str() == "-";

    if is_stdin {
        let output = create_output(&command);
        build_file(&command, &target, command.input.clone(), output);
        return Ok(())
    }

    validate_input_existence(&command.input).unwrap_or_else(|message| show_error(message));

    if command.input.is_dir() {
        validate_output_dir(&command.output).unwrap_or_else(|message| show_error(message));

        let mut files = Vec::new();
        find_amber_files(&command.input, &mut files)?;
        if files.is_empty() {
            show_error(format!("No Amber files found in '{}'", command.input.display()));
        }

        for file in files {
            let output = create_output_dir(&command, &file);
            let parent_dir = output.parent().unwrap();
            if !parent_dir.exists() {
                create_dir_all(parent_dir)?;
            }
            build_file(&command, &target, file, output);
        }
    } else {
        let output = create_output(&command);
        build_file(&command, &target, command.input.clone(), output);
    }

    Ok(())
}

fn show_error(message: String) -> ! {
    Message::new_err_msg(message).show();
    std::process::exit(1);
}

/// Validates the existence of the provided input file.
fn validate_input_existence(input: &Path) -> Result<(), String> {
    if !input.exists() {
        return Err(format!("Input '{}' does not exist", input.display()));
    }

    Ok(())
}

/// Validates the provided output actually points to a directory.
fn validate_output_dir(output: &Option<PathBuf>) -> Result<(), String> {
    match output {
        Some(output) if !output.exists() => Err(format!(
            "Output directory '{}' does not exist (create it first)",
            output.display()
        )),
        Some(output) if !output.is_dir() => {
            Err(format!("Output '{}' is not a directory", output.display()))
        }
        _ => Ok(()),
    }
}

/// Determines the output path that should be used in directory mode for the given input.
fn create_output_dir(command: &BuildCommand, file: &Path) -> PathBuf {
    if let Some(output) = &command.output {
        let relative = file.strip_prefix(&command.input).ok().unwrap();
        output.join(relative).with_extension("sh")
    } else {
        file.with_extension("sh")
    }
}

/// Compiles the input file and writes the result to the output path.
fn build_file(command: &BuildCommand, target: &Option<ShellType>, input: PathBuf, output: PathBuf) {
    let options = CompilerOptions::from_args(&command.no_proc, command.minify, false, None)
        .with_target(*target)
        .with_trace(command.debug)
        .with_env_vars()
        .with_shebang(command.shebang.clone());

    let (code, _) = compile_input(input, options);
    write_output(output, code);
}

pub(crate) fn handle_completion() {
    handle_completion_with_output(&mut io::stdout());
}

pub(crate) fn handle_completion_with_output(output: &mut dyn std::io::Write) {
    let mut command = Cli::command();
    let name = command.get_name().to_string();
    clap_complete::generate(Shell::Bash, &mut command, name, output);
}

/// Finds the command that was meant by a mistyped or shortened name
fn find_similar_command<'a>(input: &str, commands: &[&'a str]) -> Option<&'a str> {
    let is_prefix = |command: &&&str| input.len() >= 3 && command.starts_with(input);
    if let Some(command) = commands.iter().find(is_prefix) {
        return Some(command);
    }
    // Swapped neighbours count as one mistake
    commands
        .iter()
        .map(|command| (strsim::osa_distance(input, command), *command))
        .min()
        .filter(|(distance, command)| *distance <= (command.len() / 3).max(1))
        .map(|(_, command)| command)
}

fn handle_bad_command_name(
    input: &Path,
    no_proc: &[String],
    args: Vec<String>,
    target: Option<ShellType>,
    debug: bool,
) -> Result<i32, Box<dyn Error>> {
    let input_str = input.to_string_lossy();

    let cli_cmd = Cli::command();
    let subcommands: Vec<&str> = cli_cmd.get_subcommands().map(|s| s.get_name()).collect();

    if !input.exists() && input_str != "-" {
        if input_str.starts_with('-') || input_str == "help" {
            eprintln!("Error: Unknown command or invalid option: {}", input_str);
            Cli::command().print_help().unwrap();
            println!();
            std::process::exit(1);
        }

        if let Some(match_name) = find_similar_command(&input_str, &subcommands) {
            eprintln!("Error: Unknown command: {}", input_str);
            eprintln!("Did you mean '{}'?", match_name);
            Cli::command().print_help().unwrap();
            println!();
            std::process::exit(1);
        }

        eprintln!("Error: File not found: {}", input_str);
        Cli::command().print_help().unwrap();
        println!();
        std::process::exit(1);
    }

    let target = AmberCompiler::target_for_execution(target);
    let options = CompilerOptions::from_args(no_proc, false, false, None)
        .with_target(target)
        .with_trace(debug)
        .with_env_vars();
    let (code, messages) = compile_input(input.to_path_buf(), options);
    execute_output(code, args, messages, target)
}

/// Quotes a path for a command that the user can copy
fn quote_for_shell(path: &str) -> String {
    if path.chars().all(|c| c.is_alphanumeric() || "_-./~".contains(c)) {
        path.to_string()
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => err.exit(),
    };

    if let (Some(input), Some(_)) = (&cli.input, &cli.command) {
        let matches = Cli::command().get_matches();
        let name = matches.subcommand_name().unwrap_or_default();
        let input = input.display().to_string();
        Message::new_err_msg(format!("Cannot use the script '{input}' and the command '{name}' together"))
            .comment(format!("To pass '{name}' to the script, use `amber run {} {name}`", quote_for_shell(&input)))
            .show();
        std::process::exit(1);
    }

    if let Some(ref input) = cli.input {
        std::process::exit(handle_bad_command_name(
            input,
            &cli.no_proc,
            cli.args,
            cli.target,
            cli.debug,
        )?);
    }

    let Some(command) = cli.command else {
        Cli::command().print_help().unwrap();
        println!();
        std::process::exit(0);
    };

    let exit_code = match command {
        CommandKind::Eval(command) => handle_eval_with_target(command, cli.target)?,
        CommandKind::Run(command) => {
            let target = AmberCompiler::target_for_execution(resolve_command_target(command.target, cli.target));
            let options = CompilerOptions::from_args(&command.no_proc, false, false, None)
                .with_target(target)
                .with_trace(command.debug || cli.debug)
                .with_env_vars();
            let (code, messages) = compile_input(command.input, options);
            execute_output(code, command.args, messages, target)?
        }
        CommandKind::Check(command) => {
            let target = resolve_command_target(command.target, cli.target);
            let options = CompilerOptions::from_args(&command.no_proc, false, false, None)
                .with_target(target)
                .with_env_vars();
            compile_input(command.input, options);
            0
        }
        CommandKind::Build(mut command) => {
            command.debug |= cli.debug;
            handle_build(command, cli.target)?;
            0
        }
        CommandKind::Docs(command) => {
            handle_docs(command)?;
            0
        }
        CommandKind::Completion => {
            handle_completion();
            0
        }
        CommandKind::GrammarEbnf => {
            let output = grammar_ebnf::generate_grammar_ebnf();
            let output_path = PathBuf::from("grammar.ebnf");
            std::fs::write(&output_path, output)?;
            0
        }
        CommandKind::Test(mut command) => {
            command.target = AmberCompiler::target_for_execution(resolve_command_target(command.target, cli.target));
            testing::handle_test(command)?
        }
    };

    std::process::exit(exit_code);
}

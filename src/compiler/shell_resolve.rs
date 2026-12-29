use super::AmberCompiler;
use crate::utils::ShellType;
use std::env;
use std::process::Command;

impl AmberCompiler {
    // On Windows, look for `bash.exe` on PATH.
    #[cfg(windows)]
    pub fn find_shell(_target: Option<ShellType>) -> Option<Command> {
        if let Ok(shell) = env::var("AMBER_SHELL") {
            return Some(Command::new(shell));
        }

        let mut fallback = None;
        if let Some(paths) = env::var_os("PATH") {
            for path in env::split_paths(&paths) {
                let candidate = path.join("bash.exe");
                if candidate.exists() {
                    if fallback.is_none() {
                        fallback = Some(candidate.clone());
                    }
                    let candidate_lower = candidate
                        .to_string_lossy()
                        .to_lowercase()
                        .replace('/', "\\");
                    if !candidate_lower.contains("\\windows\\system32\\")
                        && !candidate_lower.contains("\\windowsapps\\")
                    {
                        return Some(Command::new(candidate));
                    }
                }
            }
        }
        fallback.map(Command::new)
    }

    /// Return bash command. In some situations, mainly for testing purposes, this can return a command, for example, containerized execution which is not bash but behaves like bash.
    #[cfg(not(windows))]
    pub fn find_shell(target: Option<ShellType>) -> Option<Command> {
        if env::var("AMBER_TEST_STRATEGY").is_ok_and(|value| value == "docker") {
            let mut command = Command::new("docker");
            let args_string = env::var("AMBER_TEST_ARGS")
                .expect("Please pass docker arguments in AMBER_TEST_ARGS environment variable.");
            let mut args: Vec<&str> = args_string.split_whitespace().collect();
            if args.first() == Some(&"exec") && !args.contains(&"-i") {
                // `docker exec` needs `-i` to pass piped stdin through to interactive Amber input tests.
                args.insert(1, "-i");
            }
            command.args(args);
            Some(command)
        } else {
            Self::runtime_shell_command(env::var("AMBER_SHELL").ok(), target).map(Command::new)
        }
    }

    pub fn resolve_target_shell(target: Option<ShellType>) -> ShellType {
        Self::resolve_target_shell_for_tests(target, env::var("AMBER_TEST_TARGET").ok())
    }

    /// Test runs can force a compiler target that differs from the runtime shell.
    fn resolve_target_shell_for_tests(
        target: Option<ShellType>,
        test_target: Option<String>,
    ) -> ShellType {
        if let Some(target) = target.or_else(|| test_target.map(|target| target.parse().unwrap())) {
            return target;
        }
        if let Ok(shell) = env::var("AMBER_SHELL") {
            if let Some(target) = Self::target_from_shell_path(&shell) {
                return target;
            }
        }

        #[cfg(not(windows))]
        {
            Self::find_runtime_shell_name()
                .as_deref()
                .and_then(Self::target_from_shell_path)
                .unwrap_or(ShellType::BashModern)
        }

        #[cfg(windows)]
        {
            ShellType::BashModern
        }
    }

    /// Returns the target for code that is executed right away on this machine.
    ///
    /// The shell is asked for its version if the target would be the default Bash one,
    /// because the Bash that comes with macOS is 3.2.
    pub fn target_for_execution(target: Option<ShellType>) -> Option<ShellType> {
        if target.is_some()
            || env::var_os("AMBER_TEST_TARGET").is_some()
            || Self::resolve_target_shell(None) != ShellType::BashModern
        {
            return target;
        }
        let output = Self::find_shell(None)?
            .env_remove("BASH_ENV")
            .args(["-c", r#"echo "${BASH_VERSINFO[0]} ${BASH_VERSINFO[1]}""#])
            .output()
            .ok()?;
        Self::is_legacy_bash_version(&String::from_utf8_lossy(&output.stdout))
            .then_some(ShellType::BashLegacy)
    }

    /// Checks if a `<major> <minor>` Bash version is older than 4.3.
    pub(crate) fn is_legacy_bash_version(version: &str) -> bool {
        let mut parts = version.split_whitespace().map(str::parse::<u32>);
        match (parts.next(), parts.next()) {
            (Some(Ok(major)), Some(Ok(minor))) => (major, minor) < (4, 3),
            _ => false,
        }
    }

    pub(crate) fn target_from_shell_path(shell: &str) -> Option<ShellType> {
        let shell = shell.to_ascii_lowercase();
        if shell.contains("zsh") {
            Some(ShellType::Zsh)
        } else if shell.contains("ksh") {
            Some(ShellType::Ksh)
        } else if shell.contains("bash") {
            Some(ShellType::BashModern)
        } else {
            None
        }
    }

    #[cfg(not(windows))]
    fn find_runtime_shell_name() -> Option<String> {
        ["bash", "zsh", "ksh"]
            .into_iter()
            .find(|shell| {
                env::var_os("PATH").is_some_and(|paths| {
                    env::split_paths(&paths).any(|path| path.join(shell).is_file())
                })
            })
            .map(String::from)
    }

    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) fn runtime_shell_command(
        shell: Option<String>,
        target: Option<ShellType>,
    ) -> Option<String> {
        if let Some(shell) = shell {
            Some(shell)
        } else if let Some(target) = target {
            Some(target.family_name().to_string())
        } else {
            #[cfg(not(windows))]
            {
                Self::find_runtime_shell_name()
            }

            #[cfg(windows)]
            {
                Some("bash.exe".to_string())
            }
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    // The variables of the process are shared with the other tests, so nothing here changes them

    #[test]
    fn resolve_target_shell_uses_test_target_when_target_is_missing() {
        assert_eq!(
            AmberCompiler::resolve_target_shell_for_tests(None, Some("bash-3.2".to_string())),
            ShellType::BashLegacy
        );
    }

    #[test]
    fn resolve_target_shell_keeps_explicit_target_over_test_target() {
        assert_eq!(
            AmberCompiler::resolve_target_shell_for_tests(
                Some(ShellType::Zsh),
                Some("bash-3.2".to_string())
            ),
            ShellType::Zsh
        );
    }
}

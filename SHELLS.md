# Shell compatibility

Amber compiles to one of four targets (`--target`): `bash-4.3` (alias `bash`), `bash-3.2`, `zsh` and `ksh`. This page lists which shells can run that output today. It was measured by running the whole test suite with each shell:

```sh
AMBER_SHELL=/usr/bin/<shell> AMBER_TEST_TARGET=<target> cargo test --all-targets --all-features
```

The suite has 982 tests. The ones that run the compiled script are `validity` (344) and `stdlib` (130); the rest check parsing, errors and generated code, so they pass whatever the shell is.

| Shell | Version tested | Target | Result | Notes |
|---|---|---|---|---|
| bash | 5.2.21 | `bash-4.3` | ✅ 981 / 982 | The one failure is `env_is_root`, which fails only when the tests run as root. |
| bash | 5.2.21 | `bash-3.2` | ✅ 981 / 982 | Same as above. |
| zsh | 5.9 | `zsh` | ✅ 981 / 982 | Same as above. |
| ksh93 | 93u+m/1.0.8 | `ksh` | ⚠️ 971 / 982 | 5 stale snapshots (#1224), `array_sort` / `array_sorted` (#1225), `env_input_confirm` (#1226), `unused_variables_subprocess` snapshot (#1224), `env_is_root` (root only) and `fs_temp_dir_create_auto_delete_all` (auto-delete is turned off on ksh on purpose). |
| mksh | R59 | `ksh` | ❌ 790 / 982 | 89 of 344 `validity` and 89 of 130 `stdlib` tests fail. The `ksh` target is written for ksh93, and mksh lacks some of the ksh93 features it uses. |
| dash | 0.5.12 | none | ❌ | Not POSIX: only scripts without arrays or conditions run. Arrays stop at `Syntax error: "(" unexpected`, and comparisons at `[[: not found`. |
| BusyBox ash | 1.36.1 | none | ❌ | Same as dash: arrays stop at `syntax error: unexpected "("`. |
| fish | — | none | ❌ | Not a POSIX shell, so generated scripts can't run. Not tested. |

## POSIX `sh` and dash

There's no POSIX target yet. Every target uses arrays and `[[ ]]`, and POSIX `sh` has neither, so scripts that use them fail on dash, BusyBox ash or any `/bin/sh` that isn't bash. Run generated scripts with bash, zsh or ksh93, and keep the shebang Amber writes.

The tests above were run on Ubuntu 24.04 with the distribution's packages (`apt install zsh ksh mksh dash busybox`).

use crate::modules::block::Block;
use crate::modules::statement::stmt::StmtType;
use crate::translate::fragments::raw::RawFragment;
use heraclitus_compiler::prelude::*;

/// Returns the text of the `///` comment at the top of a script.
///
/// A comment directly above the next statement documents that statement, so it is not the
/// description of the script.
fn find_script_description(tokens: &[Token]) -> Option<String> {
    let mut tokens = tokens
        .iter()
        .filter(|token| !token.word.starts_with('\n'))
        // Skip the shebang and regular comments, such as a license
        .skip_while(|token| token.word.starts_with("//") && !token.word.starts_with("///"))
        .peekable();
    let mut lines = vec![];
    let mut last_row = None;
    while let Some(token) = tokens.peek() {
        let is_next_row = last_row.map_or(true, |row| token.pos.0 == row + 1);
        let Some(line) = token.word.strip_prefix("///").filter(|_| is_next_row) else {
            if is_next_row {
                return None;
            }
            break;
        };
        lines.push(line.strip_prefix(' ').unwrap_or(line).trim_end());
        last_row = Some(token.pos.0);
        tokens.next();
    }
    let description = lines.join("\n");
    let description = description.trim_matches('\n');
    (!description.is_empty()).then(|| description.to_string())
}

/// Generates the code that prints the description of the script when its first argument is
/// `--help`. It has to run before any other code of the script, so a script that mentions
/// `--help` in its code is left alone, because it prints its own help.
pub fn gen_script_help(block: &Block, tokens: &[Token]) -> Option<RawFragment> {
    let has_main = block
        .statements
        .iter()
        .any(|statement| matches!(statement.value, Some(StmtType::Main(_))));
    let has_own_help = tokens
        .iter()
        .any(|token| !token.word.starts_with("//") && token.word.contains("--help"));
    if !has_main || has_own_help {
        return None;
    }
    let description = find_script_description(tokens)?.replace('\'', r"'\''");
    Some(RawFragment::new(&format!(
        "if [ \"${{1-}}\" = \"--help\" ]; then\n    printf '%s\\n' '{description}'\n    exit 0\nfi"
    )))
}

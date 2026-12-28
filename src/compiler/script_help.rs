use crate::compiler::SourcePath;
use crate::modules::block::Block;
use crate::modules::statement::stmt::StmtType;
use crate::translate::fragments::raw::RawFragment;
use crate::utils::metadata::ParserMetadata;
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

/// Checks if the script or a file that it imports mentions `--help` outside of a comment
fn has_own_help(meta: &ParserMetadata) -> bool {
    let is_in_script = meta
        .context
        .expr
        .iter()
        .any(|token| !token.word.starts_with("//") && token.word.contains("--help"));
    is_in_script
        || meta
            .import_cache
            .files
            .iter()
            // The first file is the script. The standard library does not read the arguments.
            .skip(1)
            .filter(|file| !matches!(file.path, SourcePath::StdLib(_)))
            .filter_map(|file| file.code.as_deref())
            .flat_map(str::lines)
            .any(|line| !line.trim_start().starts_with("//") && line.contains("--help"))
}

/// Generates the code that prints the description of the script when its first argument is
/// `--help`. It has to run before any other code of the script, so a script that mentions
/// `--help` in its code is left alone, because it prints its own help.
pub fn gen_script_help(block: &Block, meta: &ParserMetadata) -> Option<RawFragment> {
    let has_main = block
        .statements
        .iter()
        .any(|statement| matches!(statement.value, Some(StmtType::Main(_))));
    if !has_main || has_own_help(meta) {
        return None;
    }
    let description = find_script_description(&meta.context.expr)?.replace('\'', r"'\''");
    Some(RawFragment::new(&format!(
        "if [ \"${{1-}}\" = \"--help\" ]; then\n    printf '%s\\n' '{description}'\n    exit 0\nfi"
    )))
}

use std::path::PathBuf;
use walkdir::WalkDir;

/// Adds all amber files (.ab extension) from the directory to the vector. The search is recursive.
///
/// * `dir` Directory to search
/// * `files` Vector to add results to
pub fn find_amber_files(dir: &PathBuf, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if !dir.is_dir() {
        return Ok(())
    }

    for entry in WalkDir::new(dir).follow_links(true) {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() {
            if let Some(ext) = path.extension() {
                if ext == "ab" {
                    files.push(path.to_path_buf());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_amber_files_checks_directories_and_extensions() {
        let dir = tempfile::tempdir().expect("Failed to create a directory");
        let script = dir.path().join("nested").join("script.ab");
        std::fs::create_dir(dir.path().join("nested")).expect("Failed to create a directory");
        for path in [&script, &dir.path().join("README"), &dir.path().join("script.sh")] {
            std::fs::write(path, "").expect("Failed to write a file");
        }

        let mut files = vec![];
        find_amber_files(&dir.path().to_path_buf(), &mut files).expect("Failed to list the files");
        assert_eq!(files, vec![script.clone()]);

        // A file is not a directory to search
        let mut files = vec![];
        find_amber_files(&script, &mut files).expect("Failed to list the files");
        assert!(files.is_empty());
    }
}

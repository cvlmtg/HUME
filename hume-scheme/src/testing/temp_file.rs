//! A temporary file that removes itself.

use std::io;
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use super::string_literal;

/// A path in the temporary directory that names a test and the process. No
/// file is there when the guard is made, and none is left when it is dropped.
pub(crate) struct TempFile(PathBuf);

impl TempFile {
    pub(crate) fn new(test: &str) -> Self {
        let path = env::temp_dir().join(format!("hume-scheme-{test}-{}", process::id()));
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                panic!("{}: {error}", path.display())
            }
            _ => Self(path),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// The path as text.
    pub(crate) fn text(&self) -> &str {
        self.0.to_str().expect("the temporary directory is UTF-8")
    }

    /// The path as a Scheme string literal.
    pub(crate) fn literal(&self) -> String {
        string_literal(self.text())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

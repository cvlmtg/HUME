//! The scripts of the languages of many files opened at once, for
//! `benches/language_scripts.rs`.

use std::path::{Path, PathBuf};

use hume_platform::dirs::Dirs;

use super::{assert_setup_clean, headless_editor_on};
use crate::cli::ConfigSource;
use crate::editor::Editor;

/// Which scripts the languages of a [`LanguageScriptsBench`] have.
#[derive(Clone, Copy)]
pub enum ScriptsPresent {
    /// Neither `languages/` directory exists.
    None,
    /// HUME's `languages/`.
    Shipped,
    /// HUME's, and a user's with a script for CSS.
    ShippedAndUser,
}

/// The directories and files of a session opened on many files of one
/// language.
pub struct LanguageScriptsBench {
    files: Vec<PathBuf>,
    dirs: Dirs,
}

/// A session with its files open and their languages' events queued.
pub struct OpenedFiles(Editor);

impl LanguageScriptsBench {
    /// `count` files named `*.<extension>` under `root`, after one of no
    /// language, which the session focuses. The runtime directory is a copy
    /// of HUME's Scheme with the scripts `present` names.
    ///
    /// # Panics
    /// Panics if a file cannot be written, or a session on them logs an error
    /// or gives a CSS buffer another `word-chars` or `indent-width` than
    /// `present` sets.
    pub fn new(root: &Path, count: usize, extension: &str, present: ScriptsPresent) -> Self {
        let hume = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("hume-editor sits under the workspace root")
            .join("runtime");
        let runtime = root.join("runtime");
        copy_files(&hume.join("scheme"), &runtime.join("scheme"));
        copy_files(
            &hume.join("scheme/languages"),
            &runtime.join("scheme/languages"),
        );
        let config = root.join("config");
        std::fs::create_dir_all(&config).expect("the config dir is made");
        let (shipped, user) = match present {
            ScriptsPresent::None => (false, false),
            ScriptsPresent::Shipped => (true, false),
            ScriptsPresent::ShippedAndUser => (true, true),
        };
        if shipped {
            copy_files(&hume.join("languages"), &runtime.join("languages"));
        }
        if user {
            let languages = config.join("languages");
            std::fs::create_dir_all(&languages).expect("the languages dir is made");
            std::fs::write(
                languages.join("css.scm"),
                r#"(set-buffer-option! (language-script-buffer) "indent-width" 2)"#,
            )
            .expect("the user's script is written");
        }
        let names = std::iter::once("focused".to_owned())
            .chain((0..count).map(|n| format!("file_{n}.{extension}")));
        let files = names
            .map(|name| {
                let file = root.join(name);
                std::fs::write(&file, "a { margin: -4px; }\n").expect("the bench file is written");
                file
            })
            .collect();
        let bench = Self {
            files,
            dirs: Dirs {
                config: Some(config),
                data: Some(root.join("data")),
                runtime: Some(runtime),
                ..Dirs::none()
            },
        };

        let mut opened = bench.open();
        opened.settle();
        assert_setup_clean(&opened.0);
        let css = extension == "css";
        let expected = ((css && shipped).then_some("-"), (css && user).then_some(2));
        let matching = opened
            .0
            .state
            .buffers
            .iter()
            .filter(|(_, buffer)| buffer.language.is_some())
            .filter(|(_, buffer)| {
                let set = &buffer.overrides;
                (set.word_chars.as_deref(), set.indent_width) == expected
            })
            .count();
        assert_eq!(matching, count, "each file's language ran its scripts");
        bench
    }

    /// Opens the files, up to where their languages' scripts would run.
    ///
    /// # Panics
    /// Panics if the editor cannot start.
    pub fn open(&self) -> OpenedFiles {
        let files: Vec<&Path> = self.files.iter().map(PathBuf::as_path).collect();
        OpenedFiles(headless_editor_on(
            &files,
            self.dirs.clone(),
            ConfigSource::Default,
        ))
    }
}

impl OpenedFiles {
    /// Detects the languages and runs what they queue.
    pub fn settle(&mut self) {
        self.0.settle();
    }
}

/// Copies the files directly in `from` into `to`, which it makes.
fn copy_files(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("the copy's dir is made");
    for entry in std::fs::read_dir(from).expect("the source dir is read") {
        let entry = entry.expect("the source dir's entry is read");
        if entry.file_type().expect("the entry has a type").is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name())).expect("the file is copied");
        }
    }
}

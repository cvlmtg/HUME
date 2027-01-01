// core:paths: end-to-end plugin tests.
//
// Loads the real plugin from the repo's `runtime/` tree and opens files of a
// small project: HUME's working directory is its root, and the buffer's file
// sits in its `docs/` folder.

use super::*;

/// An editor with `core:paths` loaded, working in the project `<tmp>/`:
///
/// ```text
/// main.rs           "fn main() {}\nlet x;\nend\n"
/// src/lib.rs, src/.hidden, src/bin/run.rs
/// docs/guide.txt    "guide\n"
/// docs/notes/todo.txt   "todo\n"
/// docs/img/logo.png
/// ```
struct Project {
    ed: Editor,
    /// The project's folder, with its symlinks resolved.
    root: PathBuf,
    tmp: tempfile::TempDir,
    _dirs: RealRuntimeDirs,
}

fn project() -> Project {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap().join("project");
    write_files(
        &root,
        &[
            ("main.rs", "fn main() {}\nlet x;\nend\n"),
            ("src/lib.rs", ""),
            ("src/.hidden", ""),
            ("src/bin/run.rs", ""),
            ("docs/guide.txt", "guide\n"),
            ("docs/img/logo.png", ""),
            ("docs/notes/todo.txt", "todo\n"),
        ],
    );
    let (mut ed, dirs) = setup_with_init(tmp.path(), "(load-plugin! \"core:paths\")");
    ed.state
        .set_cwd(&AbsolutePath::from_path(&root, &test_cwd()).unwrap())
        .unwrap();
    ed.state
        .config
        .languages
        .register_identity("rust", &["rs"], &[], &[])
        .unwrap();
    Project {
        ed,
        root,
        tmp,
        _dirs: dirs,
    }
}

impl Project {
    /// Writes `marked`'s text to `<root>/<name>`, opens it and selects as
    /// `marked` marks it.
    fn open(&mut self, name: &str, marked: &str) {
        let (text, _) = test_fixtures::testing::parse_state(marked);
        open_in(&mut self.ed, &self.root, name, &text.to_string());
        self.ed.settle();
        select_marked(&mut self.ed, marked);
    }

    /// Opens `marked`'s text in a buffer with no file, and selects as
    /// `marked` marks it.
    fn open_unsaved(&mut self, marked: &str) {
        let (text, _) = test_fixtures::testing::parse_state(marked);
        open_other_buffer(&mut self.ed, &text.to_string());
        self.ed.settle();
        select_marked(&mut self.ed, marked);
    }

    /// The project's `file` as a `~/` path. It climbs from the home folder to
    /// the filesystem's root, so a test reads nothing the home folder holds.
    fn home_path(&self, file: &str) -> String {
        let home = hume_platform::dirs::home_dir().expect("a home folder");
        let depth = home.canonicalize().unwrap().components().count() - 1;
        let path = self.root.join(file);
        let below_root = path.strip_prefix("/").unwrap().display();
        format!("~/{}{below_root}", "../".repeat(depth))
    }

    /// Writes an empty file at each of `files`, making the folders it names.
    fn write(&self, files: &[&str]) {
        write_empty_files(&self.root, files);
    }
}

mod completion;
mod follow_link;

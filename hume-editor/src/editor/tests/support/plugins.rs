//! Loading plugins from the repository's `runtime/`.

use std::path::PathBuf;

use hume_platform::dirs::Dirs;

use super::{TEST_PRELUDE, init_host};
use crate::editor::Editor;

/// The repo's real on-disk `runtime/` directory.
pub(in crate::editor::tests) fn repo_runtime_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("runtime")
}

/// No directory resolved, and the test process's own `PATH`: what a session
/// started from the test process runs programs with.
pub(in crate::editor::tests) fn process_dirs() -> Dirs {
    Dirs {
        search_path: std::env::var_os("PATH"),
        ..Dirs::none()
    }
}

/// A session whose only directory is the repo's real `runtime/`, enough for
/// a read-only load of a bundled theme.
pub(in crate::editor::tests) fn repo_runtime_dirs() -> Dirs {
    Dirs {
        runtime: Some(repo_runtime_dir()),
        ..Dirs::none()
    }
}

/// Load `init_src` into `ed`, pointing its runtime directory at the repo's
/// real `runtime/` dir (so the real shipped plugin sources and catalogs are
/// used) and its data directory at `<data_dir>/hume`.
pub(in crate::editor::tests) fn load_with_init(
    ed: &mut Editor,
    data_dir: &std::path::Path,
    init_src: &str,
) {
    load_with_init_in_runtime(ed, &repo_runtime_dir(), data_dir, init_src);
}

/// [`load_with_init`] against an explicit runtime directory, for a test
/// that fabricates part of the runtime (e.g. the `core:lsp-install` source catalog).
pub(in crate::editor::tests) fn load_with_init_in_runtime(
    ed: &mut Editor,
    runtime_dir: &std::path::Path,
    data_dir: &std::path::Path,
    init_src: &str,
) {
    let config_tmp = tempfile::tempdir().unwrap();
    let hume_config = config_tmp.path().join("hume");
    std::fs::create_dir_all(&hume_config).unwrap();
    std::fs::write(
        hume_config.join("init.scm"),
        format!("{TEST_PRELUDE} {init_src}"),
    )
    .unwrap();
    // `(data-dir)` is canonicalized only when the directory exists, and the
    // tests compare against `canonical_data_dir`.
    std::fs::create_dir_all(data_dir.join("hume")).unwrap();

    ed.state.dirs = Dirs {
        config: Some(hume_config),
        data: Some(data_dir.join("hume")),
        state: None,
        runtime: Some(runtime_dir.to_path_buf()),
        tmp: None,
        home: None,
        search_path: ed.state.dirs.search_path.clone(),
    };
    ed.init_scripting(ed.read_config(), &mut Default::default());
    activate_asked(ed);
    // `config_tmp` is deleted on return, so a later `:reload-config` has to
    // find no config directory rather than a dangling one.
    ed.state.dirs.config = None;
}

/// Load the real `core:plum` plugin and its `core:stdlib` dependency, with
/// `init_src` evaluated first, e.g. the `load-plugin!` lines of the plugins
/// PLUM is to manage, and `config` as `core:plum`'s `#:config`.
pub(in crate::editor::tests) fn load_plum_with(
    ed: &mut Editor,
    data_dir: &std::path::Path,
    init_src: &str,
    config: Option<&str>,
) {
    load_with_init(ed, data_dir, &plum_init_source(init_src, config));
}

/// The `init.scm` [`load_plum_with`] loads.
pub(in crate::editor::tests) fn plum_init_source(init_src: &str, config: Option<&str>) -> String {
    format!(
        "{init_src}\n(load-plugin! \"core:stdlib\")\n{}\n\
         (activate-after-init! \"core:plum\" \"grammars.scm\")\n\
         (activate-after-init! \"core:plum\" \"themes.scm\")",
        eager_load_source("core:plum", config)
    )
}

/// The source that loads `plugin`, with `config` as the source of its
/// `#:config` value, and asks for its main entry to be activated once the
/// source has been evaluated.
pub(in crate::editor::tests) fn eager_load_source(plugin: &str, config: Option<&str>) -> String {
    let config = config.map(|c| format!(" #:config {c}")).unwrap_or_default();
    format!("(load-plugin! \"{plugin}\"{config})\n(activate-after-init! \"{plugin}\" #f)")
}

/// Activates on `host` the entry `file` of `plugin`, its main entry for
/// `None`, as the entry's first trigger would, and applies the effects its
/// body queued. Panics when the run itself fails; a body that raises is
/// left as a message of `host`, as in a session.
pub(in crate::editor::tests) fn activate_entry_on(
    ed: &mut Editor,
    host: &mut hume_scripting::SchemeHost,
    plugin: &str,
    file: Option<&str>,
) {
    use hume_scripting::attribution::{EntryFile, EntryId, PluginId};
    let plugin = PluginId::parse(plugin).expect("a valid plugin id");
    let id = match file {
        Some(file) => EntryId::new(plugin, EntryFile::parse(file).expect("a valid entry file")),
        None => EntryId::main(plugin),
    };
    let effects = {
        let mut ih = init_host!(ed);
        host.activate_plugin_inline(&id, 10_000, &mut ih)
    }
    .expect("the activation runs");
    ed.apply_script_effects(effects);
}

/// Activates on `host` each entry the source just evaluated asked for with
/// `activate-after-init!`, in the order asked.
pub(in crate::editor::tests) fn activate_asked_on(
    ed: &mut Editor,
    host: &mut hume_scripting::SchemeHost,
) {
    use hume_scripting::ScriptValue;
    let asked = {
        let mut ih = init_host!(ed);
        let asked = host
            .eval_source_for_value(
                "(let ((asked (reverse test-activations))) (set! test-activations '()) asked)",
                &mut ih,
            )
            .expect("the prelude defines test-activations");
        host.read_for_test(&asked)
    };
    let ScriptValue::List(asked) = asked else {
        panic!("test-activations is a list");
    };
    for entry in asked {
        match entry {
            ScriptValue::List(entry) => match entry.as_slice() {
                [ScriptValue::String(plugin), ScriptValue::String(file)] => {
                    activate_entry_on(ed, host, plugin, Some(file));
                }
                [ScriptValue::String(plugin), ScriptValue::Bool(false)] => {
                    activate_entry_on(ed, host, plugin, None);
                }
                other => panic!("activate-after-init! takes a plugin and an entry: {other:?}"),
            },
            other => panic!("activate-after-init! takes a plugin and an entry: {other:?}"),
        }
    }
}

/// [`activate_asked_on`] the host `ed` holds, then reports the messages the
/// activations left.
pub(in crate::editor::tests) fn activate_asked(ed: &mut Editor) {
    let mut host = ed
        .scripting
        .take()
        .expect("the editor has a scripting host");
    activate_asked_on(ed, &mut host);
    ed.scripting = Some(host);
    ed.flush_script_messages();
}

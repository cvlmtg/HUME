//! Platform-aware base directory resolution for HUME.
//!
//! Follows XDG Base Directory conventions on Unix and macOS. On Windows:
//! - Config lives under `%APPDATA%\hume\` (Roaming: syncs across domain machines,
//!   appropriate for user-edited config files).
//! - Data lives under `%LOCALAPPDATA%\hume\` (Local: machine-specific, appropriate
//!   for plugin binaries and caches that must not roam between machines).
//! - State shares the data directory, as Neovim's does there.
//!
//! All resolvers return `Option<PathBuf>`: `None` means the platform-specific
//! env vars are unset (no silent fallback to `.config/hume` or `.local/share/hume`).
//! Callers decide how to handle the missing directory: PLUM disables itself,
//! `init.scm` loading is skipped, etc. Fail-fast over silent-wrong.

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};

use crate::path::{AbsolutePath, repository_reach};

fn env_var(key: &str) -> Option<String> {
    env::var(key).ok()
}

/// The base directories a session works from, and the `PATH` it runs programs
/// from, resolved once at startup.
///
/// Consumers read them from here rather than the process environment, so a
/// test builds a `Dirs` with explicit paths and never mutates global env.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dirs {
    /// `$XDG_CONFIG_HOME/hume/`, else `$HOME/.config/hume/` (Unix and macOS);
    /// `%APPDATA%\hume\` (Windows). `None` when those variables are unset.
    pub config: Option<PathBuf>,
    /// `$XDG_DATA_HOME/hume/`, else `$HOME/.local/share/hume/` (Unix and
    /// macOS); `%LOCALAPPDATA%\hume\`, falling back to `%APPDATA%\hume\`
    /// (Windows). `None` when those variables are unset, which disables
    /// features that need on-disk storage (PLUM install, user plugins,
    /// third-party theme installs).
    pub data: Option<PathBuf>,
    /// `$XDG_STATE_HOME/hume/`, else `$HOME/.local/state/hume/` (Unix and
    /// macOS); the data directory (Windows). Holds what should outlive a
    /// session but is not worth carrying to another machine, such as saved
    /// undo history. `None` when those variables are unset.
    pub state: Option<PathBuf>,
    /// Where core plugins, themes and docs live; see `runtime_dir_with` for
    /// the search order. `None` when no candidate exists.
    pub runtime: Option<PathBuf>,
    /// Where `:tutor` writes its editable copy of the lesson.
    pub tmp: Option<PathBuf>,
    /// The user's home directory, as [`home_dir`] finds it. `None` when it
    /// is unset or relative.
    pub home: Option<PathBuf>,
    /// `PATH` as the session started with it: every spawned child gets it, and
    /// a program named without a directory is looked up on it. `None` when
    /// `PATH` is unset, which a child then is too.
    pub search_path: Option<OsString>,
}

/// Why the resolved directories cannot be used.
#[derive(Debug, PartialEq, Eq)]
pub enum DirsError {
    /// The runtime dir is the data dir, so the bundled `plugins/core/` and
    /// `themes/` would read as user-installed ones.
    RuntimeIsDataDir(PathBuf),
    /// The config, data, state or runtime dir is not absolute, so the folder
    /// HUME was started in would decide which Scheme it runs.
    Relative(PathBuf),
    /// A directory could not be made absolute against the startup working
    /// directory (see [`crate::path::absolute()`]).
    Unresolvable {
        dir: PathBuf,
        kind: std::io::ErrorKind,
    },
}

impl std::fmt::Display for DirsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RuntimeIsDataDir(dir) => write!(
                f,
                "the runtime directory {} is also the data directory; \
                 set HUME_RUNTIME to a separate copy of runtime/",
                dir.display()
            ),
            Self::Relative(dir) => write!(
                f,
                "the directory {} is relative; set the variable it comes from \
                 (such as XDG_CONFIG_HOME or HUME_RUNTIME) to an absolute path",
                dir.display()
            ),
            Self::Unresolvable { dir, kind } => write!(f, "{}: {kind}", dir.display()),
        }
    }
}

impl std::error::Error for DirsError {}

impl Dirs {
    /// Resolve every directory from the process environment and the
    /// executable. `cwd` is the startup working directory a relative temp
    /// directory is pinned to.
    pub fn from_env(cwd: &std::path::Path) -> Result<Self, DirsError> {
        Self::resolve(
            env_var,
            env::current_exe().ok(),
            Some(cwd.to_path_buf()),
            env::temp_dir(),
            env::var_os("PATH"),
        )
    }

    /// The pure form of [`Self::from_env`]. A relative `TMPDIR` is made
    /// absolute against `cwd` here, once, so it keeps naming the same place
    /// after the working directory moves. Without a `cwd` there is nothing to
    /// join onto and it stays as given.
    ///
    /// A relative config, data, state or runtime dir is an error, and so is a
    /// runtime dir that is the data dir, spelled alike or through a symlink.
    fn resolve(
        env: impl Fn(&str) -> Option<String>,
        exe: Option<PathBuf>,
        cwd: Option<PathBuf>,
        tmp: PathBuf,
        search_path: Option<OsString>,
    ) -> Result<Self, DirsError> {
        let tmp = match &cwd {
            Some(cwd) => crate::path::absolute(&tmp, cwd).map_err(|e| DirsError::Unresolvable {
                dir: tmp,
                kind: e.kind(),
            })?,
            None => tmp,
        };
        let absolute = |dir: PathBuf| {
            if dir.is_absolute() {
                Ok(dir)
            } else {
                Err(DirsError::Relative(dir))
            }
        };
        let dirs = Self {
            config: config_dir_with(&env).map(absolute).transpose()?,
            data: data_dir_with(&env).map(absolute).transpose()?,
            state: state_dir_with(&env).map(absolute).transpose()?,
            runtime: runtime_dir_with(&env, exe.as_deref())
                .map(absolute)
                .transpose()?,
            tmp: Some(tmp),
            home: home_dir_with(&env).filter(|home| home.is_absolute()),
            search_path,
        };
        if let (Some(runtime), Some(data)) = (&dirs.runtime, &dirs.data)
            && (runtime == data
                || matches!(
                    (runtime.canonicalize(), data.canonicalize()),
                    (Ok(r), Ok(d)) if r == d
                ))
        {
            return Err(DirsError::RuntimeIsDataDir(runtime.clone()));
        }
        Ok(dirs)
    }

    /// No directory resolved and no `PATH`: scripting runs without a runtime,
    /// data, config or temp directory.
    pub const fn none() -> Self {
        Self {
            config: None,
            data: None,
            state: None,
            runtime: None,
            tmp: None,
            home: None,
            search_path: None,
        }
    }

    /// Whether `place`, a folder or a file, is in a folder HUME runs its own
    /// code from: the config, data and runtime directories with all they
    /// hold ([`Self::holds`]), and each canonical folder `also_own` holds
    /// for, down to a git repository. The folder of a config file in use is
    /// one: `--config` can put that file in a folder that holds other
    /// people's code. `place` counts as given and with its symlinks
    /// resolved.
    pub fn holds_own_code(
        &self,
        also_own: impl Fn(&AbsolutePath) -> bool,
        place: &AbsolutePath,
    ) -> bool {
        if self.holds_as_given(place) {
            return true;
        }
        let resolved = place.resolve().ok();
        self.holds_resolved(place, resolved.as_ref())
            || resolved.is_some_and(|at| repository_reach(at).any(|at| also_own(&at)))
    }

    /// Whether `place`, a folder or a file, is in the config, data or
    /// runtime directory, each as given and with its symlinks resolved.
    pub fn holds(&self, place: &AbsolutePath) -> bool {
        self.holds_as_given(place) || self.holds_resolved(place, None)
    }

    /// The directories that hold only HUME's own code.
    fn dedicated(&self) -> impl Iterator<Item = &PathBuf> {
        [&self.config, &self.data, &self.runtime]
            .into_iter()
            .flatten()
    }

    /// Whether `place` is in one of [`Self::dedicated`] as written, which
    /// reads nothing from disk.
    fn holds_as_given(&self, place: &AbsolutePath) -> bool {
        self.dedicated().any(|dir| place.starts_with(dir))
    }

    /// Whether `resolved`, `place` with its symlinks resolved, is in one of
    /// [`Self::dedicated`], or either is in one with its symlinks resolved.
    fn holds_resolved(&self, place: &AbsolutePath, resolved: Option<&AbsolutePath>) -> bool {
        let resolved_in = |dir: &Path| resolved.is_some_and(|at| at.starts_with(dir));
        self.dedicated().any(|dir| {
            resolved_in(dir)
                || AbsolutePath::canonicalize(dir)
                    .is_ok_and(|dir| place.starts_with(&dir) || resolved_in(&dir))
        })
    }
}

#[cfg(windows)]
fn config_dir_with(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    env("APPDATA").map(|base| PathBuf::from(base).join("hume"))
}

#[cfg(not(windows))]
fn config_dir_with(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    xdg_dir_with(env, "XDG_CONFIG_HOME", ".config")
}

#[cfg(windows)]
fn data_dir_with(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    // Prefer LOCALAPPDATA (machine-local) for plugin binaries and caches;
    // roaming them via APPDATA across domain machines risks arch mismatches
    // and stale paths. Fall back to APPDATA in environments where LOCALAPPDATA
    // is not populated (stripped CI images, some service accounts).
    env("LOCALAPPDATA")
        .or_else(|| env("APPDATA"))
        .map(|base| PathBuf::from(base).join("hume"))
}

#[cfg(not(windows))]
fn data_dir_with(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    xdg_dir_with(env, "XDG_DATA_HOME", ".local/share")
}

#[cfg(windows)]
fn state_dir_with(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    data_dir_with(env)
}

#[cfg(not(windows))]
fn state_dir_with(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    xdg_dir_with(env, "XDG_STATE_HOME", ".local/state")
}

/// `$<xdg_var>/hume`, or `$HOME/<home_default>/hume` when `xdg_var` is unset
/// or empty.
#[cfg(not(windows))]
fn xdg_dir_with(
    env: impl Fn(&str) -> Option<String>,
    xdg_var: &str,
    home_default: &str,
) -> Option<PathBuf> {
    env(xdg_var)
        .filter(|base| !base.is_empty())
        .map(PathBuf::from)
        .or_else(|| env("HOME").map(|home| PathBuf::from(home).join(home_default)))
        .map(|base| base.join("hume"))
}

/// Returns the current user's home directory, if it can be resolved.
///
/// - Unix / macOS: `$HOME`
/// - Windows: `%USERPROFILE%`, falling back to `%HOMEDRIVE%%HOMEPATH%`
///
/// Returns `None` if the relevant env vars are unset.  Callers that need a
/// home directory for path expansion should treat `None` as "leave literal"
/// rather than silently falling back to a relative path.
pub fn home_dir() -> Option<PathBuf> {
    home_dir_with(env_var)
}

#[cfg(not(windows))]
fn home_dir_with(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    env("HOME").map(PathBuf::from)
}

#[cfg(windows)]
fn home_dir_with(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    // USERPROFILE is set in every modern Windows session and is the canonical
    // home directory.  HOMEDRIVE+HOMEPATH is the legacy fallback used by older
    // tools and stripped service-account environments.
    env("USERPROFILE")
        .or_else(|| match (env("HOMEDRIVE"), env("HOMEPATH")) {
            (Some(d), Some(p)) => Some(format!("{d}{p}")),
            _ => None,
        })
        .map(PathBuf::from)
}

/// Returns the runtime directory for HUME, if one can be found.
///
/// Search order:
/// 1. `HUME_RUNTIME` environment variable (dev escape hatch; not existence-checked,
///    and returned as given: [`Dirs::resolve`] refuses a relative one).
/// 2. `../share/hume/runtime/` relative to the binary, Unix / macOS installed (FHS)
///    layout. Not `../share/hume/` itself: with the binary in `~/.local/bin` that
///    is the data dir, whose `plugins/` and `themes/` would alias the runtime's.
/// 3. `runtime/` relative to the binary: portable/archive layout (nightly zips/tarballs
///    ship `hume(.exe)` next to a `runtime/` directory; this covers Windows, where there
///    is no `share/` layout, and any unpacked archive run in place on Unix).
/// 4. `runtime/` beside the `target` directory the binary was built in: a source checkout.
///
/// The working directory is never a candidate: the runtime holds Scheme HUME runs, and
/// the folder it is started in may hold anything.
///
/// Candidates 2 to 4 are relative to the binary's canonical path, so a
/// symlink to it (a package manager's link directory, `~/.local/bin/hume`)
/// finds the runtime its target was installed with.
///
/// Every candidate except (1) is existence-checked; returns `None` if none exist.
fn runtime_dir_with(env: impl Fn(&str) -> Option<String>, exe: Option<&Path>) -> Option<PathBuf> {
    if let Some(rt) = env("HUME_RUNTIME") {
        return Some(PathBuf::from(rt));
    }

    let exe = exe.and_then(|exe| crate::path::AbsolutePath::canonicalize(exe).ok());
    if let Some(exe_dir) = exe.as_deref().and_then(Path::parent) {
        #[cfg(not(windows))]
        if let Some(share_runtime) = exe_dir
            .parent()
            .map(|p| p.join("share").join("hume").join("runtime"))
            && share_runtime.exists()
        {
            return Some(share_runtime);
        }
        let exe_runtime = exe_dir.join("runtime");
        if exe_runtime.exists() {
            return Some(exe_runtime);
        }
        if let Some(checkout_runtime) = exe_dir
            .ancestors()
            .find(|dir| dir.file_name().is_some_and(|name| name == "target"))
            .map(|target| target.with_file_name("runtime"))
            && checkout_runtime.exists()
        {
            return Some(checkout_runtime);
        }
    }

    None
}

#[cfg(test)]
mod tests;

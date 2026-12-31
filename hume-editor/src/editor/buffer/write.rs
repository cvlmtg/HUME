//! Writing text to a buffer's file: the one place a buffer reaches the disk
//! to change it.

use hume_platform::io::FileMeta;
use hume_platform::path::AbsolutePath;

use super::BufferFile;
use crate::editor::EditorState;
use crate::editor::asker::FilePermit;
use crate::editor::error::CommandError;
use crate::editor::scripting::default_config_file;

const STALE_WRITE_MSG: &str = "file has changed on disk (add ! to override)";

/// Why a write command's write did not land.
pub(in crate::editor) enum WriteError {
    /// The buffer's own file changed on disk since it was read or written;
    /// `!` writes anyway.
    Stale,
    Failed(CommandError),
}

impl From<CommandError> for WriteError {
    fn from(e: CommandError) -> Self {
        Self::Failed(e)
    }
}

impl From<WriteError> for CommandError {
    fn from(e: WriteError) -> Self {
        match e {
            WriteError::Stale => CommandError::transient(STALE_WRITE_MSG),
            WriteError::Failed(e) => e,
        }
    }
}

/// Writes `content` to the file at `target`, as it resolves now, creating it
/// when it does not exist (see [`make_config_dir_for`]). Returns the written
/// file's metadata and whether the write was retried (see
/// [`hume_platform::io::write_file_atomic`]).
///
/// Unless `force`, an existing file must be the one `baseline` describes,
/// unchanged (see [`BufferFile::describes`]): a fresh read at write time, not
/// a cached flag, since nothing else checks the disk right before a write. A
/// file that vanished is recreated whatever `baseline` says: that writes back
/// the user's own work and clobbers nobody's.
pub(in crate::editor) fn write_to(
    state: &EditorState,
    _permit: &FilePermit,
    target: &AbsolutePath,
    content: &str,
    baseline: Option<&BufferFile>,
    force: bool,
) -> Result<(FileMeta, bool), WriteError> {
    let failed = |e: std::io::Error| WriteError::Failed(CommandError::new(e.to_string()));
    match hume_platform::io::read_file_meta(target) {
        Ok(mut fresh) => {
            if !force && baseline.is_some_and(|file| !file.describes(&fresh)) {
                return Err(WriteError::Stale);
            }
            let retried =
                hume_platform::io::write_file_atomic(content, &mut fresh, force).map_err(failed)?;
            Ok((fresh, retried))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            make_config_dir_for(state, target).map_err(failed)?;
            hume_platform::io::write_file_new(content, target)
                .map(|meta| (meta, false))
                .map_err(failed)
        }
        Err(e) => Err(failed(e)),
    }
}

/// Creates the config directory when `target` is the default `init.scm`, so
/// the first save of a config works where HUME has never been configured. Any
/// other path into a missing directory is left to fail as a likely typo.
fn make_config_dir_for(state: &EditorState, target: &AbsolutePath) -> std::io::Result<()> {
    let Some(dir) = state.dirs.config.as_deref() else {
        return Ok(());
    };
    let is_config_file = AbsolutePath::from_path(&default_config_file(dir), &state.cwd)
        .and_then(|config| Ok(config.resolve()? == target.resolve()?))
        // A path that does not resolve fails in the write, which reports it.
        .unwrap_or(false);
    if is_config_file {
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}

//! How `load`, `include` and `import` find their sources: files by path, and
//! the source libraries HUME ships by name.

use std::path::Path;

use hume_platform::path::AbsolutePath;
use hume_scheme::LibraryNamePart;

use super::libraries::{self, HumeLibrary};

/// The file `name` names, for a form of the source `including`: the name's
/// absolute path, which names the file in reports, and the file's text.
/// A relative name resolves against the directory of `including` when that
/// is an absolute path, and as the OS resolves a relative path otherwise.
/// A file `permit` refuses is not read.
pub(super) fn include_source(
    name: &str,
    including: Option<&str>,
    permit: impl FnOnce(&AbsolutePath) -> Result<(), String>,
) -> Result<(String, String), String> {
    let name = Path::new(name);
    let path = match including.map(Path::new) {
        Some(including) if including.is_absolute() => including
            .parent()
            .map_or_else(|| name.to_owned(), |dir| dir.join(name)),
        _ => name.to_owned(),
    };
    let cwd = AbsolutePath::current_dir()
        .map_err(|error| format!("the working directory is unavailable: {error}"))?;
    let absolute = AbsolutePath::from_path(&path, &cwd)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    permit(&absolute)?;
    let text = absolute.as_path().to_str().ok_or_else(|| {
        format!(
            "{}: the path is not UTF-8 text",
            absolute.as_path().display()
        )
    })?;
    let source =
        std::fs::read_to_string(absolute.as_path()).map_err(|error| format!("{text}: {error}"))?;
    Ok((text.to_owned(), source))
}

/// The source library `name` names among `libraries`: the name written as
/// a list, which names the library's code in reports, and its source. A
/// runtime library's declarations are read from `runtime`.
pub(super) fn library_source(
    libraries: &[HumeLibrary],
    runtime: Option<&Path>,
    name: &[LibraryNamePart],
) -> Result<(String, String), String> {
    let library = libraries
        .iter()
        .find(|library| {
            library.source().is_some()
                && library.name().len() == name.len()
                && library.name().iter().zip(name).all(|(shipped, part)| {
                    matches!(part, LibraryNamePart::Identifier(identifier) if **identifier == **shipped)
                })
        })
        .ok_or_else(|| "HUME ships no such library".to_owned())?;
    let source = libraries::source(library, runtime)
        .ok_or_else(|| "HUME has no runtime directory to read it from".to_owned())?;
    Ok((libraries::source_name(library), source))
}

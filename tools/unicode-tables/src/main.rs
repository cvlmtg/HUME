//! Writes hume-scheme's Unicode tables from the pinned Unicode Character
//! Database files in `data/`, in place.

mod tables;
mod ucd;

use std::fs;
use std::ops::Range;
use std::path::PathBuf;
use std::process::ExitCode;

use tables::{SourceFile, Table};
use ucd::Ucd;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("unicode-tables: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let ucd = Ucd::load()?;
    for file in tables::source_files(&ucd) {
        let path = source_path(&file);
        let source = fs::read_to_string(&path)
            .map_err(|error| format!("reading {}: {error}", path.display()))?;
        let generated = regenerated(&source, &file.tables)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if generated == source {
            println!("unchanged hume-scheme/src/{}", file.path);
        } else {
            fs::write(&path, generated)
                .map_err(|error| format!("writing {}: {error}", path.display()))?;
            println!("wrote hume-scheme/src/{}", file.path);
        }
    }
    Ok(())
}

fn scheme_source_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../hume-scheme/src")
}

fn source_path(file: &SourceFile) -> PathBuf {
    scheme_source_dir().join(file.path)
}

/// `source` with each of `tables` in place of the item of its name.
fn regenerated(source: &str, tables: &[Table]) -> Result<String, String> {
    let mut text = source.to_owned();
    for table in tables {
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let item = item_lines(&lines, table.name)?;
        let spliced = [
            lines[..item.start].concat(),
            table.render(),
            lines[item.end..].concat(),
        ]
        .concat();
        text = spliced;
    }
    Ok(text)
}

/// The lines of the one `const NAME: ...;` item of `lines`, from its
/// declaration to the first line ending in `;`.
fn item_lines(lines: &[&str], name: &str) -> Result<Range<usize>, String> {
    let declaration = format!("const {name}: ");
    let mut starts = (0..lines.len()).filter(|&index| lines[index].starts_with(&declaration));
    let start = starts
        .next()
        .ok_or_else(|| format!("no line starts with `{declaration}`"))?;
    if starts.next().is_some() {
        return Err(format!("more than one line starts with `{declaration}`"));
    }
    let length = lines[start..]
        .iter()
        .position(|line| line.trim_end().ends_with(';'))
        .ok_or_else(|| format!("`{name}` has no line ending in `;`"))?;
    Ok(start..start + length + 1)
}

#[cfg(test)]
mod tests;

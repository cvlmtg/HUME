//! Every ```` ```scheme ```` block of the repository's Markdown pages under
//! `user-manual/docs`, `docs` and `runtime` must read as Scheme, so an
//! unbalanced or mistyped example fails here instead of on a reader's copy.

use std::ops::Range;
use std::path::{Path, PathBuf};

use hume_scripting::testing::datum_ends;

/// The byte range of the code of each ```` ```scheme ```` block of `page`,
/// fences indented inside a list item included.
pub(super) fn scheme_blocks(page: &str) -> Vec<Range<usize>> {
    let mut blocks = Vec::new();
    let mut open = None;
    let mut offset = 0;
    for line in page.split_inclusive('\n') {
        match (open, line.trim()) {
            (None, "```scheme") => open = Some(offset + line.len()),
            (Some(start), "```") => {
                blocks.push(start..offset);
                open = None;
            }
            _ => {}
        }
        offset += line.len();
    }
    assert!(open.is_none(), "the page ends inside a code block");
    blocks
}

/// The Markdown files under `dir`, at any depth.
fn markdown_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("a directory entry reads").path();
        if path.is_dir() {
            markdown_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "md") {
            found.push(path);
        }
    }
}

#[test]
fn every_scheme_block_of_the_docs_reads() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("hume-editor manifest dir has a parent");
    let mut pages = Vec::new();
    for dir in ["user-manual/docs", "docs", "runtime"] {
        markdown_files(&root.join(dir), &mut pages);
    }
    pages.sort();
    let mut unread = Vec::new();
    for path in &pages {
        let page =
            std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for block in scheme_blocks(&page) {
            if let Some(Err((error, offset))) =
                datum_ends(&page[block.clone()]).find(Result::is_err)
            {
                let line = page[..block.start + offset].matches('\n').count() + 1;
                unread.push(format!("{}:{line}: {error}", path.display()));
            }
        }
    }
    assert!(
        pages
            .iter()
            .any(|page| page.ends_with("scripting/scheme-crash-course.md")),
        "the walk missed the crash course: {pages:?}"
    );
    assert!(
        unread.is_empty(),
        "these blocks do not read:\n{}",
        unread.join("\n")
    );
}

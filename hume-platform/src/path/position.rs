//! The line and column a path's text may end in.

/// A path's text and the position it ends in. The numbers are as written,
/// counted from 1 where a tool wrote them; a `0` is the caller's to refuse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Positioned<'a> {
    pub path: &'a str,
    pub line: usize,
    pub col: Option<usize>,
}

/// Splits `text` into a path and the `:line` or `:line:col` it ends in, one
/// more `:` after them allowed, the shape most tools print. `None` when it
/// ends in no number, when what is before the number names no file (nothing,
/// a folder's `dir/`, a Windows drive) and when the number overflows.
///
/// It looks at no file, so a caller that means a file named `notes:12` to
/// open asks first whether the whole of `text` names one.
pub fn split_position(text: &str) -> Option<Positioned<'_>> {
    let (rest, last) = split_trailing_number(text.strip_suffix(':').unwrap_or(text))?;
    Some(match split_trailing_number(rest) {
        Some((path, line)) => Positioned {
            path,
            line,
            col: Some(last),
        },
        None => Positioned {
            path: rest,
            line: last,
            col: None,
        },
    })
}

/// Peels one trailing `:<digits>` group off `s`, returning `(remainder,
/// value)`. `None` when there's no trailing colon, the tail isn't a
/// non-empty run of ASCII digits, the remainder names no file (a bare
/// `:12`, or a directory-only remainder like `/dir/:12`, checked by
/// looking at the last char directly, since `Path::file_name` normalizes
/// away a trailing separator and would read `/dir/` as naming `dir`), or,
/// on Windows, the remainder is a single-letter drive (`C:12`, where the
/// colon is the drive separator, not a position marker; `cfg!` rather than
/// `#[cfg]` so this compiles identically on every platform and only the
/// *check* is conditional).
fn split_trailing_number(s: &str) -> Option<(&str, usize)> {
    let (rest, tail) = s.rsplit_once(':')?;
    if tail.is_empty() || !tail.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if rest.is_empty() || rest.ends_with(std::path::is_separator) {
        return None;
    }
    if cfg!(windows) && rest.len() == 1 && rest.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    tail.parse().ok().map(|n| (rest, n))
}

#[cfg(test)]
mod tests;

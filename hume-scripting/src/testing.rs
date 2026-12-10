//! Code only test builds compile: this crate's own tests, and with the
//! `test-util` feature the tests of a crate that depends on it.

#[cfg(test)]
pub(crate) mod null_host;
pub mod pane_probes;
#[cfg(test)]
pub(crate) mod recording_host;
#[cfg(test)]
pub(crate) mod site_host;
#[cfg(test)]
pub(crate) mod test_support;

/// `path` as a Scheme string literal, its backslashes and quotes escaped,
/// so a Windows path like `C:\Users\…` survives embedding.
///
/// For a test that builds `.scm` source by string interpolation from a real
/// filesystem path (`open-buffer!`, `picker!`, `include`, …).
pub fn script_path_literal(path: &std::path::Path) -> String {
    crate::scheme_host::string_literal(&path.to_string_lossy())
}

/// The byte offset where each top-level datum of the Scheme text `text` ends,
/// as the interpreter's reader reads it, one datum per item. A malformed
/// datum gives what is wrong and the byte offset where it starts, as the
/// last item.
pub fn datum_ends(text: &str) -> impl Iterator<Item = Result<usize, (String, usize)>> + '_ {
    hume_scheme::datum_ends(text)
        .map(|end| end.map_err(|error| (error.kind.to_string(), error.offset)))
}

#[cfg(test)]
mod tests {
    use super::script_path_literal;

    /// The literal, read back by the interpreter, is the path itself.
    #[test]
    fn a_path_literal_reads_back_as_the_path() {
        for path in [r"C:\Users\x", "weird\"quote.txt"] {
            reads_back(path);
        }
    }

    fn reads_back(path: &str) {
        let literal = script_path_literal(std::path::Path::new(path));
        let mut interpreter = hume_scheme::Interpreter::new();
        interpreter
            .eval(&mut (), "setup", "(import (scheme base))")
            .unwrap_or_else(|_| panic!("the import evaluates"));
        let read = interpreter
            .eval(
                &mut (),
                "literal",
                &format!("(string=? {literal} {literal})"),
            )
            .unwrap_or_else(|_| panic!("the literal reads"));
        assert!(matches!(*read.get(), hume_scheme::Value::Bool(true)));
        let length = interpreter
            .eval(&mut (), "length", &format!("(string-length {literal})"))
            .unwrap_or_else(|_| panic!("the literal reads"));
        let chars = i64::try_from(path.chars().count()).expect("a short path");
        assert!(
            matches!(*length.get(), hume_scheme::Value::Fixnum(n) if n == chars),
            "{path}"
        );
    }
}

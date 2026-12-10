//! The feature identifiers this build provides, which `cond-expand` and
//! `features` read: those of the build, and the one of each provided
//! library.
//!
//! R7RS Appendix B: an implementation "must not provide a feature
//! identifier if it does not provide the corresponding feature". An
//! architecture Appendix B names takes its spelling there (`x86-64`,
//! `i386`, `ppc`); any other is Rust's `target_arch`, whose remaining
//! values contain no `_`, so none needs rewriting.

use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::Heap;
use crate::library::provided_features;
use crate::lists;
use crate::value::Value;

/// The identifier for the Rust architecture name `arch`.
const fn architecture(arch: &'static str) -> &'static str {
    match arch.as_bytes() {
        b"x86_64" => "x86-64",
        b"x86" => "i386",
        b"powerpc" => "ppc",
        _ => arch,
    }
}

/// The feature identifiers of the build, in no particular order.
const BUILD: &[&str] = &[
    "r7rs",
    "ieee-float",
    "full-unicode",
    "hume-scheme",
    #[cfg(unix)]
    "unix",
    #[cfg(unix)]
    "posix",
    #[cfg(target_os = "macos")]
    "darwin",
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    "gnu-linux",
    #[cfg(target_os = "freebsd")]
    "freebsd",
    #[cfg(target_os = "freebsd")]
    "bsd",
    #[cfg(windows)]
    "windows",
    architecture(std::env::consts::ARCH),
    #[cfg(target_endian = "little")]
    "little-endian",
    #[cfg(target_endian = "big")]
    "big-endian",
    #[cfg(all(unix, target_pointer_width = "64"))]
    "lp64",
    #[cfg(target_pointer_width = "32")]
    "ilp32",
];

/// Whether `name` is a feature identifier this build provides.
pub(crate) fn holds(name: &str) -> bool {
    BUILD.contains(&name) || provided_features().any(|feature| feature == name)
}

/// Every feature identifier this build provides, sorted, each once.
pub(crate) fn all() -> Vec<&'static str> {
    let mut all: Vec<_> = BUILD.iter().copied().chain(provided_features()).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// R7RS §6.14: "Returns a list of the feature identifiers which
/// cond-expand treats as true."
fn features(heap: &mut Heap) -> Result<Value, Error> {
    let names: Vec<Value> = all()
        .into_iter()
        .map(|name| Value::Symbol(heap.intern(name)))
        .collect();
    Ok(lists::from_slice(heap, &names))
}

/// The procedures of the feature list, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[Builtin::nullary("features", features)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_name_this_build() {
        let provided = all();
        for name in ["r7rs", "ieee-float", "full-unicode", "hume-scheme"] {
            assert!(provided.contains(&name), "{name}");
        }
        let (this, other) = if cfg!(target_endian = "little") {
            ("little-endian", "big-endian")
        } else {
            ("big-endian", "little-endian")
        };
        assert!(provided.contains(&this));
        assert!(!provided.contains(&other));
        for name in ["unix", "posix"] {
            assert_eq!(provided.contains(&name), cfg!(unix), "{name}");
        }
        let architecture = architecture(std::env::consts::ARCH);
        assert!(provided.contains(&architecture));
        assert!(!architecture.contains('_'));
    }

    #[test]
    fn architectures_take_appendix_b_spellings() {
        for (rust, scheme) in [
            ("x86_64", "x86-64"),
            ("x86", "i386"),
            ("powerpc", "ppc"),
            ("sparc", "sparc"),
            ("aarch64", "aarch64"),
        ] {
            assert_eq!(architecture(rust), scheme, "{rust}");
        }
    }
}

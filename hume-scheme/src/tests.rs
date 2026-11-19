/// The fold, repertoire and invisible-character tables match the Unicode
/// version of `std`'s character properties, which the fold falls back to.
#[test]
fn generated_tables_match_the_toolchain_unicode_version() {
    assert_eq!(char::UNICODE_VERSION, (18, 0, 0));
}

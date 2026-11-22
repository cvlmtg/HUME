/// The case, repertoire, invisible-character and character-property tables
/// match the Unicode version of `std`'s character properties, which they fall
/// back to.
#[test]
fn generated_tables_match_the_toolchain_unicode_version() {
    assert_eq!(char::UNICODE_VERSION, (18, 0, 0));
}

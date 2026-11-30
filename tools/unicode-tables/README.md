# unicode-tables

Writes the Unicode tables of `hume-scheme` from the Unicode Character Database
files in `data/`. It is a workspace of its own, so the main workspace's builds and
tests leave it out.

```
cargo run --manifest-path tools/unicode-tables/Cargo.toml
cargo test --manifest-path tools/unicode-tables/Cargo.toml
```

`cargo run` rewrites each table in place: the lines from its `const NAME:`
declaration to the first line ending in `;`, laid out as rustfmt lays them out. The
doc comment above each table and everything else in the file stay as they are.
`cargo test` builds the same tables in memory and fails with the lines that differ
when a checked-in table is not what the data gives, and when the Unicode version
that `generated_tables_match_the_toolchain_unicode_version` pins in
`hume-scheme/src/tests.rs` is not the version of the data.

## The tables

Every file is under `hume-scheme/src/`. "Non-ASCII" ranges start at U+0080.

| Table | File | Holds | From |
|---|---|---|---|
| `INITIAL` | `reader/repertoire.rs` | non-ASCII characters of General_Category Lu, Ll, Lt, Lm, Lo, Mn, Nl, No, Pd, Pc, Po, Sc, Sm, Sk, So or Co, and U+200C and U+200D (R7RS §7.1.1) | `UnicodeData.txt` field 2 |
| `SUBSEQUENT` | `reader/repertoire.rs` | non-ASCII characters of General_Category Nd, Mc or Me | `UnicodeData.txt` field 2 |
| `INVISIBLE` | `printer/invisible.rs` | non-ASCII characters of General_Category Cc, Cf, Zs, Zl or Zp | `UnicodeData.txt` field 2 |
| `DECIMAL_ZEROS` | `chars/unicode.rs` | the zero of each run of ten Nd characters past ASCII | `UnicodeData.txt` field 2 |
| `FOLD_EXCEPTIONS` | `case.rs` | each character whose full case folding differs from its full lowercase mapping, with that folding | `CaseFolding.txt` statuses C and F; `SpecialCasing.txt`, `UnicodeData.txt` field 13 |
| `SIMPLE_FOLD_EXCEPTIONS` | `case.rs` | each character whose full case folding has several characters and whose simple case folding is another character, with that simple folding | `CaseFolding.txt` statuses C, F and S |
| `UPCASE_EXCEPTIONS` | `case.rs` | the same for the full and simple uppercase mappings | `SpecialCasing.txt`, `UnicodeData.txt` field 12 |
| `DOWNCASE_EXCEPTIONS` | `case.rs` | the same for the full and simple lowercase mappings | `SpecialCasing.txt`, `UnicodeData.txt` field 13 |

The three range tables are `RangeTable`s of merged inclusive ranges. The case tables
complete `std`'s `char::to_lowercase` and `char::to_uppercase`, so the full mappings
here are the ones `std` builds its own from: a `SpecialCasing.txt` mapping with no
condition when it is not the character itself, and the simple mapping of
`UnicodeData.txt` otherwise.

## The data

`data/` holds `UnicodeData.txt`, `SpecialCasing.txt` and `CaseFolding.txt` of
Unicode 18.0.0, as published at <https://www.unicode.org/Public/18.0.0/ucd/>, and
`LICENSE.txt`, the Unicode License V3 they are distributed under
(<https://www.unicode.org/license.txt>). The files are compiled into the generator,
which checks each one against the SHA-256 sum `src/ucd.rs` pins before reading it,
so it runs offline.

To move to another Unicode version, replace the three files with that version's from
`https://www.unicode.org/Public/<version>/ucd/`, set `VERSION` and the three sums in
`src/ucd.rs`, run `cargo run`, and set the version that
`generated_tables_match_the_toolchain_unicode_version` pins to the same one. The
tables must match the Unicode version of the toolchain's `std`, which that test
checks, so the new version is the one the toolchain carries.

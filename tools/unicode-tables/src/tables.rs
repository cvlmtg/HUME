//! The tables, each built from [`Ucd`] properties and rendered as the Rust
//! item hume-scheme holds it as.

use crate::ucd::Ucd;

/// A source file of hume-scheme and the tables it holds.
pub struct SourceFile {
    /// The path under `hume-scheme/src`.
    pub path: &'static str,
    pub tables: Vec<Table>,
}

/// One `const` item of generated entries.
pub struct Table {
    pub name: &'static str,
    form: Form,
    entries: Vec<String>,
}

enum Form {
    /// `const NAME: &[ELEMENT] = &[...];`, with the element type.
    Slice(&'static str),
    /// `const NAME: RangeTable = RangeTable::new(&[...]);`, of inclusive
    /// `(char, char)` ranges.
    RangeTable,
}

// rustfmt's default `max_width` and `array_width`. rustfmt keeps an item on
// one line when the line fits the first and its array the second, and writes
// it one entry a line otherwise.
const MAX_WIDTH: usize = 100;
const ARRAY_WIDTH: usize = 60;

impl Table {
    /// The item's source text as rustfmt lays it out, ending in a newline.
    pub fn render(&self) -> String {
        let (head, tail) = match self.form {
            Form::Slice(element) => (format!("const {}: &[{element}] = &[", self.name), "];"),
            Form::RangeTable => (
                format!("const {}: RangeTable = RangeTable::new(&[", self.name),
                "]);",
            ),
        };
        let joined = self.entries.join(", ");
        let line = format!("{head}{joined}{tail}");
        if joined.len() + 2 <= ARRAY_WIDTH && line.len() <= MAX_WIDTH {
            return line + "\n";
        }
        let mut text = head + "\n";
        for entry in &self.entries {
            text.push_str("    ");
            text.push_str(entry);
            text.push_str(",\n");
        }
        text + tail + "\n"
    }
}

pub fn source_files(ucd: &Ucd) -> Vec<SourceFile> {
    vec![
        SourceFile {
            path: "case.rs",
            tables: vec![
                fold_exceptions(ucd),
                simple_exceptions(
                    "SIMPLE_FOLD_EXCEPTIONS",
                    |c| ucd.full_folding(c),
                    |c| ucd.simple_folding(c),
                ),
                simple_exceptions(
                    "UPCASE_EXCEPTIONS",
                    |c| ucd.full_uppercase(c),
                    |c| ucd.simple_uppercase(c),
                ),
                simple_exceptions(
                    "DOWNCASE_EXCEPTIONS",
                    |c| ucd.full_lowercase(c),
                    |c| ucd.simple_lowercase(c),
                ),
            ],
        },
        SourceFile {
            path: "chars/unicode.rs",
            tables: vec![decimal_zeros(ucd)],
        },
        SourceFile {
            path: "printer/invisible.rs",
            tables: vec![range_table("INVISIBLE", ucd, &INVISIBLE_CATEGORIES, &[])],
        },
        SourceFile {
            path: "reader/repertoire.rs",
            tables: vec![
                range_table(
                    "INITIAL",
                    ucd,
                    &INITIAL_CATEGORIES,
                    &['\u{200C}', '\u{200D}'],
                ),
                range_table("SUBSEQUENT", ucd, &SUBSEQUENT_CATEGORIES, &[]),
            ],
        },
    ]
}

/// The categories R7RS §7.1.1 lets an identifier start with.
const INITIAL_CATEGORIES: [&str; 16] = [
    "Lu", "Ll", "Lt", "Lm", "Lo", "Mn", "Nl", "No", "Pd", "Pc", "Po", "Sc", "Sm", "Sk", "So", "Co",
];

/// The categories R7RS §7.1.1 lets an identifier hold past its start only.
const SUBSEQUENT_CATEGORIES: [&str; 3] = ["Nd", "Mc", "Me"];

/// The controls, formats and separators, which `write` escapes.
const INVISIBLE_CATEGORIES: [&str; 5] = ["Cc", "Cf", "Zs", "Zl", "Zp"];

fn non_ascii() -> impl Iterator<Item = char> {
    '\u{80}'..=char::MAX
}

/// The non-ASCII characters of `categories`, and `extra`, as inclusive
/// ranges with every two adjacent ones merged.
fn range_table(name: &'static str, ucd: &Ucd, categories: &[&str], extra: &[char]) -> Table {
    let mut ranges: Vec<(char, char)> = Vec::new();
    for c in non_ascii().filter(|c| extra.contains(c) || categories.contains(&ucd.category(*c))) {
        match ranges.last_mut() {
            Some((_, end)) if *end as u32 + 1 == c as u32 => *end = c,
            _ => ranges.push((c, c)),
        }
    }
    Table {
        name,
        form: Form::RangeTable,
        entries: ranges
            .into_iter()
            .map(|(start, end)| format!("({}, {})", char_literal(start), char_literal(end)))
            .collect(),
    }
}

/// The zero of each run of ten Nd characters past ASCII. A run of
/// consecutive Nd characters is one or more runs of ten, so a zero is at a
/// multiple of ten from the run's first character.
fn decimal_zeros(ucd: &Ucd) -> Table {
    let mut zeros = Vec::new();
    let mut run: Option<(char, char)> = None;
    for c in non_ascii().filter(|&c| ucd.category(c) == "Nd") {
        let start = match run {
            Some((start, last)) if last as u32 + 1 == c as u32 => start,
            _ => c,
        };
        run = Some((start, c));
        if (c as u32 - start as u32).is_multiple_of(10) {
            zeros.push(char_literal(c));
        }
    }
    Table {
        name: "DECIMAL_ZEROS",
        form: Form::Slice("char"),
        entries: zeros,
    }
}

/// Every character whose full case folding differs from its full lowercase
/// mapping, with that folding.
fn fold_exceptions(ucd: &Ucd) -> Table {
    let entries = ('\0'..=char::MAX)
        .filter_map(|c| {
            let folding = ucd.full_folding(c);
            (folding != ucd.full_lowercase(c)).then(|| {
                let text: String = folding.iter().map(|&c| escape(c)).collect();
                format!("({}, \"{text}\")", char_literal(c))
            })
        })
        .collect();
    Table {
        name: "FOLD_EXCEPTIONS",
        form: Form::Slice("(char, &str)"),
        entries,
    }
}

/// Every character whose `full` mapping has several characters and whose
/// `simple` mapping is another character, with that simple mapping.
fn simple_exceptions(
    name: &'static str,
    full: impl Fn(char) -> Vec<char>,
    simple: impl Fn(char) -> char,
) -> Table {
    let entries = ('\0'..=char::MAX)
        .filter(|&c| full(c).len() > 1 && simple(c) != c)
        .map(|c| format!("({}, {})", char_literal(c), char_literal(simple(c))))
        .collect();
    Table {
        name,
        form: Form::Slice("(char, char)"),
        entries,
    }
}

/// `c` as a `\u{...}` escape with uppercase hex digits.
fn escape(c: char) -> String {
    format!("\\u{{{:X}}}", c as u32)
}

fn char_literal(c: char) -> String {
    format!("'{}'", escape(c))
}

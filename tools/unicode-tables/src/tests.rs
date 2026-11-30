use std::collections::HashSet;

use super::*;

/// The `-` lines of `checked_in` that `generated` lacks and the `+` lines
/// of `generated` that `checked_in` lacks.
fn line_diff(checked_in: &str, generated: &str) -> String {
    let old: HashSet<&str> = checked_in.lines().collect();
    let new: HashSet<&str> = generated.lines().collect();
    let removed = checked_in
        .lines()
        .filter(|line| !new.contains(line))
        .map(|line| format!("- {line}"));
    let added = generated
        .lines()
        .filter(|line| !old.contains(line))
        .map(|line| format!("+ {line}"));
    let lines: Vec<String> = removed.chain(added).collect();
    if lines.is_empty() {
        "  the same lines in another order".to_owned()
    } else {
        lines.join("\n")
    }
}

#[test]
fn checked_in_tables_match_the_pinned_data() {
    let ucd = Ucd::load().expect("the pinned data loads");
    let mut differences = Vec::new();
    for file in tables::source_files(&ucd) {
        let path = source_path(&file);
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()));
        let lines: Vec<&str> = source.split_inclusive('\n').collect();
        for table in &file.tables {
            let checked_in = match item_lines(&lines, table.name) {
                Ok(item) => lines[item].concat(),
                Err(error) => {
                    differences.push(format!("{}: {error}", file.path));
                    continue;
                }
            };
            let generated = table.render();
            if checked_in != generated {
                differences.push(format!(
                    "{} {} differs from the generated table:\n{}",
                    file.path,
                    table.name,
                    line_diff(&checked_in, &generated)
                ));
            }
        }
    }
    assert!(
        differences.is_empty(),
        "run `cargo run --manifest-path tools/unicode-tables/Cargo.toml`:\n{}",
        differences.join("\n")
    );
}

#[test]
fn hume_scheme_pins_the_data_version() {
    let path = scheme_source_dir().join("tests.rs");
    let source = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()));
    let (major, minor, update) = ucd::VERSION;
    let pin = format!("assert_eq!(char::UNICODE_VERSION, ({major}, {minor}, {update}));");
    assert!(
        source.contains(&pin),
        "{} does not hold `{pin}`",
        path.display()
    );
}

#[test]
fn every_nd_run_is_a_multiple_of_ten_long() {
    let ucd = Ucd::load().expect("the pinned data loads");
    let mut runs: Vec<(char, char)> = Vec::new();
    for c in ('\0'..=char::MAX).filter(|&c| ucd.category(c) == "Nd") {
        match runs.last_mut() {
            Some((_, last)) if *last as u32 + 1 == c as u32 => *last = c,
            _ => runs.push((c, c)),
        }
    }
    let uneven: Vec<&(char, char)> = runs
        .iter()
        .filter(|&&(first, last)| !(last as u32 - first as u32 + 1).is_multiple_of(10))
        .collect();
    assert!(!runs.is_empty());
    assert!(uneven.is_empty(), "{uneven:?}");
}

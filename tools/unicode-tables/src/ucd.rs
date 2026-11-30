//! The pinned Unicode Character Database files in `data/` and the character
//! properties the tables read from them.

use std::collections::HashMap;

use sha2::{Digest, Sha256};

/// The Unicode version of the files in `data/`.
pub const VERSION: (u8, u8, u8) = (18, 0, 0);

/// A file of `data/`, with the SHA-256 sum it was pinned with.
struct DataFile {
    name: &'static str,
    text: &'static str,
    sha256: &'static str,
}

const UNICODE_DATA: DataFile = DataFile {
    name: "UnicodeData.txt",
    text: include_str!("../data/UnicodeData.txt"),
    sha256: "0736451de439ae7baf1425136617da495e09ee5afbe6e394374db7009ea08950",
};

const SPECIAL_CASING: DataFile = DataFile {
    name: "SpecialCasing.txt",
    text: include_str!("../data/SpecialCasing.txt"),
    sha256: "8538dea57c184f1ef3783885ea79677b10f6efa06423717157e63712f14d1ad2",
};

const CASE_FOLDING: DataFile = DataFile {
    name: "CaseFolding.txt",
    text: include_str!("../data/CaseFolding.txt"),
    sha256: "a004797658a457bec4dc11683e39f69249ea3b595b752dbea6721c4c9f587b0d",
};

impl DataFile {
    /// The file's text, once its SHA-256 sum is the pinned one.
    fn verified(&self) -> Result<&'static str, String> {
        let sum: String = Sha256::digest(self.text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if sum == self.sha256 {
            Ok(self.text)
        } else {
            let (major, minor, update) = VERSION;
            Err(format!(
                "data/{} has SHA-256 {sum}, not the {} pinned for Unicode {major}.{minor}.{update}",
                self.name, self.sha256
            ))
        }
    }

    /// The `;`-separated fields of each data line, with `#` comments and
    /// blank lines left out, and the line's number.
    fn records(&self) -> Result<impl Iterator<Item = (usize, Vec<&'static str>)>, String> {
        Ok(self
            .verified()?
            .lines()
            .enumerate()
            .filter_map(|(index, line)| {
                let data = line.split_once('#').map_or(line, |(data, _)| data).trim();
                (!data.is_empty()).then(|| (index + 1, data.split(';').map(str::trim).collect()))
            }))
    }

    fn error(&self, line: usize, message: &str) -> String {
        format!("data/{}:{line}: {message}", self.name)
    }
}

/// The properties of every code point that the tables read.
pub struct Ucd {
    /// The two-letter General_Category of each code point, indexed by code
    /// point; `Cn` for the unassigned ones.
    categories: Vec<&'static str>,
    simple_uppercase: HashMap<char, char>,
    simple_lowercase: HashMap<char, char>,
    special_uppercase: HashMap<char, Vec<char>>,
    special_lowercase: HashMap<char, Vec<char>>,
    full_folding: HashMap<char, Vec<char>>,
    simple_folding: HashMap<char, char>,
}

impl Ucd {
    pub fn load() -> Result<Self, String> {
        let mut ucd = Self {
            categories: vec!["Cn"; 0x11_0000],
            simple_uppercase: HashMap::new(),
            simple_lowercase: HashMap::new(),
            special_uppercase: HashMap::new(),
            special_lowercase: HashMap::new(),
            full_folding: HashMap::new(),
            simple_folding: HashMap::new(),
        };
        ucd.read_unicode_data()?;
        ucd.read_special_casing()?;
        ucd.read_case_folding()?;
        Ok(ucd)
    }

    /// UnicodeData.txt: code point, name, General_Category, ..., simple
    /// uppercase (field 12), simple lowercase (field 13). A range of code
    /// points is a `<..., First>` line followed by a `<..., Last>` line.
    fn read_unicode_data(&mut self) -> Result<(), String> {
        let file = &UNICODE_DATA;
        let mut range_start = None;
        for (line, fields) in file.records()? {
            let field = |index: usize| {
                fields
                    .get(index)
                    .copied()
                    .ok_or_else(|| file.error(line, &format!("no field {index}")))
            };
            let point = code_point(field(0)?).map_err(|message| file.error(line, &message))?;
            let category = field(2)?;
            let name = field(1)?;
            if name.ends_with(", First>") {
                range_start = Some(point);
                continue;
            }
            let start = if name.ends_with(", Last>") {
                range_start
                    .take()
                    .ok_or_else(|| file.error(line, "a range's last line with no first"))?
            } else {
                point
            };
            for slot in &mut self.categories[start as usize..=point as usize] {
                *slot = category;
            }
            let Some(c) = char::from_u32(point) else {
                continue;
            };
            for (index, mapping) in [
                (12, &mut self.simple_uppercase),
                (13, &mut self.simple_lowercase),
            ] {
                let target = field(index)?;
                if !target.is_empty() {
                    mapping.insert(c, character(target).map_err(|m| file.error(line, &m))?);
                }
            }
        }
        Ok(())
    }

    /// SpecialCasing.txt: code point, lowercase, titlecase, uppercase, and
    /// conditions. `std`'s `char::to_lowercase` and `char::to_uppercase` take a
    /// mapping from here when it has no condition and is not the character
    /// itself, and the simple mapping of UnicodeData.txt otherwise.
    fn read_special_casing(&mut self) -> Result<(), String> {
        let file = &SPECIAL_CASING;
        for (line, fields) in file.records()? {
            let [point, lowercase, _, uppercase, rest @ ..] = fields.as_slice() else {
                return Err(file.error(line, "fewer than four fields"));
            };
            if rest
                .first()
                .is_some_and(|conditions| !conditions.is_empty())
            {
                continue;
            }
            let c = character(point).map_err(|m| file.error(line, &m))?;
            for (mapping, target) in [
                (&mut self.special_lowercase, lowercase),
                (&mut self.special_uppercase, uppercase),
            ] {
                let target = characters(target).map_err(|m| file.error(line, &m))?;
                if target != [c] {
                    mapping.insert(c, target);
                }
            }
        }
        Ok(())
    }

    /// CaseFolding.txt: code point, status, mapping. Status C is both the
    /// simple and the full folding, S only the simple one, F only the full
    /// one, and T the Turkic one, which no table uses.
    fn read_case_folding(&mut self) -> Result<(), String> {
        let file = &CASE_FOLDING;
        for (line, fields) in file.records()? {
            let [point, status, mapping, ..] = fields.as_slice() else {
                return Err(file.error(line, "fewer than three fields"));
            };
            let c = character(point).map_err(|m| file.error(line, &m))?;
            let mapping = characters(mapping).map_err(|m| file.error(line, &m))?;
            if matches!(*status, "C" | "S") {
                let [simple] = mapping.as_slice() else {
                    return Err(file.error(line, "a simple folding of several characters"));
                };
                self.simple_folding.insert(c, *simple);
            }
            if matches!(*status, "C" | "F") {
                self.full_folding.insert(c, mapping);
            }
        }
        Ok(())
    }

    pub fn category(&self, c: char) -> &'static str {
        self.categories[c as usize]
    }

    pub fn simple_uppercase(&self, c: char) -> char {
        self.simple_uppercase.get(&c).copied().unwrap_or(c)
    }

    pub fn simple_lowercase(&self, c: char) -> char {
        self.simple_lowercase.get(&c).copied().unwrap_or(c)
    }

    /// The full uppercase mapping of `c`, as `char::to_uppercase` gives it.
    pub fn full_uppercase(&self, c: char) -> Vec<char> {
        self.special_uppercase
            .get(&c)
            .cloned()
            .unwrap_or_else(|| vec![self.simple_uppercase(c)])
    }

    /// The full lowercase mapping of `c`, as `char::to_lowercase` gives it.
    pub fn full_lowercase(&self, c: char) -> Vec<char> {
        self.special_lowercase
            .get(&c)
            .cloned()
            .unwrap_or_else(|| vec![self.simple_lowercase(c)])
    }

    pub fn simple_folding(&self, c: char) -> char {
        self.simple_folding.get(&c).copied().unwrap_or(c)
    }

    pub fn full_folding(&self, c: char) -> Vec<char> {
        self.full_folding
            .get(&c)
            .cloned()
            .unwrap_or_else(|| vec![c])
    }
}

/// The code point a field of hex digits names, surrogates included.
fn code_point(field: &str) -> Result<u32, String> {
    u32::from_str_radix(field, 16)
        .ok()
        .filter(|&point| point <= 0x10_FFFF)
        .ok_or_else(|| format!("`{field}` is not a code point"))
}

fn character(field: &str) -> Result<char, String> {
    code_point(field)
        .and_then(|point| char::from_u32(point).ok_or_else(|| format!("`{field}` is a surrogate")))
}

/// The characters a field of space-separated code points names.
fn characters(field: &str) -> Result<Vec<char>, String> {
    field.split_whitespace().map(character).collect()
}

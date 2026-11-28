//! A query of Go to File: words every path holds, in any order and any case, and the filters
//! `kind:`, `ext:`, `hash:`, `in:`, `size:>N` and `size:<N`. A filter named twice takes either
//! value; a value with spaces is quoted, or spelt with `_`.

use std::collections::HashSet;

use super::facts::{all_kinds, Facts};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// The plain words, in lower case.
    pub words: Vec<String>,
    kinds: Vec<String>,
    exts: Vec<String>,
    /// The starts of name hashes `hash:` asks for, as their value and how many hex digits they are.
    pub hashes: Vec<(u64, u32)>,
    archives: Vec<String>,
    larger: Option<u64>,
    smaller: Option<u64>,
    /// The parts of the query that were not understood, as typed.
    pub problems: Vec<String>,
}

impl Query {
    pub fn parse(text: &str) -> Self {
        let mut query = Self::default();
        for token in tokens(text) {
            let Some((name, value)) = token.split_once(':') else {
                query.words.push(token.to_ascii_lowercase());
                continue;
            };
            let value = value.trim();
            let taken = match name.to_ascii_lowercase().as_str() {
                "kind" => (non_empty(value))
                    .map(|v| query.kinds.push(v.to_lowercase().replace(['_', '-'], " "))),
                "ext" => (non_empty(value.trim_start_matches('.')))
                    .map(|v| query.exts.push(v.to_ascii_lowercase())),
                "hash" => super::hash64_named(value).map(|start| query.hashes.push(start)),
                "in" => (non_empty(value.trim_matches('/')))
                    .map(|v| query.archives.push(v.to_ascii_lowercase())),
                "size" => query.take_size(value),
                _ => {
                    query.words.push(token.to_ascii_lowercase());
                    Some(())
                }
            };
            if taken.is_none() {
                query.problems.push(token);
            }
        }
        query
    }

    fn take_size(&mut self, value: &str) -> Option<()> {
        let (larger, rest) = match value.as_bytes().first() {
            Some(b'>') => (true, &value[1..]),
            Some(b'<') => (false, &value[1..]),
            _ => return None,
        };
        let bytes = bytes_of(rest.trim())?;
        match larger {
            true => self.larger = Some(bytes),
            false => self.smaller = Some(bytes),
        }
        Some(())
    }

    /// Nothing to look for: no word and no filter.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
            && self.kinds.is_empty()
            && self.exts.is_empty()
            && self.hashes.is_empty()
            && self.archives.is_empty()
            && self.larger.is_none()
            && self.smaller.is_none()
    }

    /// The words as one name, which a file's name is ranked against.
    pub fn name(&self) -> String {
        self.words.join(" ")
    }

    /// The kinds `kind:` names, exactly or else in part; a value naming none goes in `problems`.
    pub fn kind_ids(&self, problems: &mut Vec<String>) -> Option<HashSet<u16>> {
        if self.kinds.is_empty() {
            return None;
        }
        let known: Vec<(u16, String)> = (all_kinds().into_iter())
            .map(|(id, name)| (id, name.to_lowercase()))
            .collect();
        let mut ids = HashSet::new();
        for wanted in &self.kinds {
            let exact: Vec<u16> = (known.iter())
                .filter(|(_, name)| name == wanted)
                .map(|(id, _)| *id)
                .collect();
            let chosen = match exact.is_empty() {
                false => exact,
                true => (known.iter())
                    .filter(|(_, name)| name.contains(wanted.as_str()))
                    .map(|(id, _)| *id)
                    .collect(),
            };
            if chosen.is_empty() {
                problems.push(format!("kind:{wanted}"));
            }
            ids.extend(chosen);
        }
        Some(ids)
    }

    /// Whether the file at `path` passes every filter but `hash:`, failing one of a fact not held.
    pub fn passes(&self, path: &str, facts: Facts, kinds: Option<&HashSet<u16>>) -> bool {
        if kinds.is_some_and(|kinds| !facts.kind_id().is_some_and(|id| kinds.contains(&id))) {
            return false;
        }
        if !self.exts.is_empty() {
            let leaf = super::leaf_of(path);
            let ext = leaf.rsplit_once('.').map(|(_, ext)| ext);
            if !ext.is_some_and(|ext| self.exts.iter().any(|x| ext.eq_ignore_ascii_case(x))) {
                return false;
            }
        }
        if self.larger.is_some() || self.smaller.is_some() {
            let Some(size) = facts.size() else {
                return false;
            };
            if self.larger.is_some_and(|n| size <= n) || self.smaller.is_some_and(|n| size >= n) {
                return false;
            }
        }
        self.archives.is_empty() || self.archives.iter().any(|a| in_archive(path, a))
    }

    /// How closely a name answers the words: 0 it or its stem is them, 1 it starts so, 2 neither.
    pub fn tier(&self, name: &str, leaf: &str, stem: &str) -> u8 {
        if self.words.is_empty() {
            return 2;
        }
        if leaf.eq_ignore_ascii_case(name) || stem.eq_ignore_ascii_case(name) {
            return 0;
        }
        let starts = leaf.len() >= name.len()
            && leaf.as_bytes()[..name.len()].eq_ignore_ascii_case(name.as_bytes());
        match starts {
            true => 1,
            false => 2,
        }
    }
}

/// Whether `text` holds `word`, which is in lower case, ignoring the case of ASCII letters.
pub fn holds(text: &str, word: &str) -> bool {
    let (text, word) = (text.as_bytes(), word.as_bytes());
    word.is_empty()
        || text
            .windows(word.len())
            .any(|w| w.eq_ignore_ascii_case(word))
}

/// Whether the file at `path` is inside an archive `wanted` names: by its name, with or without
/// its `.rpf`, or by the end of its path.
fn in_archive(path: &str, wanted: &str) -> bool {
    let mut end = 0;
    for segment in path.split('/') {
        end += segment.len();
        if end >= path.len() {
            return false;
        }
        if super::ends_rpf(segment) {
            let name = &segment[..segment.len() - 4];
            let chain = &path.as_bytes()[..end];
            let tail = chain.len() >= wanted.len()
                && chain[chain.len() - wanted.len()..].eq_ignore_ascii_case(wanted.as_bytes());
            if segment.eq_ignore_ascii_case(wanted) || name.eq_ignore_ascii_case(wanted) || tail {
                return true;
            }
        }
        end += 1;
    }
    false
}

/// `text` split at spaces outside double quotes, the quotes dropped.
fn tokens(text: &str) -> Vec<String> {
    let (mut tokens, mut token, mut quoted) = (Vec::new(), String::new(), false);
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !token.is_empty() {
                    tokens.push(std::mem::take(&mut token));
                }
            }
            c => token.push(c),
        }
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    tokens
}

fn non_empty(value: &str) -> Option<&str> {
    (!value.is_empty()).then_some(value)
}

/// A size such as `512`, `10kb`, `1.5m` or `2GiB`, in bytes; a kilobyte is 1024 bytes.
pub fn bytes_of(text: &str) -> Option<u64> {
    let split = (text.find(|c: char| !(c.is_ascii_digit() || c == '.'))).unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f64 = number.parse().ok()?;
    let unit: u64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1 << 10,
        "m" | "mb" | "mib" => 1 << 20,
        "g" | "gb" | "gib" => 1 << 30,
        _ => return None,
    };
    let bytes = number * unit as f64;
    (bytes.is_finite() && (0.0..=u64::MAX as f64).contains(&bytes)).then(|| bytes.round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_is_read_into_its_words_and_its_filters() {
        let query = Query::parse(
            r#"Adder  kind:"texture dictionary" ext:.YTD hash:0x1a2b3c in:/x64e.rpf/ size:>1.5kb size:<2m"#,
        );
        assert_eq!(query.words, ["adder"]);
        assert_eq!(query.kinds, ["texture dictionary"]);
        assert_eq!(query.exts, ["ytd"]);
        assert_eq!(query.hashes, [(0x1a2b3c, 6)]);
        assert_eq!(query.archives, ["x64e.rpf"]);
        assert_eq!((query.larger, query.smaller), (Some(1536), Some(2 << 20)));
        assert!(query.problems.is_empty(), "{:?}", query.problems);
        assert_eq!(
            Query::parse("kind:clip_dictionary").kinds,
            ["clip dictionary"]
        );
    }

    #[test]
    fn what_is_not_understood_is_said_and_asks_for_nothing() {
        let query = Query::parse("hash:abcde size:big size:=3 kind: ext:");
        assert_eq!(
            query.problems,
            ["hash:abcde", "size:big", "size:=3", "kind:", "ext:"]
        );
        assert!(query.is_empty());
        let word = Query::parse("c:drive");
        assert_eq!(
            word.words,
            ["c:drive"],
            "a name before a colon that is no filter is a word"
        );
    }

    #[test]
    fn a_size_is_read_with_its_unit() {
        assert_eq!(bytes_of("10"), Some(10));
        assert_eq!(bytes_of("1.5kb"), Some(1536));
        assert_eq!(bytes_of("2M"), Some(2 << 20));
        assert_eq!(bytes_of("1GiB"), Some(1 << 30));
        assert_eq!(bytes_of("3 kb"), Some(3072));
        assert_eq!(bytes_of("kb"), None);
        assert_eq!(bytes_of("4tb"), None);
    }

    #[test]
    fn a_file_is_in_an_archive_by_its_name_or_the_end_of_its_path() {
        let path = "x64e.rpf/levels/gta5/vehicles.rpf/adder.yft";
        for wanted in [
            "x64e.rpf",
            "x64e",
            "vehicles",
            "gta5/vehicles.rpf",
            "VEHICLES.RPF",
        ] {
            assert!(in_archive(path, &wanted.to_ascii_lowercase()), "{wanted}");
        }
        assert!(!in_archive(path, "props"));
        assert!(
            !in_archive("x64e.rpf", "x64e"),
            "an archive is not inside itself"
        );
    }

    #[test]
    fn a_name_ranks_by_how_closely_it_answers_the_words() {
        let query = Query::parse("adder");
        assert_eq!(query.tier("adder", "adder.yft", "adder"), 0);
        assert_eq!(query.tier("adder", "ADDER_hi.yft", "ADDER_hi"), 1);
        assert_eq!(query.tier("adder", "ladder.ydr", "ladder"), 2);
        assert!(holds("x64e.rpf/LEVELS/a.ydr", "levels/a"));
        assert!(!holds("x64e.rpf/a.ydr", "b.ydr"));
    }
}

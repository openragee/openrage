//! A text table's entries added and removed where the game's linear probing puts and finds them,
//! and a search of its keys and texts that ignores case and accents.

use super::{Result, TextEntry, TextItem, TextTable, TextTableError, SLOTS};
use crate::hash::string_hash;

/// The key `label` names: `0x` and hexadecimal digits are the hash itself, anything else a label,
/// hashed as the game hashes one with `A` to `Z` folded to lower case.
pub fn key_of(label: &str) -> u32 {
    let label = label.trim();
    let hex = (label.strip_prefix("0x")).or_else(|| label.strip_prefix("0X"));
    match hex.and_then(|h| u32::from_str_radix(h, 16).ok()) {
        Some(key) => key,
        None => string_hash(label.as_bytes()),
    }
}

impl TextTable {
    /// The entries of group `g`, which the table holds in slot order.
    fn group(&self, g: u32) -> &[TextEntry] {
        let from = self.entries.partition_point(|e| e.group < g);
        let to = self.entries.partition_point(|e| e.group <= g);
        &self.entries[from..to]
    }

    /// Where `key` goes: the first free slot of the first group with room, from its home group on;
    /// `None` where every slot is taken.
    fn free_place(&self, key: u32) -> Option<(u32, u8)> {
        let mask = self.groups.checked_sub(1)?;
        let home = (key >> 7) & mask;
        (0..self.groups).find_map(|d| {
            let g = home.wrapping_add(d) & mask;
            let mut used = [false; SLOTS];
            for e in self.group(g) {
                if let Some(u) = used.get_mut(usize::from(e.slot)) {
                    *u = true;
                }
            }
            used.iter().position(|u| !u).map(|s| (g, s as u8))
        })
    }

    /// `entry` held at `(group, slot)`, in slot order.
    fn put(&mut self, mut entry: TextEntry, (group, slot): (u32, u8)) {
        (entry.group, entry.slot) = (group, slot);
        let at = (self.entries).partition_point(|e| (e.group, e.slot) < (group, slot));
        self.entries.insert(at, entry);
    }

    /// Adds `key` holding `item` where probing finds it, the groups doubled first where every slot
    /// is taken; refused for a key the table holds.
    pub fn insert(&mut self, key: u32, item: TextItem) -> Result<()> {
        if !self.groups.is_power_of_two() {
            return Err(TextTableError::Malformed(format!(
                "{} groups is no power of two",
                self.groups
            )));
        }
        if self.entries.iter().any(|e| e.key == key) {
            return Err(TextTableError::Text {
                key,
                why: "is in the table already",
            });
        }
        if self.entries.len() >= self.groups as usize * SLOTS {
            let groups = (self.groups.checked_mul(2)).ok_or_else(|| {
                TextTableError::Unwritable("its groups cannot be doubled again".into())
            })?;
            self.regroup(groups)?;
        }
        let entry = TextEntry {
            key,
            group: 0,
            slot: 0,
            item,
        };
        let place = self.free_place(key).ok_or_else(|| {
            TextTableError::Unwritable("every slot of its groups is taken".into())
        })?;
        self.put(entry, place);
        Ok(())
    }

    /// Every entry placed again, in the order held, into `groups` groups.
    fn regroup(&mut self, groups: u32) -> Result<()> {
        let held = std::mem::take(&mut self.entries);
        self.groups = groups;
        for entry in held {
            let place = self.free_place(entry.key).ok_or_else(|| {
                TextTableError::Unwritable("every slot of its groups is taken".into())
            })?;
            self.put(entry, place);
        }
        Ok(())
    }

    /// Takes `key` out, each key probing would no longer find moved back into the room it left.
    pub fn remove(&mut self, key: u32) -> Option<TextItem> {
        let at = self.entries.iter().position(|e| e.key == key)?;
        let removed = self.entries.remove(at).item;
        while let Some(i) = self.stranded() {
            let entry = self.entries.remove(i);
            // A stranded key has a group with room before it, so a place is always found.
            match self.free_place(entry.key) {
                Some(place) => self.put(entry, place),
                None => {
                    self.entries.insert(i, entry);
                    break;
                }
            }
        }
        Some(removed)
    }

    /// The first entry that lies past a group with room on the way from its home group, where
    /// probing stops before reaching it.
    fn stranded(&self) -> Option<usize> {
        let mask = self.groups.checked_sub(1)?;
        let full: Vec<bool> = (0..self.groups)
            .map(|g| self.group(g).len() >= SLOTS)
            .collect();
        self.entries.iter().position(|e| {
            let home = (e.key >> 7) & mask;
            let distance = e.group.wrapping_sub(home) & mask;
            (0..distance).any(|d| !full[(home.wrapping_add(d) & mask) as usize])
        })
    }

    /// Sets the plain text of `key`; refused for a key the table lacks or one with grammatical
    /// variants, whose forms are set one by one.
    pub fn set_text(&mut self, key: u32, text: &str) -> Result<()> {
        let Some(entry) = self.entries.iter_mut().find(|e| e.key == key) else {
            return Err(TextTableError::Text {
                key,
                why: "is not in the table",
            });
        };
        match &mut entry.item {
            TextItem::Text(t) => {
                *t = text.to_string();
                Ok(())
            }
            TextItem::Variants(_) => Err(TextTableError::Text {
                key,
                why: "holds grammatical variants, whose forms are set one by one",
            }),
        }
    }
}

/// The texts of `item`: its text, or its forms' in order.
fn texts(item: &TextItem) -> impl Iterator<Item = &str> {
    let (one, forms) = match item {
        TextItem::Text(t) => (Some(t.as_str()), &[][..]),
        TextItem::Variants(v) => (None, v.forms.as_slice()),
    };
    one.into_iter().chain(forms.iter().map(|f| f.text.as_str()))
}

/// What a search of text tables looks for: a key by its hash or by the label it hashes, or a text
/// holding every word, compared with case and accents ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextQuery {
    keys: Vec<u32>,
    words: Vec<String>,
}

impl TextQuery {
    /// The query `text` states: one word is also a label and, as `0x` and hexadecimal or eight
    /// hexadecimal digits, a hash.
    pub fn new(text: &str) -> Self {
        let text = text.trim();
        let mut keys = Vec::new();
        let hex = (text.strip_prefix("0x"))
            .or_else(|| text.strip_prefix("0X"))
            .or((text.len() == 8).then_some(text));
        if let Some(key) = hex.and_then(|h| u32::from_str_radix(h, 16).ok()) {
            keys.push(key);
        }
        if !text.is_empty() && !text.contains(char::is_whitespace) {
            keys.push(string_hash(text.as_bytes()));
        }
        let words = (text.split_whitespace().map(fold))
            .filter(|w| !w.is_empty())
            .collect();
        Self { keys, words }
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.words.is_empty()
    }

    /// Whether `key` is one the query names by its hash or its label.
    pub fn names(&self, key: u32) -> bool {
        self.keys.contains(&key)
    }

    /// Whether the query finds `entry`: its key named, or every word in one of its texts.
    pub fn finds(&self, entry: &TextEntry) -> bool {
        if self.names(entry.key) {
            return true;
        }
        !self.words.is_empty()
            && texts(&entry.item).any(|t| {
                let folded = fold(t);
                self.words.iter().all(|w| folded.contains(w.as_str()))
            })
    }
}

/// `text` lower-cased with the accents of Latin, Greek and Cyrillic letters taken off and
/// combining marks dropped, as a search compares it.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match base_of(c) {
            Some(base) => out.push_str(base),
            None if ('\u{300}'..='\u{36F}').contains(&c) => {}
            None => out.push(c),
        }
    }
    out
}

/// The letters a lower-case accented letter folds to.
fn base_of(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'œ' => "oe",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'ά' => "α",
        'έ' => "ε",
        'ή' => "η",
        'ί' | 'ϊ' | 'ΐ' => "ι",
        'ό' => "ο",
        'ύ' | 'ϋ' | 'ΰ' => "υ",
        'ώ' => "ω",
        'ё' => "е",
        _ => return None,
    })
}

#[cfg(test)]
#[path = "text_edit_tests.rs"]
mod tests;

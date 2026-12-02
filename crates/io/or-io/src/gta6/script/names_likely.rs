//! A table of texts a list grades likely: each row is proved by its hash, as any text is, but a
//! 32-bit hash meets the text of some other name by accident, so the printer writes such a text
//! only where it writes likely readings.

use std::collections::HashMap;

use super::{hash_of, Taken};
use crate::hash::literal_string_hash;

/// Takes one row, `0xHASH text`: the text must hash to the row's 32 bits; two texts for one hash leave it none.
pub(super) fn row(
    texts: &mut HashMap<u32, Option<String>>,
    fields: &[&str],
) -> Result<Taken, String> {
    let Some((hash, false)) = fields.first().and_then(|f| hash_of(f)) else {
        return Err("the line starts with no `0x` hash of eight digits or fewer".to_owned());
    };
    let text = fields.get(1).copied().unwrap_or("");
    if text.is_empty() {
        return Ok(Taken::Nothing);
    }
    let low = hash as u32;
    if u64::from(literal_string_hash(text.to_ascii_lowercase().as_bytes())) != hash {
        return Err(format!("`{text}` is not the text the row's hash is of"));
    }
    let new = match texts.get(&low) {
        None => {
            texts.insert(low, Some(text.to_owned()));
            true
        }
        Some(Some(held)) if held.eq_ignore_ascii_case(text) => false,
        Some(_) => {
            texts.insert(low, None);
            false
        }
    };
    Ok(Taken::Likely(usize::from(new)))
}

/// The one text the likely rows give `hash`; `None` for a value too small, or too near -1, to be a name's hash.
pub(super) fn text(texts: &HashMap<u32, Option<String>>, hash: u32) -> Option<&str> {
    let large = (0x1_0000..0xFFFF_0000).contains(&hash);
    texts.get(&hash)?.as_deref().filter(|_| large)
}

#[cfg(test)]
#[path = "names_likely_tests.rs"]
mod tests;

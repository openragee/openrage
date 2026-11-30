//! A byte array, or a bitset too wide for a value's 128 bits, edited in the form as hex with its
//! length kept, so the writer puts it back in the place it was read from.

use or_io::meta::Value;

use crate::ui::theme;

/// The widget tag the derived field list gives a byte array.
pub(super) const TAG: &str = "(byte array)";

// ponytail: a longer array stays in the Text tab, so no frame formats kilobytes of hex.
const MOST: usize = 1024;

/// Draws `value`, a byte array, as hex; text that parses to as many bytes replaces it.
pub(super) fn draw(ui: &mut egui::Ui, value: &mut Value, dirty: &mut bool) {
    let (shown, count) = match value {
        Value::ByteArray(bytes) if bytes.len() <= MOST => (hex(bytes), bytes.len()),
        _ => {
            ui.label(
                egui::RichText::new(tr!("(raw bytes: edit them in the Text tab)"))
                    .small()
                    .color(theme::TEXT_DIM),
            );
            return;
        }
    };
    let id = ui.id().with("meta_bytes_buf");
    let mut buf: String = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| shown.clone());
    let response = ui
        .add(
            egui::TextEdit::singleline(&mut buf)
                .desired_width(320.0)
                .font(egui::TextStyle::Monospace),
        )
        .on_hover_text(tr_n!(
            "{count} byte, as two hex digits; the length cannot change",
            "{count} bytes, two hex digits each; the length cannot change",
            count
        ));
    let focused = response.has_focus() || response.gained_focus();
    if !focused && buf != shown {
        buf = shown;
    }
    ui.data_mut(|d| d.insert_temp::<String>(id, buf.clone()));
    match parsed(&buf, count) {
        Some(bytes) if response.changed() => {
            if !matches!(value, Value::ByteArray(held) if *held == bytes) {
                *value = Value::ByteArray(bytes);
                *dirty = true;
            }
        }
        Some(_) => {}
        None => {
            ui.label(
                egui::RichText::new(tr!("Not that many bytes of hex: the value is unchanged"))
                    .small()
                    .color(theme::TEXT_DIM),
            );
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    let pairs: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
    pairs.join(" ")
}

/// `count` bytes from `text`, two hex digits each with any spacing; `None` for any other text.
fn parsed(text: &str, count: usize) -> Option<Vec<u8>> {
    let mut digits: Vec<u8> = text.bytes().collect();
    digits.retain(|b| !b.is_ascii_whitespace());
    if digits.len() != 2 * count || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    (digits.chunks(2))
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_of_the_same_length_parses_back_and_any_other_text_is_refused() {
        let bytes = vec![0x00, 0x7F, 0xA5, 0xFF];
        assert_eq!(hex(&bytes), "00 7F A5 FF");
        assert_eq!(parsed(&hex(&bytes), 4), Some(bytes.clone()));
        assert_eq!(parsed("007fa5FF", 4), Some(bytes));
        for wrong in ["00 7F A5", "00 7F A5 FF 01", "0 7F A5 FF", "00 7F A5 FG"] {
            assert_eq!(parsed(wrong, 4), None, "{wrong}");
        }
        assert_eq!(parsed("+0 7F A5 FF", 4), None, "a sign is no digit");
        assert_eq!(parsed("", 0), Some(Vec::new()));
    }
}

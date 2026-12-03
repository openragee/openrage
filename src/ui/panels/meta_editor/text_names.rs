//! A GTA VI hash value no table names, shown beside it by the name the harvested text holds.

use or_io::meta::Value;

use super::ctx::EditorCtx;
use crate::ui::theme;

/// The document's own string for `value`, else the vocabulary's marked name in a GTA VI form.
pub(super) fn draw(ui: &mut egui::Ui, ctx: &EditorCtx, value: &Value) {
    if let Some(name) = shown_name(ctx, value) {
        ui.label(egui::RichText::new(name).small().color(theme::TEXT_DIM));
    }
}

/// The name shown beside `value`: a 32-bit hash's, or the document's own string a 64-bit number
/// hashes from, as the Text panel names a `value="N"`.
fn shown_name(ctx: &EditorCtx, value: &Value) -> Option<String> {
    match value {
        Value::Hash(hash) => {
            let own = (hash.raw.is_empty())
                .then(|| ctx.strings.name(hash.hash).map(str::to_owned))
                .flatten();
            own.or_else(|| {
                (ctx.text_names)
                    .then(|| crate::state::meta_text_name(&ctx.install, hash))
                    .flatten()
            })
        }
        Value::UInt(wide) => (ctx.strings.name64(*wide).map(str::to_owned)).or_else(|| {
            (ctx.text_names)
                .then(|| wide_text_name(&crate::state::gta6_names::vocabulary(&ctx.install), *wide))
                .flatten()
        }),
        _ => None,
    }
}

/// The vocabulary's name for the 64-bit `wide`, marked as from the text.
fn wide_text_name(vocabulary: &or_io::gta6::names::Vocabulary, wide: u64) -> Option<String> {
    let name = vocabulary.name64(wide)?;
    Some(tr!("{name} (from the text)", name = name))
}

/// The sentence a document shows where its strings are enciphered and no key snapshot reads them.
pub(super) fn draw_needs_keys(ui: &mut egui::Ui, strings: &crate::state::DocumentStrings) {
    if strings.needs_keys {
        let said = crate::i18n::tr(crate::state::STRING_NAMES_NEED_KEYS).to_string();
        ui.label(egui::RichText::new(said).small().color(theme::TEXT_DIM));
    }
}

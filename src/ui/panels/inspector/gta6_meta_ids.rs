//! What a GTA VI headerless resource's header states and the table its word at 0x50 points at,
//! below its metadata document's facts.

use std::sync::Arc;

use or_io::meta::binary::rbm::gta6::{header_facts, HeaderFacts};
use or_io::meta::binary::rbm::gta6_ids::{id_table, uuid_text, IdTable};
use or_io::meta::binary::ContainerLayout;

use super::*;

/// The header's facts and the id table as read, or why it is not, kept per document: each read
/// scans the whole section.
type Read = Arc<Option<(HeaderFacts, Result<Option<IdTable>, String>)>>;

pub(super) fn draw(ui: &mut egui::Ui, doc_id: DocumentId, meta: &crate::state::MetaDocument) {
    let Some(ContainerLayout::Rbm(rbm)) = meta.layout.as_ref().map(|l| &l.container) else {
        return;
    };
    // A headerless resource has no RSC7 header of its own, and its document holds the virtual
    // section as it was read.
    if rbm.seal.is_some() {
        return;
    }
    let key = egui::Id::new(("gta6_meta_ids", doc_id));
    let read = match ui.data(|d| d.get_temp::<Read>(key)) {
        Some(read) => read,
        None => {
            let read: Read = Arc::new(
                header_facts(&meta.raw_bytes)
                    .ok()
                    .map(|facts| (facts, id_table(&meta.raw_bytes).map_err(|e| e.to_string()))),
            );
            ui.data_mut(|d| d.insert_temp(key, read.clone()));
            read
        }
    };
    let Some((facts, ids)) = &*read else {
        return;
    };
    ui.add_space(theme::SPACING_DEFAULT);
    ui.heading(tr!("Headerless resource"));
    ui.separator();
    grid(ui, "gta6_meta_header", |ui| {
        row(ui, tr!("Root block"), &rbm.header.root_block_id.to_string());
        let blocks = tr!(
            "{virtual_blocks} virtual and {physical_blocks} physical blocks",
            virtual_blocks = facts.virtual_blocks,
            physical_blocks = facts.physical_blocks
        );
        row(ui, tr!("Block map"), &blocks);
        let strings = match facts.strings {
            Some((entries, bytes)) => tr!(
                "{entries} entries, {bytes} blob bytes, not read: no key for them is known",
                entries = entries,
                bytes = bytes
            ),
            None => tr!("None").to_string(),
        };
        row(ui, tr!("String table"), &strings);
        let table = match ids {
            Ok(Some(table)) => tr!(
                "{count} at {at}, carried as read",
                count = table.entries.len(),
                at = format!("{:#X}", table.at)
            ),
            Ok(None) => tr!("None").to_string(),
            Err(why) => why.clone(),
        };
        row(ui, tr!("Ids at 0x50"), &table);
    });
    let Ok(Some(table)) = ids else {
        return;
    };
    let uuids = table.reads_as_uuids();
    ui.label(
        egui::RichText::new(match uuids {
            true => tr!("Every entry has a version 1 or 4 UUID's version and variant, so each reads as a UUID. What object an entry names is not known."),
            false => tr!("Not every entry has a UUID's version and variant, so each is shown as its bytes. What object an entry names is not known."),
        })
        .small()
        .color(theme::TEXT_SECONDARY),
    );
    let n = table.entries.len();
    egui::CollapsingHeader::new(format!("{} ({n})", tr!("Entries")))
        .id_salt(("gta6_meta_id_entries", doc_id))
        .default_open(true)
        .show(ui, |ui| {
            let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
            egui::ScrollArea::vertical()
                .id_salt(("gta6_meta_id_rows", doc_id))
                .max_height(320.0)
                .show_rows(ui, row_height, n, |ui, range| {
                    for i in range {
                        let e = &table.entries[i];
                        let text = match uuids {
                            true => uuid_text(e),
                            false => e.iter().map(|b| format!("{b:02X}")).collect(),
                        };
                        ui.monospace(format!("{i:>5}  {text}"));
                    }
                });
        });
}

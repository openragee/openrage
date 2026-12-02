//! `.rel` over real bytes: every container both installs ship opens, keeps
//! every item, and saves to its fixed point; every item of every `relType`
//! reads typed and writes back to its bytes; and a damaged item table is
//! refused by name rather than read.
//!
//! ⚠ Install-gated: `OPENRAGE_GAME_ROOT` names the installs, `;`-separated.
//! The `.rel` files sit inside archives, some nested, so each install's own
//! executable supplies the keys and the bundled snapshot the NG ones (D18).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use or_io::container::rpf::crypto::{extract_keys, Gta5Keys, Gta5RetailCryptoProvider};
use or_io::container::rpf::{RpfArchive, RpfCryptoProvider};
use or_io::rel::category::CategoryItem;
use or_io::rel::config::ConfigValue;
use or_io::rel::curve::CurveItem;
use or_io::rel::dynamic_mix::DynamicMixItem;
use or_io::rel::game_object::{GameObjectItem, TrainAudioSettings};
use or_io::rel::sound::SoundItem;
use or_io::rel::speech::SpeechItem;
use or_io::rel::synth::SynthItem;
use or_io::rel::{RelFile, RelIndex};
use or_test_support::{game_roots, skip_install, GAME_ROOT_ENV};

/// How deep a `.rpf` inside a `.rpf` is followed, as the install crawl does.
const MAX_NEST_DEPTH: u32 = 8;

fn provider(keys: &Arc<Gta5Keys>) -> Arc<dyn RpfCryptoProvider> {
    Arc::new(Gta5RetailCryptoProvider::new(Arc::clone(keys)))
}

fn walk_archive(
    archive: &Arc<RpfArchive>,
    label: &str,
    depth: u32,
    visit: &mut dyn FnMut(String, Result<Vec<u8>, String>),
) {
    for node in archive.nodes.iter().filter(|n| !n.is_dir()) {
        let name = node.name().to_ascii_lowercase();
        let path = format!("{label}/{}", node.path());
        let i = node.entry_index();
        if name.ends_with(".rpf") && depth < MAX_NEST_DEPTH {
            match archive.open_nested(i) {
                Ok(nested) => walk_archive(&Arc::new(nested), &path, depth + 1, visit),
                Err(e) => visit(path, Err(e.to_string())),
            }
        } else if name.ends_with(".rel") {
            visit(path, archive.read_entry(i).map_err(|e| e.to_string()));
        }
    }
}

/// Every `.rel` under `root`, loose or in an archive at any depth.
fn every_rel(root: &Path, visit: &mut dyn FnMut(String, Result<Vec<u8>, String>)) {
    let exe = ["GTA5_Enhanced.exe", "GTA5.exe"]
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("no game executable under {}", root.display()));
    let keys = Arc::new(extract_keys(&exe, &|_| {}).expect("keys from the install's executable"));
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let label = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let lower = label.to_ascii_lowercase();
            if lower.ends_with(".rel") {
                visit(label, std::fs::read(&path).map_err(|e| e.to_string()));
            } else if lower.ends_with(".rpf") {
                match RpfArchive::open_with(&path, provider(&keys)) {
                    Ok(archive) => walk_archive(&Arc::new(archive), &label, 0, visit),
                    Err(e) => visit(label, Err(e.to_string())),
                }
            }
        }
    }
}

/// One `relType` and index form's share of an install.
#[derive(Default)]
struct PerType {
    files: usize,
    items: usize,
    /// Item type id, the first byte of an item, → items.
    type_ids: BTreeMap<u8, usize>,
}

#[test]
fn every_shipped_rel_reads_and_saves_to_its_fixed_point() {
    let what = "every shipped .rel to its fixed point";
    let roots = game_roots();
    if roots.is_empty() {
        skip_install(what, format_args!("no install root; set {GAME_ROOT_ENV}"));
        return;
    }
    for root in roots {
        let (mut seen, mut identical) = (0usize, 0usize);
        let mut failed: Vec<String> = Vec::new();
        let mut census: BTreeMap<(u32, &'static str), PerType> = BTreeMap::new();
        every_rel(&root, &mut |label, bytes| {
            let bytes = match bytes {
                Ok(bytes) => bytes,
                // A nested archive that will not open is a `.rel` this run did
                // not see, so it fails rather than shrinking the census.
                Err(e) => return failed.push(format!("{label}: {e}")),
            };
            seen += 1;
            let file = match RelFile::from_bytes(&bytes) {
                Ok(file) => file,
                Err(e) => return failed.push(format!("{label}: open: {e}")),
            };
            let saved = match file.to_bytes() {
                Ok(saved) => saved,
                Err(e) => return failed.push(format!("{label}: save: {e}")),
            };
            let again = match RelFile::from_bytes(&saved) {
                Ok(again) => again,
                Err(e) => return failed.push(format!("{label}: reopen: {e}")),
            };
            if again.to_bytes().ok().as_deref() != Some(&saved[..]) {
                return failed.push(format!("{label}: the second save differs from the first"));
            }
            let (items, kept) = (file.items().unwrap(), again.items().unwrap());
            if items != kept {
                return failed.push(format!("{label}: the saved file's items differ"));
            }
            if saved == bytes {
                identical += 1;
            }
            let form = match file.index {
                RelIndex::Hashed(_) => "hashed",
                RelIndex::Named(_) => "named",
            };
            let per = census.entry((file.rel_type, form)).or_default();
            per.files += 1;
            per.items += items.len();
            for item in &items {
                *per.type_ids.entry(item.type_id()).or_default() += 1;
            }
        });
        println!(
            "{}: {seen} .rel, {identical} saved byte-identical",
            root.display()
        );
        for ((rel_type, form), per) in &census {
            println!(
                "  relType {rel_type}, {form} index: {} files, {} items, item type ids {:?}",
                per.files, per.items, per.type_ids
            );
        }
        assert!(
            failed.is_empty(),
            "{}: {} of {seen} failed:\n{}",
            root.display(),
            failed.len(),
            failed.join("\n")
        );
        assert!(seen > 0, "{}: no .rel found", root.display());
        assert_eq!(identical, seen, "{}", root.display());
    }
}

/// Each typed item's encoding, in index order, for a `relType` 4 file, and its kind's name.
fn typed_rel_type_4(file: &RelFile) -> Result<Vec<(Vec<u8>, &'static str)>, String> {
    let encoded = |bytes: or_io::Result<Vec<u8>>| bytes.map_err(|e| e.to_string());
    match file.index {
        RelIndex::Hashed(_) => file
            .speech_items()
            .map_err(|e| e.to_string())?
            .iter()
            .map(|item| Ok((encoded(item.encode())?, speech_kind(item))))
            .collect(),
        RelIndex::Named(_) => file
            .config_items()
            .map_err(|e| e.to_string())?
            .iter()
            .map(|item| Ok((encoded(item.encode())?, config_kind(&item.value))))
            .collect(),
    }
}

fn speech_kind(item: &SpeechItem) -> &'static str {
    match item {
        SpeechItem::VariationGroupInfoData(_) => "VariationGroupInfoData",
        SpeechItem::VoiceContextInfo(_) => "VoiceContextInfo",
        SpeechItem::VoiceContextInfoVarGroupData(_) => "VoiceContextInfoVarGroupData",
        SpeechItem::Voice(_) => "Voice",
        SpeechItem::BankNameTable(_) => "BankNameTable",
        SpeechItem::VoiceContextVariationMask(_) => "VoiceContextVariationMask",
    }
}

fn config_kind(value: &ConfigValue) -> &'static str {
    match value {
        ConfigValue::Int(_) => "Int",
        ConfigValue::UnsignedInt(_) => "UnsignedInt",
        ConfigValue::Float(_) => "Float",
        ConfigValue::String(_) => "String",
        ConfigValue::Vector3 { .. } => "Vector3",
        ConfigValue::VariableList(_) => "VariableList",
        ConfigValue::Slot(_) => "Slot",
        ConfigValue::WaveSlots(_) => "WaveSlots",
        ConfigValue::ErSettings(_) => "ERSettings",
    }
}

/// The spans of a file's indexed items in its data block, in index order.
fn spans(file: &RelFile) -> Vec<(usize, usize)> {
    match &file.index {
        RelIndex::Hashed(entries) => entries
            .iter()
            .map(|e| (e.offset as usize, e.length as usize))
            .collect(),
        RelIndex::Named(entries) => entries
            .iter()
            .map(|e| (e.offset as usize, e.length as usize))
            .collect(),
    }
}

#[test]
fn every_shipped_rel_type_4_item_reads_typed_and_writes_back_its_bytes() {
    let what = "every shipped relType 4 item, typed";
    let roots = game_roots();
    if roots.is_empty() {
        skip_install(what, format_args!("no install root; set {GAME_ROOT_ENV}"));
        return;
    }
    for root in roots {
        let (mut files, mut items) = (0usize, 0usize);
        let mut failed: Vec<String> = Vec::new();
        let mut census: BTreeMap<&'static str, usize> = BTreeMap::new();
        every_rel(&root, &mut |label, bytes| {
            let bytes = match bytes {
                Ok(bytes) => bytes,
                Err(e) => return failed.push(format!("{label}: {e}")),
            };
            let mut file = match RelFile::from_bytes(&bytes) {
                Ok(file) if file.rel_type == 4 => file,
                Ok(_) => return,
                Err(e) => return failed.push(format!("{label}: open: {e}")),
            };
            files += 1;
            let typed = match typed_rel_type_4(&file) {
                Ok(typed) => typed,
                Err(e) => return failed.push(format!("{label}: {e}")),
            };
            // Every item's bytes are cleared and only its typed form writes
            // them back, so a field the typed form drops shows in the save.
            let spans = spans(&file);
            for &(offset, length) in &spans {
                file.data[offset..offset + length].fill(0);
            }
            for ((offset, length), (encoded, kind)) in spans.into_iter().zip(typed) {
                if encoded.len() != length {
                    return failed.push(format!(
                        "{label}: a {kind} at {offset:#x} writes {} bytes, not {length}",
                        encoded.len()
                    ));
                }
                file.data[offset..offset + length].copy_from_slice(&encoded);
                *census.entry(kind).or_default() += 1;
                items += 1;
            }
            match file.to_bytes() {
                Ok(saved) if saved == bytes => {}
                Ok(_) => failed.push(format!("{label}: the typed items save other bytes")),
                Err(e) => failed.push(format!("{label}: save: {e}")),
            }
        });
        println!(
            "{}: {files} relType 4 files, {items} items typed",
            root.display()
        );
        for (kind, count) in &census {
            println!("  {kind}: {count}");
        }
        assert!(
            failed.is_empty(),
            "{}: {} failed:\n{}",
            root.display(),
            failed.len(),
            failed.join("\n")
        );
        assert!(items > 0, "{}: no relType 4 item found", root.display());
    }
}

/// An item of any `rel_type` but 4, typed and encoded, or why it stays bytes.
fn typed_item(rel_type: u32, body: &[u8]) -> Result<(Vec<u8>, &'static str), String> {
    macro_rules! typed {
        ($items:ty) => {
            <$items>::decode(body).and_then(|item| Ok((item.encode()?, item.type_name())))
        };
    }
    let typed = match rel_type {
        10 => typed!(SynthItem),
        15 => typed!(DynamicMixItem),
        16 => typed!(CurveItem),
        22 => typed!(CategoryItem),
        54 => typed!(SoundItem),
        149..=151 => typed!(GameObjectItem),
        _ => return Err(format!("relType {rel_type} has no typed form")),
    };
    typed.map_err(|e| e.to_string())
}

#[test]
fn every_other_shipped_rel_item_reads_typed_and_writes_back_its_bytes() {
    let what = "every shipped item of every relType but 4, typed";
    let roots = game_roots();
    if roots.is_empty() {
        skip_install(what, format_args!("no install root; set {GAME_ROOT_ENV}"));
        return;
    }
    for root in roots {
        let mut failed: Vec<String> = Vec::new();
        let mut census: BTreeMap<(u32, &'static str), usize> = BTreeMap::new();
        every_rel(&root, &mut |label, bytes| {
            let bytes = match bytes {
                Ok(bytes) => bytes,
                Err(e) => return failed.push(format!("{label}: {e}")),
            };
            let mut file = match RelFile::from_bytes(&bytes) {
                Ok(file) if file.rel_type != 4 => file,
                Ok(_) => return,
                Err(e) => return failed.push(format!("{label}: open: {e}")),
            };
            let mut typed = Vec::new();
            for (offset, length) in spans(&file) {
                let body = &file.data[offset..offset + length];
                match typed_item(file.rel_type, body) {
                    Ok((encoded, kind)) if encoded.len() == length => {
                        typed.push((offset, encoded, kind))
                    }
                    Ok((encoded, kind)) => failed.push(format!(
                        "{label}: a {kind} at {offset:#x} writes {} bytes, not {length}",
                        encoded.len()
                    )),
                    Err(e) => failed.push(format!(
                        "{label}: class id {} at {offset:#x}, {length} bytes: {e}",
                        body[0]
                    )),
                }
            }
            // Every typed item's bytes are cleared and only its typed form
            // writes them back, so a field the typed form drops shows in the save.
            for (offset, encoded, _) in &typed {
                file.data[*offset..offset + encoded.len()].fill(0);
            }
            for (offset, encoded, kind) in typed {
                file.data[offset..offset + encoded.len()].copy_from_slice(&encoded);
                *census.entry((file.rel_type, kind)).or_default() += 1;
            }
            match file.to_bytes() {
                Ok(saved) if saved == bytes => {}
                Ok(_) => failed.push(format!("{label}: the typed items save other bytes")),
                Err(e) => failed.push(format!("{label}: save: {e}")),
            }
        });
        let typed: usize = census.values().sum();
        println!(
            "{}: {typed} items of every relType but 4 typed",
            root.display()
        );
        for ((rel_type, kind), count) in &census {
            println!("  relType {rel_type} {kind}: {count}");
        }
        assert!(
            failed.is_empty(),
            "{}: {} failed:\n{}",
            root.display(),
            failed.len(),
            failed.join("\n")
        );
        assert!(
            typed > 0,
            "{}: no item of a relType but 4 found",
            root.display()
        );
    }
}

fn u32s(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A container laid out by hand: two items, a name table of one, an index
/// keyed by hash, one hash offset and one pack offset.
fn hand_built() -> Vec<u8> {
    let data = u32s(&[0x0055_0000, 0x0000_0103, 0x1111_1111, 0x0000_0002]);
    let mut out = u32s(&[10, data.len() as u32]);
    out.extend_from_slice(&data);
    // Name table: its length, the count, one offset, one name.
    out.extend(u32s(&[4 + 4 + 4, 1, 0]));
    out.extend_from_slice(b"abc\0");
    // Index: two items, keyed by hash.
    out.extend(u32s(&[2, 0xAAAA_0001, 4, 8, 0xAAAA_0002, 12, 4]));
    // Hash table, then pack table, each offset counted from the file's start:
    // 16 is 8 bytes into the data block.
    out.extend(u32s(&[1, 16, 1, 16]));
    out
}

/// The byte offset of the second index entry's length word.
fn second_entry_length_at(bytes: &[u8]) -> usize {
    bytes.len() - 4 * 4 - 4
}

#[test]
fn a_corrupted_item_table_is_refused_by_name() {
    let mut bytes = hand_built();
    let at = second_entry_length_at(&bytes);
    bytes[at..at + 4].copy_from_slice(&0x100u32.to_le_bytes());
    let why = RelFile::from_bytes(&bytes).unwrap_err().to_string();
    assert!(why.contains("item table"), "{why}");

    let mut empty = hand_built();
    empty[at..at + 4].copy_from_slice(&0u32.to_le_bytes());
    let why = RelFile::from_bytes(&empty).unwrap_err().to_string();
    assert!(why.contains("item table"), "{why}");
}

#[test]
fn an_older_shorter_game_object_leaves_its_newer_fields_out() {
    // Class id 53 and 38 words: a TrainAudioSettings that stops before
    // `shockwave_intensity_scale`, as the base Legacy game data's do.
    let mut short = vec![0u8; 4 * 39];
    short[0] = 53;
    let GameObjectItem::TrainAudioSettings(mut item) = GameObjectItem::decode(&short).unwrap()
    else {
        panic!("class id 53 is a TrainAudioSettings");
    };
    assert_eq!(item.shockwave_intensity_scale, None);
    assert_eq!(item.shockwave_radius_scale, None);
    let encode = |item: &TrainAudioSettings| {
        GameObjectItem::TrainAudioSettings(Box::new(item.clone())).encode()
    };
    assert_eq!(encode(&item).unwrap(), short);

    item.shockwave_intensity_scale = Some(1.0);
    item.shockwave_radius_scale = Some(2.0);
    let mut full = short.clone();
    full.extend(u32s(&[1f32.to_bits(), 2f32.to_bits()]));
    assert_eq!(encode(&item).unwrap(), full);

    item.shockwave_intensity_scale = None;
    let why = encode(&item).unwrap_err().to_string();
    assert!(why.contains("newer field"), "{why}");
}

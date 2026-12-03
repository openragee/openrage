//! The lines a scanned keyed-blob descriptor, asset index or neighbour table opens to: its fields,
//! then what of it is not known.

use or_io::gta6::headerless::{AssetIndex, KeyedBlobDescriptor, NeighbourTable};

use super::InstallSession;

/// A 64-bit key by the name the harvested vocabulary holds for it, else `hash_` and its digits.
fn key_name(install: &InstallSession, key: u64) -> String {
    crate::state::gta6_names::said64(install, key)
}

/// A descriptor's key, stream length, pair and words.
pub(in crate::state) fn descriptor_lines(d: &KeyedBlobDescriptor, lines: &mut Vec<String>) {
    let words: Vec<String> = d.words.iter().map(|w| format!("{w:#X}")).collect();
    lines.push(tr!(
        "A descriptor of the keyed blob of key {key}, the blob after it that states the same key: a stream of {size} and the pair {first}, {second} at 0x50.",
        key = format!("{:016X}", d.key),
        size = or_job::human_bytes(d.stream.len() as u64),
        first = d.pair[0],
        second = d.pair[1],
    ));
    lines.push(tr!(
        "Its words at 0x30 to 0x44 are {words}. Their units and the stream's grammar are not known, so the stream is kept as it is.",
        words = words.join(", "),
    ));
}

/// An asset index's assets with their value records, then each key of tables 1 to 4 with its assets.
pub(in crate::state) fn index_lines(
    install: &InstallSession,
    index: &AssetIndex,
    lines: &mut Vec<String>,
) {
    lines.push(tr!(
        "An asset index of {assets} assets, each keyed by the 64-bit hash of its name. What an asset's value record holds is not known, so it is kept as it is.",
        assets = index.assets.len(),
    ));
    for (key, at) in &index.assets {
        lines.push(tr!(
            "Asset {key}: its value record at {at}.",
            key = key_name(install, *key),
            at = format!("{at:#X}"),
        ));
    }
    for (t, group) in index.groups.iter().enumerate() {
        for (key, listed) in group {
            let listed: Vec<String> = listed.iter().map(|a| key_name(install, *a)).collect();
            lines.push(tr!(
                "Table {table}, key {key}: the assets {assets}.",
                table = t + 1,
                key = key_name(install, *key),
                assets = listed.join(", "),
            ));
        }
    }
}

/// A neighbour table's element count, then each element's four neighbours.
pub(in crate::state) fn neighbour_lines(table: &NeighbourTable, lines: &mut Vec<String>) {
    lines.push(tr!(
        "A table of {elements} elements of four neighbours each, every one another element's index. Which mesh it belongs to is not known.",
        elements = table.elements.len(),
    ));
    for (i, [a, b, c, d]) in table.elements.iter().enumerate() {
        lines.push(tr!(
            "Element {index}: {a}, {b}, {c} and {d}.",
            index = i,
            a = a,
            b = b,
            c = c,
            d = d,
        ));
    }
}

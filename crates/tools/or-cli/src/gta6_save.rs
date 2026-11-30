//! `openrage-cli gta6-save`: what a GTA VI save container states, a value of a story save read
//! or replaced into a new file or a console story save's version folder, and the key a name hashes to.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::process::ExitCode;

use or_io::container::rpf::GTA6_EXE_ENV;
use or_io::gta6::save::{self, AsavHeader, Block, Jsav, SaveKind, Slayer1};
use or_io::gta6::save_codec::{story_meta, StorySave};
use or_io::gta6::save_crypto::SaveCipher;
use or_io::gta6::save_stats::{self, StatKey};
use or_io::gta6::save_story::{self, Inventory};

const USAGE: &str = "usage: gta6-save info <file | slot> [--exe <exe>]\n       \
     gta6-save get <file | slot> <block> <path> [--exe <exe>]\n       \
     gta6-save set <file | slot> <block> <path> <json> <out> [--exe <exe>]\n       \
     gta6-save money <file | slot> [--exe <exe>]\n       \
     gta6-save money max <file | slot> <out> [--exe <exe>]\n       \
     gta6-save money set <file | slot> <cash-slot> <amount> <out> [--exe <exe>]\n       \
     gta6-save unlock <file | slot> <unlock> [on | off | <state> <out>] [--exe <exe>]\n       \
     gta6-save into <slot> <story-slot> <out> [--exe <exe>]\n       \
     gta6-save key <name>...\n\
     money lists the cash of each inventory record: in the wallet, on the BuckMe account and in \
     the BuckMe savings, then every cash slot; max states each slot's measured cap, set states \
     <amount> for every cash item of <cash-slot>. unlock states an unlock's state, and with on, \
     off or a number writes it: unlock 0x35FBEA7B is the BuckMe freeze, frozen while on. into \
     writes the story of <story-slot> under the identity of <slot>, so one slot's save loads from \
     another: the game's autosave replaces its own slot whenever the pause menu opens. \
     <slot> is a story save's version folder (SARC00xx~...\\vN) holding 0, 1 and manifest; set \
     writes all three into <out>, a folder. The game drops a statistics block whose values were \
     edited, so set leaves that block alone. Its encrypted file 0 is read with the cipher of game_scarlett_master.exe, from --exe or OPENRAGE_GTA6_EXE. \
     <block> is a block's id in hex (0x...) or its name; <path> is steps joined by '/', each a \
     name, a key as the file writes it ($0x..., $x) or an array index, from inside the block";

pub fn run(args: &[String]) -> ExitCode {
    let mut exe = None;
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--exe" => match it.next() {
                Some(path) => exe = Some(path.as_str()),
                None => return crate::usage_error(USAGE),
            },
            _ => rest.push(arg.clone()),
        }
    }
    let done = match rest.split_first() {
        Some((verb, [file])) if verb == "info" => info(file, exe),
        Some((verb, [file, block, path])) if verb == "get" => get(file, block, path, exe),
        Some((verb, [file, block, path, json, out])) if verb == "set" => {
            set(file, block, path, json, out, exe)
        }
        Some((verb, [file])) if verb == "money" => money(file, exe),
        Some((verb, [sub, file, out])) if verb == "money" && sub == "max" => {
            money_edit(file, None, out, exe)
        }
        Some((verb, [sub, file, slot, amount, out])) if verb == "money" && sub == "set" => {
            money_edit(file, Some((slot, amount)), out, exe)
        }
        Some((verb, [file, name])) if verb == "unlock" => unlock(file, name, None, exe),
        Some((verb, [file, name, state, out])) if verb == "unlock" => {
            unlock(file, name, Some((state, out)), exe)
        }
        Some((verb, [slot, source, out])) if verb == "into" => into(slot, source, out, exe),
        Some((verb, names)) if verb == "key" && !names.is_empty() => {
            for name in names {
                println!("{}  {name}", save::key_text(name));
            }
            Ok(())
        }
        _ => return crate::usage_error(USAGE),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::from(1)
        }
    }
}

fn read(file: &str) -> Result<Vec<u8>, String> {
    std::fs::read(file).map_err(|e| format!("{file}: {e}"))
}

fn header_lines(h: &AsavHeader) -> Vec<String> {
    let kind = match h.kind {
        1 => "a packed story save",
        2 => "settings",
        3 => "a profile record",
        _ => "a kind not measured",
    };
    vec![
        format!("  kind          {} ({kind})", h.kind),
        format!("  title         {}", h.title),
        format!("  slot          {}", h.slot),
        format!("  time          {} s since 1970, UTC", h.time),
        format!(
            "  payload       at {:#X}; size stated {}, stored size stated {}",
            h.payload_offset, h.size, h.stored_size
        ),
        format!(
            "  checksum      {:#010X}, the RAGE joaat of the header; recomputed on save",
            h.checksum
        ),
        format!(
            "  not named     the words at 0x0C and 0x10: {:#X} and {:#X}",
            h.word_0c, h.word_10
        ),
    ]
}

/// The names the metadata names hold, GTA VI's parser names among them, each by the hash a save
/// writes for it.
fn key_names() -> HashMap<u32, String> {
    crate::meta::schema();
    let _title = or_io::meta::binary::hash_index::title_names();
    (or_io::meta::binary::hash_index::default_hash_index().names())
        .map(|name| (save::key_hash(name), name.to_owned()))
        .collect()
}

/// The distinct hashed keys the blocks' texts write, and how many of them `names` names.
fn key_tally<'a>(
    texts: impl IntoIterator<Item = &'a str>,
    names: &HashMap<u32, String>,
) -> (usize, usize) {
    let mut keys = BTreeSet::new();
    for text in texts {
        // A key is `"$0x`, eight hex digits and `"`, then a colon.
        for (at, _) in text.match_indices("\"$0x") {
            let key = text.get(at + 1..at + 12).and_then(save::parse_key);
            let after = text.get(at + 12..).unwrap_or_default();
            if after
                .strip_prefix('"')
                .is_some_and(|rest| rest.trim_start().starts_with(':'))
            {
                keys.extend(key);
            }
        }
    }
    let named = keys.iter().filter(|key| names.contains_key(key)).count();
    (named, keys.len())
}

fn block_line(group: &str, block: &Block, names: &HashMap<u32, String>) -> String {
    let keys = match block.keys() {
        Some((_, inner)) if inner == block.hash => "keyed by its id".to_string(),
        Some((_, inner)) => format!("keyed {inner:#010X}, not its id"),
        None => "its outer keys are not two hashes".to_string(),
    };
    let name = names.get(&block.hash).map_or("", String::as_str);
    format!(
        "    {group} {:#010X} {name}  flags {}, {} bytes; {keys}",
        block.hash,
        block.flags,
        block.text.len()
    )
}

/// The save cipher of the executable `--exe` or `OPENRAGE_GTA6_EXE` names.
fn cipher(exe: Option<&str>) -> Result<SaveCipher, String> {
    let path = (exe.map(str::to_owned))
        .or_else(|| std::env::var(GTA6_EXE_ENV).ok())
        .ok_or_else(|| {
            format!(
                "a story save's file 0 is encrypted: pass --exe with the path to \
                 game_scarlett_master.exe, or set {GTA6_EXE_ENV}"
            )
        })?;
    SaveCipher::from_exe(&read(&path)?).map_err(|e| format!("{path}: {e}"))
}

/// A story save's version folder: its file `0` opened, and files `1` and `manifest` as they stand.
struct Slot {
    save: StorySave,
    cipher: SaveCipher,
    file0: Vec<u8>,
    meta: Vec<u8>,
    manifest: Vec<u8>,
}

fn open_slot(dir: &str, exe: Option<&str>) -> Result<Slot, String> {
    let part = |name: &str| read(&Path::new(dir).join(name).to_string_lossy());
    let file0 = part("0")?;
    let cipher = cipher(exe)?;
    let save = StorySave::open(&file0, &cipher).map_err(|e| format!("{dir}: file 0: {e}"))?;
    Ok(Slot {
        save,
        cipher,
        file0,
        meta: part("1")?,
        manifest: part("manifest")?,
    })
}

impl Slot {
    /// Write files `0`, `1` and `manifest` into the folder `out`; the size of the new file `0`.
    fn write(&self, out: &str) -> Result<usize, String> {
        let file0 = (self.save.save(&self.cipher)).map_err(|e| e.to_string())?;
        let meta = story_meta(&self.meta, &file0).map_err(|e| format!("file 1: {e}"))?;
        std::fs::create_dir_all(out).map_err(|e| format!("{out}: {e}"))?;
        for (name, bytes) in [("0", &file0), ("1", &meta), ("manifest", &self.manifest)] {
            let path = Path::new(out).join(name);
            std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(file0.len())
    }
}

/// The blocks of a story save, one line each, and how many of its keys have names.
fn print_blocks(story: &Jsav) {
    let names = key_names();
    for block in &story.code {
        println!("{}", block_line("code  ", block, &names));
    }
    for block in &story.script {
        println!("{}", block_line("script", block, &names));
    }
    let (named, keys) = key_tally(story.blocks().map(|b| b.text.as_str()), &names);
    println!(
        "  keys          {named} of its {keys} distinct hashed keys are the hash, case kept, of a name the metadata names hold"
    );
}

/// What a decrypted story save states: its tag, its mission counters, its progress and its blocks.
fn print_sealed(save: &StorySave) {
    println!(
        "  tag           verified: the HMAC-SHA-256 of the header and the encrypted body\n  \
         JSAV          {} code blocks and {} script blocks",
        save.jsav.code.len(),
        save.jsav.script.len()
    );
    match save.stats() {
        Ok(stats) => {
            let completions: Vec<_> = (stats.entries())
                .filter(|(container, ..)| *container == save_stats::COMPLETIONS)
                .map(|(.., value)| value.as_f64().unwrap_or(0.0))
                .collect();
            println!(
                "  missions      {} of {} completion counters above zero",
                completions.iter().filter(|n| **n > 0.0).count(),
                completions.len()
            );
            let progress = StatKey::new(save_stats::PROGRESS, None, save_stats::STORY);
            let categories: Vec<_> = (stats.entries())
                .filter(|(_, key, _)| {
                    key.name == progress.name && key.sub != 0 && key.context == progress.context
                })
                .map(|(.., value)| value.as_f64().unwrap_or(0.0))
                .collect();
            println!(
                "  progress      {} of {} {} categories of {} at 100",
                categories.iter().filter(|n| **n >= 100.0).count(),
                categories.len(),
                save_stats::PROGRESS,
                save_stats::STORY
            );
        }
        Err(e) => println!("  statistics    not read: {e}"),
    }
    print_blocks(&save.jsav);
}

fn info(file: &str, exe: Option<&str>) -> Result<(), String> {
    if Path::new(file).is_dir() {
        let slot = open_slot(file, exe)?;
        println!("a story save's version folder");
        for line in header_lines(slot.save.header()) {
            println!("{line}");
        }
        let meta = match story_meta(&slot.meta, &slot.file0) {
            Ok(restated) if restated == slot.meta => "states file 0's size, hash and sizes".into(),
            Ok(_) => "is stale: it does not state file 0's size, hash and sizes".into(),
            Err(e) => e.to_string(),
        };
        println!("  file 1        {meta}");
        print_sealed(&slot.save);
        return Ok(());
    }
    let bytes = read(file)?;
    match SaveKind::of(&bytes).ok_or_else(|| save::SaveError::NotASave.to_string())? {
        SaveKind::Story => {
            let story = Jsav::open(&bytes).map_err(|e| e.to_string())?;
            println!(
                "JSAV version {}: a story save of {} code blocks and {} script blocks",
                save::JSAV_VERSION,
                story.code.len(),
                story.script.len()
            );
            let same = story.save().is_ok_and(|written| written == bytes);
            let rebuild = if same {
                "byte-identical"
            } else {
                "differs from the file"
            };
            println!("  rebuild       {rebuild}");
            print_blocks(&story);
        }
        SaveKind::Record => {
            let record = save::Asav::open(&bytes).map_err(|e| e.to_string())?;
            println!(
                "ASAV version {}: a header and {} payload bytes",
                save::ASAV_VERSION,
                record.payload.len()
            );
            for line in header_lines(&record.header) {
                println!("{line}");
            }
            if record.header.kind == 1 {
                let cipher = cipher(exe)?;
                let story = StorySave::open(&bytes, &cipher).map_err(|e| e.to_string())?;
                print_sealed(&story);
                return Ok(());
            }
            let json = (record.text())
                .is_some_and(|t| serde_json::from_str::<serde_json::Value>(t).is_ok());
            let payload = if json {
                "JSON text"
            } else {
                "not JSON text: not decoded"
            };
            println!("  payload is    {payload}");
        }
        SaveKind::Packed => {
            let packed = Slayer1::read(&bytes).map_err(|e| e.to_string())?;
            println!(
                "SLAYER1 version {}: a packed copy named {}, {} payload bytes stated",
                save::ASAV_VERSION,
                packed.name,
                packed.payload_size
            );
            for line in header_lines(&packed.header) {
                println!("{line}");
            }
            println!(
                "  not read      its body, compressed or encrypted; the plain JSAV beside it \
                 holds the same save"
            );
        }
    }
    Ok(())
}

/// The id `block` names: hex digits after `0x`, else the hash of a name.
fn block_id(block: &str) -> Result<u32, String> {
    match block
        .strip_prefix("0x")
        .or_else(|| block.strip_prefix("0X"))
    {
        Some(hex) => u32::from_str_radix(hex, 16).map_err(|e| format!("{block}: {e}")),
        None => Ok(save::key_hash(block)),
    }
}

/// The keys from the block's root to `path`: the block's two outer keys, then each step, a name hashed.
fn steps(block: &Block, path: &str) -> Vec<String> {
    let outer = block.keys().map(|(group, inner)| [group, inner]);
    let outer = outer
        .into_iter()
        .flatten()
        .map(|hash| format!("$0x{hash:08x}"));
    let inner = path.split('/').filter(|s| !s.is_empty()).map(|step| {
        let written = step.starts_with('$') || step.bytes().all(|b| b.is_ascii_digit());
        if written {
            step.to_string()
        } else {
            save::key_text(step)
        }
    });
    outer.chain(inner).collect()
}

/// A story save to edit: a plain `JSAV` file, or a version folder whose file `0` is encrypted.
enum Story {
    Plain(Jsav),
    Slot(Box<Slot>),
}

impl Story {
    fn open(file: &str, exe: Option<&str>) -> Result<Self, String> {
        if Path::new(file).is_dir() {
            return open_slot(file, exe).map(|slot| Self::Slot(Box::new(slot)));
        }
        let bytes = read(file)?;
        if SaveKind::of(&bytes) == Some(SaveKind::Record) {
            return Err(format!(
                "{file}: an ASAV file is edited through the version folder that holds it, so its \
                 file 1 is written to match"
            ));
        }
        Jsav::open(&bytes)
            .map(Self::Plain)
            .map_err(|e| format!("{file}: {e}"))
    }

    fn jsav(&mut self) -> &mut Jsav {
        match self {
            Self::Plain(jsav) => jsav,
            Self::Slot(slot) => &mut slot.save.jsav,
        }
    }

    /// Write the story to `out`, a file for a plain one and a folder for a slot; the bytes written.
    fn write(&self, out: &str) -> Result<usize, String> {
        match self {
            Self::Plain(jsav) => {
                let bytes = jsav.save().map_err(|e| e.to_string())?;
                std::fs::write(out, &bytes).map_err(|e| format!("{out}: {e}"))?;
                Ok(bytes.len())
            }
            Self::Slot(slot) => slot.write(out),
        }
    }
}

fn no_block(id: u32) -> String {
    format!("the save has no block {id:#010X}")
}

fn get(file: &str, block: &str, path: &str, exe: Option<&str>) -> Result<(), String> {
    let (mut story, id) = (Story::open(file, exe)?, block_id(block)?);
    let block = story.jsav().block_mut(id).ok_or_else(|| no_block(id))?;
    let steps = steps(block, path);
    let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
    let value =
        (block.get(&steps)).ok_or_else(|| format!("no value lies at {}", steps.join("/")))?;
    println!("{value}");
    Ok(())
}

fn set(
    file: &str,
    block: &str,
    path: &str,
    json: &str,
    out: &str,
    exe: Option<&str>,
) -> Result<(), String> {
    let (mut story, id) = (Story::open(file, exe)?, block_id(block)?);
    if id == save_stats::STATS_BLOCK && matches!(story, Story::Slot(_)) {
        return Err(format!(
            "block {id:#010X} holds the statistics, and the game drops it, every stat reset, once \
             a value in it is edited"
        ));
    }
    let block = story.jsav().block_mut(id).ok_or_else(|| no_block(id))?;
    let steps = steps(block, path);
    let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
    block.set(&steps, json).map_err(|e| e.to_string())?;
    let size = story.write(out)?;
    println!(
        "wrote {out}: {size} bytes, block {id:#010X} edited at {}",
        steps.join("/")
    );
    Ok(())
}

/// The cash of each inventory record: under the three containers, then slot by slot.
fn money(file: &str, exe: Option<&str>) -> Result<(), String> {
    let mut story = Story::open(file, exe)?;
    let id = save_story::INVENTORY_BLOCK;
    let block = story.jsav().block_mut(id).ok_or_else(|| no_block(id))?;
    let inventory = Inventory::read(block).map_err(|e| e.to_string())?;
    let records: BTreeSet<usize> = inventory.cash().map(|item| item.record).collect();
    for record in records {
        println!("record {record}");
        for (name, container) in [
            ("wallet", save_story::WALLET),
            ("BuckMe account", save_story::BUCKME_ACCOUNT),
            ("BuckMe savings", save_story::BUCKME_SAVINGS),
        ] {
            println!("  {name:<15} {}", inventory.cash_under(record, container));
        }
        // One line for each slot under each holder: how many cash items, and their sum.
        let mut slots: Vec<(String, u32, usize, i64)> = Vec::new();
        for item in inventory.cash().filter(|item| item.record == record) {
            let holders: Vec<String> = (inventory.holders(item).iter())
                .map(|holder| format!("{:#010X}", holder.key))
                .collect();
            let holders = holders.join(" in ");
            match (slots.iter_mut()).find(|(held, slot, ..)| *held == holders && *slot == item.slot)
            {
                Some(line) => (line.2, line.3) = (line.2 + 1, line.3 + item.count),
                None => slots.push((holders, item.slot, 1, item.count)),
            }
        }
        for (holders, slot, items, sum) in slots {
            let cap = save_story::cash_cap(slot).map_or("no cap measured".to_owned(), |cap| {
                format!("cap {cap} an item")
            });
            println!("  slot {slot:#010X}  {sum} in {items} item(s), {cap}; in {holders}");
        }
    }
    Ok(())
}

/// Every capped cash slot at its cap, or every cash item of one slot at an amount, written to `out`.
fn money_edit(
    file: &str,
    set: Option<(&String, &String)>,
    out: &str,
    exe: Option<&str>,
) -> Result<(), String> {
    let mut story = Story::open(file, exe)?;
    let id = save_story::INVENTORY_BLOCK;
    let block = story.jsav().block_mut(id).ok_or_else(|| no_block(id))?;
    let changed = match set {
        None => save_story::max_cash(block).map_err(|e| e.to_string())?,
        Some((slot, amount)) => {
            let slot = block_id(slot)?;
            let amount: i64 = amount.parse().map_err(|e| format!("{amount}: {e}"))?;
            let inventory = Inventory::read(block).map_err(|e| e.to_string())?;
            let items: Vec<_> = inventory.cash().filter(|item| item.slot == slot).collect();
            if items.is_empty() {
                return Err(format!("no cash item sits in slot {slot:#010X}"));
            }
            for item in &items {
                save_story::set_count(block, item, amount).map_err(|e| e.to_string())?;
            }
            items.len()
        }
    };
    let size = story.write(out)?;
    println!("wrote {out}: {size} bytes, {changed} cash item(s) restated");
    Ok(())
}

/// An unlock's state, printed, or written to `out` as on, off or a number.
fn unlock(
    file: &str,
    name: &str,
    write: Option<(&String, &String)>,
    exe: Option<&str>,
) -> Result<(), String> {
    let (mut story, hash) = (Story::open(file, exe)?, block_id(name)?);
    let id = save_story::UNLOCKS_BLOCK;
    let block = story.jsav().block_mut(id).ok_or_else(|| no_block(id))?;
    let state = (save_story::unlock_state(block, hash).map_err(|e| e.to_string())?)
        .ok_or_else(|| format!("the save lists no unlock {hash:#010X}"))?;
    let Some((to, out)) = write else {
        let reads = match u8::try_from(state) {
            Ok(save_story::UNLOCKED) => "on",
            Ok(save_story::LOCKED) => "off",
            _ => "a state not measured",
        };
        println!("unlock {hash:#010X}: state {state} ({reads})");
        return Ok(());
    };
    let to = match to.as_str() {
        "on" => save_story::UNLOCKED,
        "off" => save_story::LOCKED,
        number => number.parse().map_err(|e| format!("{number}: {e}"))?,
    };
    save_story::set_unlock_state(block, hash, to).map_err(|e| e.to_string())?;
    let size = story.write(out)?;
    println!("wrote {out}: {size} bytes, unlock {hash:#010X} state {state} -> {to}");
    Ok(())
}

/// The story of the version folder `source` written under the identity of the version folder `slot`.
fn into(slot: &str, source: &str, out: &str, exe: Option<&str>) -> Result<(), String> {
    let mut target = open_slot(slot, exe)?;
    target.save.jsav = open_slot(source, exe)?.save.jsav;
    let size = target.write(out)?;
    println!(
        "wrote {out}: {size} bytes, the story of {source} as slot {}",
        target.save.header().slot
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_a_save_writes_are_counted_once_each_and_by_the_names_that_hash_to_them() {
        let names = HashMap::from([(save::key_hash("ZqHealth"), "ZqHealth".to_string())]);
        let health = save::key_text("ZqHealth");
        let texts = [
            format!("{{\"{health}\":1,\"$0x0000002a\":{{\"{health}\":2}}}}"),
            // A reserved key, a key cut short and a value written as a key is are no keys.
            "{\"$x\":\"$0x0000002b\",\"$0x12\":0,\"$0x0000002c\":0}".to_string(),
        ];
        assert_eq!(key_tally(texts.iter().map(String::as_str), &names), (1, 3));
        assert_eq!(key_tally([], &names), (0, 0));
    }

    #[test]
    fn a_path_s_names_are_hashed_and_its_written_keys_and_indices_kept() {
        let group = save::key_text("Group");
        let text = format!("{{\"{group}\":{{\"$0x0000002a\":{{}}}}}}");
        // A story save of that one block, laid out by hand.
        let mut bytes = b"JSAV".to_vec();
        for word in [3u32, 1, 0, 0x2A, 1, 0, 0x30, text.len() as u32] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.resize(0x30, 0);
        bytes.extend_from_slice(text.as_bytes());
        bytes.resize(bytes.len().next_multiple_of(16), 0);
        let story = Jsav::open(&bytes).expect("opens");
        assert_eq!(
            steps(&story.code[0], "Position/$x/3/"),
            [
                group,
                "$0x0000002a".to_string(),
                save::key_text("Position"),
                "$x".to_string(),
                "3".to_string()
            ]
        );
        assert_eq!(block_id("0x2A"), Ok(0x2A));
        assert_eq!(block_id("Name"), Ok(save::key_hash("Name")));
        let names = HashMap::from([(0x2A, "ZqStructure".to_string())]);
        let line = block_line("code  ", &story.code[0], &names);
        assert!(line.ends_with("keyed by its id") && line.contains(" ZqStructure "));
    }
}

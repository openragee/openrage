//! What a GTA VI story save states about its players, by block: the items they hold and the cash
//! among them, the unlocks, each character's flags and physique, the content completed and the
//! things discovered.
//!
//! Every edit goes through [`Block`]'s own text edits, so it replaces or adds only the values it
//! names. The layouts and constants were measured on saves of the Xbox build 1.0.2.1 and
//! against the running game; a save the game wrote back after loading an edit is what proves an
//! edit here. The statistics block is another matter, see [`save_stats`](super::save_stats).

use serde_json::Value;

use crate::gta6::save::{Block, SaveError};

/// The group the engine's own blocks are keyed under.
pub const CODE_GROUP: &str = "$0x7a47cb05";
/// The group the script's blocks are keyed under.
pub const SCRIPT_GROUP: &str = "$0x24d043f2";
/// The key a script block holds its data under.
pub const SCRIPT_DATA: &str = "$0x45a134ec";

/// The inventory block: one record for each owner of items.
pub const INVENTORY_BLOCK: u32 = 0xD3F5_9A5E;
const RECORDS: &str = "$0x789bdd41";
/// A record's list of the ids its items name as parents.
const PARENTS: &str = "$0xd558e4da";
/// A record's list of one code for each item: its row shifted left by four, or its group's number.
const CODES: &str = "$0xabb1e011";
/// The group of a record that holds what a player carries and owns, and its number in a code.
pub const MAIN_GROUP: &str = "$0xfc8f2620";
const MAIN_GROUP_CODE: u64 = 1;
const IDS: &str = "$0xb4bfeab1";
const PARENT_INDEX: &str = "$0xc5730137";
const KEYS: &str = "$0xbe8e255c";
const SLOTS: &str = "$0x12ae4287";
const COUNTS: &str = "$0xe3fead7a";
const MARKS: &str = "$0x63b44f39";

/// The item key of cash: its count is an amount of dollars.
pub const CASH: u32 = 0x7C40_7083;
/// The container a character's pocket cash sits under, in a pocket of its own.
pub const WALLET: u32 = 0x7B78_A969;
/// The container whose pockets hold the balance the BuckMe app shows on its card.
pub const BUCKME_ACCOUNT: u32 = 0x33D9_3B8C;
/// The container whose pockets hold the BuckMe savings.
pub const BUCKME_SAVINGS: u32 = 0x3CC1_25DE;
/// The slot a pocket takes in its container.
pub const POCKET_SLOT: u32 = 0x58DD_14DA;

/// A place cash sits in: a pocket of a container, and the slot of that pocket the cash takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CashPlace {
    pub container: u32,
    pub pocket: u32,
    pub slot: u32,
    /// The most one cash item holds there, as the running game states it.
    pub cap: i64,
}

const fn place(container: u32, pocket: u32, slot: u32, cap: i64) -> CashPlace {
    CashPlace {
        container,
        pocket,
        slot,
        cap,
    }
}

/// The places measured: the wallet's pocket, three pockets of the BuckMe account and four of the savings.
pub const CASH_PLACES: &[CashPlace] = &[
    place(WALLET, 0xED7F_9A66, 0xF824_8DC6, 20_000),
    place(BUCKME_ACCOUNT, 0x3389_4998, 0x81CC_2559, 85_000),
    place(BUCKME_ACCOUNT, 0x00FC_0216, 0x9E5F_7B71, 400_000),
    place(BUCKME_ACCOUNT, 0xDB44_180C, 0x33AF_F5CF, 1_500_000),
    place(BUCKME_SAVINGS, 0xCFEF_DCF1, 0x937A_1270, 5_000),
    place(BUCKME_SAVINGS, 0xB84A_2DA6, 0x788D_0627, 95_000),
    place(BUCKME_SAVINGS, 0xA61B_8949, 0xA437_3F43, 400_000),
    place(BUCKME_SAVINGS, 0x6AB8_1283, 0x8D33_9A67, 500_000),
];

/// The most cash one item holds in `slot`; `None` for a slot not measured, the uncapped one among them.
pub fn cash_cap(slot: u32) -> Option<i64> {
    (CASH_PLACES.iter()).find_map(|place| (place.slot == slot).then_some(place.cap))
}

/// The key a save writes for the hash `hash`.
fn key(hash: u32) -> String {
    format!("$0x{hash:08x}")
}

fn no(path: impl Into<String>) -> SaveError {
    SaveError::NoValue { path: path.into() }
}

/// A column's values: the game writes a column as an array, or as an object whose `$data` is
/// one, and leaves `$data` out of an empty one.
fn column<'a>(holder: &'a Value, name: &str) -> &'a [Value] {
    match holder.get(name) {
        Some(Value::Array(values)) => values,
        Some(other) => (other.get("$data").and_then(Value::as_array)).map_or(&[], Vec::as_slice),
        None => &[],
    }
}

/// A 64-bit id, which the file writes signed.
fn id_of(value: &Value) -> Option<u64> {
    (value.as_u64()).or_else(|| value.as_i64().map(|id| id as u64))
}

/// A hash, which the file writes signed in some columns and unsigned in others.
fn hash_of(value: &Value) -> Option<u32> {
    value.as_i64().map(|hash| hash as u32)
}

/// The path of a column's array: through `$data` where the column is an object holding one.
fn column_path(block: &Block, column: &[&str]) -> Option<Vec<String>> {
    let mut path: Vec<String> = column.iter().map(|step| (*step).to_owned()).collect();
    let with_data = [column, &["$data"]].concat();
    if block.get(&with_data).is_some() {
        path.push("$data".to_owned());
        return Some(path);
    }
    (block.get(column)?.trim_start().starts_with('[')).then_some(path)
}

/// Add `json` at the end of a column, giving an empty column its `$data`.
fn append(block: &mut Block, column: &[&str], json: &str) -> Result<(), SaveError> {
    match column_path(block, column) {
        Some(path) => {
            let path: Vec<&str> = path.iter().map(String::as_str).collect();
            block.insert(&path, None, json)
        }
        None => block.insert(column, Some("$data"), &format!("[{json}]")),
    }
}

/// One item of the inventory block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Which record holds it: 0 and 1 are the two players on every save measured.
    pub record: usize,
    /// The key of its group in the record.
    pub group: String,
    /// Its row in the group's columns.
    pub row: usize,
    pub id: u64,
    /// The id of the item that holds it; `None` where its parent index names no id.
    pub parent: Option<u64>,
    /// What the item is.
    pub key: u32,
    /// The slot of its parent it sits in.
    pub slot: u32,
    /// How many: dollars, for cash.
    pub count: i64,
}

/// The items of an inventory block, every record's.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Inventory {
    pub items: Vec<Item>,
}

impl Inventory {
    /// The items the inventory block `block` holds.
    pub fn read(block: &Block) -> Result<Self, SaveError> {
        let value = block.value()?;
        let records = (value.get(CODE_GROUP))
            .and_then(|group| group.get(key(INVENTORY_BLOCK)))
            .and_then(|inner| inner.get(RECORDS))
            .and_then(Value::as_array)
            .ok_or_else(|| no("the inventory's records"))?;
        let mut items = Vec::new();
        for (record, held) in records.iter().enumerate() {
            let parents: Vec<Option<u64>> = column(held, PARENTS).iter().map(id_of).collect();
            let groups = held.as_object().into_iter().flatten();
            for (group, columns) in groups.filter(|(_, columns)| columns.get(KEYS).is_some()) {
                let cell = |name: &str, row: usize| column(columns, name).get(row);
                for row in 0..column(columns, KEYS).len() {
                    let (Some(id), Some(key)) = (
                        cell(IDS, row).and_then(id_of),
                        cell(KEYS, row).and_then(hash_of),
                    ) else {
                        continue;
                    };
                    let parent = (cell(PARENT_INDEX, row).and_then(Value::as_u64))
                        .and_then(|at| parents.get(at as usize).copied().flatten());
                    items.push(Item {
                        record,
                        group: group.clone(),
                        row,
                        id,
                        parent,
                        key,
                        slot: cell(SLOTS, row).and_then(hash_of).unwrap_or(0),
                        count: cell(COUNTS, row).and_then(Value::as_i64).unwrap_or(0),
                    });
                }
            }
        }
        Ok(Self { items })
    }

    /// The item of id `id` in the record `record`.
    pub fn item(&self, record: usize, id: u64) -> Option<&Item> {
        (self.items.iter()).find(|item| item.record == record && item.id == id)
    }

    /// The items `item` sits in, the nearest first: a record's root names itself, and ends the walk.
    pub fn holders(&self, item: &Item) -> Vec<&Item> {
        let mut chain = Vec::new();
        let mut at = item;
        while let Some(holder) = (at.parent)
            .filter(|parent| *parent != at.id && chain.len() < 16)
            .and_then(|parent| self.item(at.record, parent))
        {
            chain.push(holder);
            at = holder;
        }
        chain
    }

    /// Every cash item.
    pub fn cash(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| item.key == CASH)
    }

    /// The cash under the container `container` of the record `record`, its pockets included.
    pub fn cash_under(&self, record: usize, container: u32) -> i64 {
        (self.cash().filter(|item| item.record == record))
            .filter(|item| {
                self.holders(item)
                    .iter()
                    .any(|holder| holder.key == container)
            })
            .map(|item| item.count)
            .sum()
    }
}

/// The steps from the block's root to a record's member.
fn record_path(record: usize, tail: &[&str]) -> Vec<String> {
    let mut path = vec![
        CODE_GROUP.to_owned(),
        key(INVENTORY_BLOCK),
        RECORDS.to_owned(),
        record.to_string(),
    ];
    path.extend(tail.iter().map(|step| (*step).to_owned()));
    path
}

/// State `count` as the count of `item` in the inventory block `block`.
pub fn set_count(block: &mut Block, item: &Item, count: i64) -> Result<(), SaveError> {
    let counts = record_path(item.record, &[&item.group, COUNTS]);
    let counts: Vec<&str> = counts.iter().map(String::as_str).collect();
    let mut cell = column_path(block, &counts).ok_or_else(|| no(counts.join("/")))?;
    cell.push(item.row.to_string());
    let cell: Vec<&str> = cell.iter().map(String::as_str).collect();
    block.set(&cell, &count.to_string())
}

/// State, for every cash item in a slot whose cap was measured, that cap; how many items changed.
pub fn max_cash(block: &mut Block) -> Result<usize, SaveError> {
    let mut changed = 0;
    for item in Inventory::read(block)?.cash() {
        if let Some(cap) = cash_cap(item.slot).filter(|cap| *cap != item.count) {
            set_count(block, item, cap)?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// Add an item under the item `parent` of the record `record`, in the record's main group; its id.
///
/// The game reads an item only where its parent index names its parent in the record's list of
/// parents and the record's codes list its row, so both are written with it. The id is the next
/// one free after those that share the parent's high half.
pub fn add_item(
    block: &mut Block,
    record: usize,
    parent: u64,
    item_key: u32,
    slot: u32,
    count: i64,
) -> Result<u64, SaveError> {
    let inventory = Inventory::read(block)?;
    let value = block.value()?;
    let held = (value.get(CODE_GROUP))
        .and_then(|group| group.get(key(INVENTORY_BLOCK)))
        .and_then(|inner| inner.get(RECORDS))
        .and_then(|records| records.get(record))
        .ok_or_else(|| no(format!("record {record} of the inventory")))?;
    let group = (held.get(MAIN_GROUP)).ok_or_else(|| no("the record's main group"))?;
    let parents = column(held, PARENTS);
    let (rows, known) = (column(group, KEYS).len(), parents.len());
    let parent_index = parents.iter().position(|id| id_of(id) == Some(parent));
    let id = (inventory.items.iter())
        .filter(|item| item.record == record && item.id >> 32 == parent >> 32)
        .map(|item| item.id)
        .max()
        .unwrap_or(parent);
    let id = (id + 1..)
        .find(|id| inventory.items.iter().all(|item| item.id != *id))
        .ok_or(SaveError::TooLarge)?;
    let at = |tail: &[&str]| record_path(record, tail);
    let mut put = |tail: &[&str], json: String| {
        let path = at(tail);
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        append(block, &path, &json)
    };
    if parent_index.is_none() {
        put(&[PARENTS], (parent as i64).to_string())?;
    }
    put(&[MAIN_GROUP, IDS], (id as i64).to_string())?;
    put(
        &[MAIN_GROUP, PARENT_INDEX],
        parent_index.unwrap_or(known).to_string(),
    )?;
    put(&[MAIN_GROUP, KEYS], (item_key as i32).to_string())?;
    put(&[MAIN_GROUP, SLOTS], (slot as i32).to_string())?;
    put(&[MAIN_GROUP, COUNTS], count.to_string())?;
    put(&[MAIN_GROUP, MARKS], "false".to_owned())?;
    put(&[CODES], ((rows as u64) << 4 | MAIN_GROUP_CODE).to_string())?;
    Ok(id)
}

/// State `amount` for the cash at `place` of the record `record`. Every cash item the place
/// already holds takes it; where it holds none, one is added in the pocket the place names, and
/// that pocket is added to its container first where the container lacks it.
pub fn set_place_cash(
    block: &mut Block,
    record: usize,
    place: &CashPlace,
    amount: i64,
) -> Result<(), SaveError> {
    let inventory = Inventory::read(block)?;
    let under = |item: &&Item| {
        item.record == record
            && (inventory.holders(item).iter()).any(|holder| holder.key == place.container)
    };
    let held: Vec<&Item> = (inventory.cash())
        .filter(|item| item.slot == place.slot)
        .filter(under)
        .collect();
    if !held.is_empty() {
        return held
            .into_iter()
            .try_for_each(|item| set_count(block, item, amount));
    }
    let of_record = || inventory.items.iter().filter(|item| item.record == record);
    let container = (of_record().find(|item| item.key == place.container))
        .ok_or_else(|| {
            no(format!(
                "container {:#010x} of record {record}",
                place.container
            ))
        })?
        .id;
    let pocket =
        of_record().find(|item| item.key == place.pocket && item.parent == Some(container));
    let pocket = match pocket {
        Some(pocket) => pocket.id,
        None => add_item(block, record, container, place.pocket, POCKET_SLOT, 1)?,
    };
    add_item(block, record, pocket, CASH, place.slot, amount).map(drop)
}

/// The block of the unlocks a player has: a list of unlock hashes and, beside it, one state each.
pub const UNLOCKS_BLOCK: u32 = 0x7F58_7594;
const UNLOCK_KEYS: &str = "$0xc17a88eb";
const UNLOCK_STATES: &str = "$0xd681b464";
/// The state of an unlock that is off, on the saves measured.
pub const LOCKED: u8 = 9;
/// The state of an unlock that is on, on the saves measured.
pub const UNLOCKED: u8 = 15;
/// The unlock that, while on, has the BuckMe app show the account as frozen: on is the freeze.
pub const BUCKME_FROZEN: u32 = 0x35FB_EA7B;

/// Where `unlock` sits in the unlock block `block`: the steps to its state, and the state.
fn unlock_cell(block: &Block, unlock: u32) -> Result<Option<(Vec<String>, i64)>, SaveError> {
    let value = block.value()?;
    let inner = (value.get(CODE_GROUP))
        .and_then(|group| group.get(key(block.hash)))
        .ok_or_else(|| no("the unlocks"))?;
    let Some(at) = (column(inner, UNLOCK_KEYS).iter()).position(|k| hash_of(k) == Some(unlock))
    else {
        return Ok(None);
    };
    let state = (column(inner, UNLOCK_STATES).get(at))
        .and_then(Value::as_i64)
        .ok_or_else(|| no(format!("the state of unlock {unlock:#010x}")))?;
    let block_key = key(block.hash);
    let states = [CODE_GROUP, block_key.as_str(), UNLOCK_STATES];
    let mut cell = column_path(block, &states).ok_or_else(|| no(states.join("/")))?;
    cell.push(at.to_string());
    Ok(Some((cell, state)))
}

/// Every unlock the unlock block `block` lists with its state, in the file's order.
pub fn unlocks(block: &Block) -> Result<Vec<(u32, i64)>, SaveError> {
    let value = block.value()?;
    let inner = (value.get(CODE_GROUP))
        .and_then(|group| group.get(key(block.hash)))
        .ok_or_else(|| no("the unlocks"))?;
    let states = column(inner, UNLOCK_STATES);
    Ok((column(inner, UNLOCK_KEYS).iter().zip(states))
        .filter_map(|(unlock, state)| Some((hash_of(unlock)?, state.as_i64()?)))
        .collect())
}

/// The state the unlock block `block` gives `unlock`; `None` where the block does not list it.
pub fn unlock_state(block: &Block, unlock: u32) -> Result<Option<i64>, SaveError> {
    Ok(unlock_cell(block, unlock)?.map(|(_, state)| state))
}

/// State `state` for `unlock` in the unlock block `block`, which must list it.
pub fn set_unlock_state(block: &mut Block, unlock: u32, state: u8) -> Result<(), SaveError> {
    let (cell, _) =
        unlock_cell(block, unlock)?.ok_or_else(|| no(format!("unlock {unlock:#010x}")))?;
    let cell: Vec<&str> = cell.iter().map(String::as_str).collect();
    block.set(&cell, &state.to_string())
}

/// The block of each character's flags and of the reasons its simulation is held.
pub const CHARACTERS_BLOCK: u32 = 0x96F1_A1C3;
const CHARACTER_LIST: &str = "$0x30aa3b16";
const CHARACTER: &str = "$0xdba48883";
const CHARACTER_FLAGS: &str = "$0x13964c2c";
const CHARACTER_REASONS: &str = "$0x11b4931e";
/// The character flag under which the BuckMe app draws the card as Premium.
pub const PREMIUM_CARD: u32 = 2;

/// What the characters block states of one character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharacterState {
    pub character: u32,
    /// The flags set, one bit each.
    pub flags: u32,
    /// The reasons held, one bit each.
    pub reasons: u32,
}

fn character_list() -> [String; 4] {
    [
        SCRIPT_GROUP.to_owned(),
        key(CHARACTERS_BLOCK),
        SCRIPT_DATA.to_owned(),
        CHARACTER_LIST.to_owned(),
    ]
}

/// The characters the characters block `block` lists.
pub fn character_states(block: &Block) -> Result<Vec<CharacterState>, SaveError> {
    let value = block.value()?;
    let list = (character_list().iter())
        .try_fold(&value, |at, step| at.get(step))
        .and_then(Value::as_array)
        .ok_or_else(|| no("the characters"))?;
    let word = |entry: &Value, name: &str| entry.get(name).and_then(hash_of).unwrap_or(0);
    Ok((list.iter())
        .filter_map(|entry| {
            let hex = entry.get(CHARACTER)?.get("$data")?.as_str()?;
            Some(CharacterState {
                character: u32::from_str_radix(hex.strip_prefix("0x")?, 16).ok()?,
                flags: word(entry, CHARACTER_FLAGS),
                reasons: word(entry, CHARACTER_REASONS),
            })
        })
        .collect())
}

/// State `flags` as the flags of `character` in the characters block `block`.
pub fn set_character_flags(block: &mut Block, character: u32, flags: u32) -> Result<(), SaveError> {
    let at = (character_states(block)?.iter())
        .position(|state| state.character == character)
        .ok_or_else(|| no(format!("character {character:#010x}")))?;
    let list = character_list();
    let mut path: Vec<&str> = list.iter().map(String::as_str).collect();
    let at = at.to_string();
    path.extend([at.as_str(), CHARACTER_FLAGS]);
    block.set(&path, &flags.to_string())
}

/// The block of each character's physique: three levels and the most a level reaches.
pub const PHYSIQUE_BLOCK: u32 = 0x46F1_4889;
/// The three levels of a physique.
pub const PHYSIQUE_LEVELS: [&str; 3] = ["$0x381bd0ae", "$0x62d12a89", "$0xd3de8c6b"];
const PHYSIQUE_MOST: &str = "$0x98a91935";

/// What the physique block states of one character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Physique {
    /// The key the block writes the character under.
    pub character: String,
    pub levels: [i64; 3],
    /// The most a level reaches.
    pub most: i64,
}

fn physique_root() -> [String; 3] {
    [
        SCRIPT_GROUP.to_owned(),
        key(PHYSIQUE_BLOCK),
        SCRIPT_DATA.to_owned(),
    ]
}

/// The physique of every character the physique block `block` holds.
pub fn physiques(block: &Block) -> Result<Vec<Physique>, SaveError> {
    let value = block.value()?;
    let characters = (physique_root().iter())
        .try_fold(&value, |at, step| at.get(step))
        .and_then(Value::as_object)
        .ok_or_else(|| no("the physiques"))?;
    let number = |entry: &Value, name: &str| entry.get(name).and_then(Value::as_i64);
    Ok((characters.iter())
        .filter_map(|(character, entry)| {
            Some(Physique {
                character: character.clone(),
                levels: [
                    number(entry, PHYSIQUE_LEVELS[0])?,
                    number(entry, PHYSIQUE_LEVELS[1])?,
                    number(entry, PHYSIQUE_LEVELS[2])?,
                ],
                most: number(entry, PHYSIQUE_MOST)?,
            })
        })
        .collect())
}

/// State `value` for the level `level`, 0 to 2, of the character written under `character`.
pub fn set_physique_level(
    block: &mut Block,
    character: &str,
    level: usize,
    value: i64,
) -> Result<(), SaveError> {
    let name = PHYSIQUE_LEVELS
        .get(level)
        .copied()
        .ok_or_else(|| no(format!("physique level {level}")))?;
    let root = physique_root();
    block.set(
        &[&*root[0], &*root[1], &*root[2], character, name],
        &value.to_string(),
    )
}

/// State, for every character of the physique block `block`, each level at the most the
/// character's entry states; how many levels changed.
pub fn max_physique(block: &mut Block) -> Result<usize, SaveError> {
    let value = block.value()?;
    let root = [
        SCRIPT_GROUP.to_owned(),
        key(PHYSIQUE_BLOCK),
        SCRIPT_DATA.to_owned(),
    ];
    let characters = (root.iter())
        .try_fold(&value, |at, step| at.get(step))
        .and_then(Value::as_object)
        .ok_or_else(|| no("the physiques"))?;
    let mut changed = 0;
    for (character, entry) in characters {
        let Some(most) = entry.get(PHYSIQUE_MOST).filter(|most| most.is_number()) else {
            continue;
        };
        for level in PHYSIQUE_LEVELS {
            if entry.get(level).is_some_and(|held| held != most) {
                let path = [&*root[0], &*root[1], &*root[2], character.as_str(), level];
                block.set(&path, &most.to_string())?;
                changed += 1;
            }
        }
    }
    Ok(changed)
}

/// The block of the content the script counts as completed: each content hash with the group
/// of the completion evaluator it counts in.
pub const COMPLETION_BLOCK: u32 = 0x5299_E475;
const COMPLETION_LIST: &str = "$0x7ed0c5af";
const COMPLETION_CONTENT: &str = "$0xea0ddfb4";
const COMPLETION_EVALUATOR: &str = "$0x56a4ee91";

fn completion_list() -> [String; 4] {
    [
        SCRIPT_GROUP.to_owned(),
        key(COMPLETION_BLOCK),
        SCRIPT_DATA.to_owned(),
        COMPLETION_LIST.to_owned(),
    ]
}

/// The entries of the completion block `block`: a content hash and its group, in the file's order.
pub fn completions(block: &Block) -> Result<Vec<(u32, i64)>, SaveError> {
    let value = block.value()?;
    let list = (completion_list().iter())
        .try_fold(&value, |at, step| at.get(step))
        .and_then(Value::as_array)
        .ok_or_else(|| no("the completions"))?;
    (list.iter())
        .map(|entry| {
            let hex = entry.get(COMPLETION_CONTENT)?.get("$data")?.as_str()?;
            let content = u32::from_str_radix(hex.strip_prefix("0x")?, 16).ok()?;
            let held = entry.as_object().is_some_and(|members| members.len() == 2);
            held.then_some((content, entry.get(COMPLETION_EVALUATOR)?.as_i64()?))
        })
        .collect::<Option<_>>()
        .ok_or(SaveError::NotAdded {
            path: COMPLETION_LIST.to_owned(),
            why: "an entry of the list is not a content hash and a group alone",
        })
}

/// State the group `group` for the content `content` in the completion block `block`, adding
/// the entry where the list has none: the list is written again, ordered by content hash.
pub fn set_completion(block: &mut Block, content: u32, group: i64) -> Result<(), SaveError> {
    set_completions(block, &[content], group)
}

/// [`set_completion`] for every content of `contents`, the list written once.
pub fn set_completions(block: &mut Block, contents: &[u32], group: i64) -> Result<(), SaveError> {
    let mut entries = completions(block)?;
    for content in contents {
        match entries.iter_mut().find(|(held, _)| held == content) {
            Some(entry) => entry.1 = group,
            None => entries.push((*content, group)),
        }
    }
    entries.sort_by_key(|(content, _)| *content);
    let entries: Vec<String> = (entries.iter())
        .map(|(content, group)| {
            format!(
                "{{\"{COMPLETION_CONTENT}\":{{\"$data\":\"0x{content:08x}\"}},\"{COMPLETION_EVALUATOR}\":{group}}}"
            )
        })
        .collect();
    let list = completion_list();
    let path: Vec<&str> = list.iter().map(String::as_str).collect();
    block.set(&path, &format!("[{}]", entries.join(",")))
}

/// The block of what the players have discovered, by category: a list of name hashes and,
/// beside it, a level each. The game rebuilds the studied totals from it when it loads.
pub const DISCOVERIES_BLOCK: u32 = 0xDBF7_1C51;
const DISCOVERY_CATEGORIES: &str = "$0x1b02caf4";
const DISCOVERY_CATEGORY: &str = "$0x53786a88";
const DISCOVERY_NAMES: &str = "$0x872289a1";
const DISCOVERY_LEVELS: &str = "$0x4b621302";

/// Each category of the discoveries block `block`, with how many names it lists.
pub fn discovery_categories(block: &Block) -> Result<Vec<(i64, usize)>, SaveError> {
    let value = block.value()?;
    let root = [
        CODE_GROUP.to_owned(),
        key(DISCOVERIES_BLOCK),
        DISCOVERY_CATEGORIES.to_owned(),
    ];
    let categories = (root.iter())
        .try_fold(&value, |at, step| at.get(step))
        .and_then(Value::as_array)
        .ok_or_else(|| no("the discoveries"))?;
    Ok((categories.iter())
        .filter_map(|held| {
            let category = held.get(DISCOVERY_CATEGORY)?.as_i64()?;
            Some((category, column(held, DISCOVERY_NAMES).len()))
        })
        .collect())
}

/// List `name` at `level` in the category `category` of the discoveries block `block`; `false`
/// where the category already lists it.
pub fn add_discovery(
    block: &mut Block,
    category: i64,
    name: u32,
    level: i64,
) -> Result<bool, SaveError> {
    let value = block.value()?;
    let root = [
        CODE_GROUP.to_owned(),
        key(DISCOVERIES_BLOCK),
        DISCOVERY_CATEGORIES.to_owned(),
    ];
    let categories = (root.iter())
        .try_fold(&value, |at, step| at.get(step))
        .and_then(Value::as_array)
        .ok_or_else(|| no("the discoveries"))?;
    let at = (categories.iter())
        .position(|held| held.get(DISCOVERY_CATEGORY).and_then(Value::as_i64) == Some(category))
        .ok_or_else(|| no(format!("discovery category {category}")))?;
    if (column(&categories[at], DISCOVERY_NAMES).iter()).any(|held| hash_of(held) == Some(name)) {
        return Ok(false);
    }
    let at = at.to_string();
    for (column, json) in [
        (DISCOVERY_NAMES, name.to_string()),
        (DISCOVERY_LEVELS, level.to_string()),
    ] {
        append(
            block,
            &[&*root[0], &*root[1], &*root[2], at.as_str(), column],
            &json,
        )?;
    }
    Ok(true)
}

#[cfg(test)]
#[path = "save_story_tests.rs"]
mod tests;

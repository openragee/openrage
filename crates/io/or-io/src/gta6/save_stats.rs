//! A GTA VI story save's statistics block, read as stats keyed by name, sub name and context.
//!
//! The block is self-describing: three tables list the hashes of the names, sub names and
//! contexts it uses, and each typed container holds four parallel arrays, the index of every
//! stat's name, sub name and context into those tables and its value. A stat's position differs
//! from one save to the next, so a stat is found by its key, never by its position. The view
//! reads only: the game drops a statistics block whose values were edited.

use std::collections::HashMap;

use serde_json::Value;

use crate::gta6::save::{Block, SaveError};
use crate::hash::string_hash_str;

/// The id of a story save's statistics block, whose name is not known.
pub const STATS_BLOCK: u32 = 0x0635_CBD9;
/// The block's group key and its own key, the root every path below starts from.
const ROOT: [&str; 2] = ["$0x7a47cb05", "$0x0635cbd9"];
/// The tables of name, sub-name and context hashes.
pub const TABLES: [&str; 3] = ["$0x50983a95", "$0x592f1d24", "$0xe93457ea"];
/// A container's arrays of name, sub-name and context indices into [`TABLES`].
pub const INDEX_ARRAYS: [&str; 3] = ["$0x92f37a48", "$0x4d20ff5b", "$0x46be9d78"];
/// A container's array of values.
const VALUES: &str = "$0x450ce2f0";
/// The container of completion counters, the only thing the game's mission recap reads.
pub const COMPLETIONS: &str = "$0x456ae73c";
/// The context of the story's stats.
pub const STORY: &str = "Story000";
/// The stat whose float per category the Progress menu shows as a percentage.
pub const PROGRESS: &str = "TotalProgressMade";

/// A stat's key: the case-folded joaat of its name, of its sub name (0 for none) and of its context.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StatKey {
    pub name: u32,
    pub sub: u32,
    pub context: u32,
}

impl StatKey {
    pub fn new(name: &str, sub: Option<&str>, context: &str) -> Self {
        Self {
            name: string_hash_str(name),
            sub: sub.map_or(0, string_hash_str),
            context: string_hash_str(context),
        }
    }
}

/// One typed container: each stat's key and value, in the block's order.
#[derive(Debug, Clone)]
struct Container {
    name: String,
    keys: Vec<StatKey>,
    values: Vec<Value>,
}

/// The statistics block's stats, each found by its key and never by its position.
#[derive(Debug, Clone)]
pub struct Stats {
    containers: Vec<Container>,
    at: HashMap<StatKey, (usize, usize)>,
}

fn hashes(value: &Value) -> Option<Vec<u32>> {
    (value.get("$data")?.as_array()?.iter())
        .map(|hash| hash.as_u64().and_then(|h| u32::try_from(h).ok()))
        .collect()
}

fn indices(value: &Value) -> Option<Vec<usize>> {
    (value.get("$data")?.as_array()?.iter())
        .map(|index| index.as_u64().map(|i| i as usize))
        .collect()
}

impl Stats {
    pub fn read(block: &Block) -> Result<Self, SaveError> {
        let bad = |why: &str| SaveError::NoValue {
            path: format!("{}: {why}", ROOT.join("/")),
        };
        let value = block.value()?;
        let root = (value.get(ROOT[0]).and_then(|v| v.get(ROOT[1])))
            .and_then(Value::as_object)
            .ok_or_else(|| bad("no statistics object"))?;
        let tables: Vec<Vec<u32>> = (TABLES.iter())
            .map(|table| root.get(*table).and_then(hashes))
            .collect::<Option<_>>()
            .ok_or_else(|| bad("a hash table is missing"))?;
        let mut stats = Self {
            containers: Vec::new(),
            at: HashMap::new(),
        };
        for (name, container) in root {
            let Some(arrays) = (INDEX_ARRAYS.iter())
                .map(|array| container.get(*array).and_then(indices))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let values = match container.get(VALUES) {
                Some(Value::Array(values)) => values,
                Some(values) => match values.get("$data") {
                    Some(Value::Array(values)) => values,
                    _ => return Err(bad("a container's values are no array")),
                },
                None => return Err(bad("a container holds no values")),
            };
            let len = values.len();
            if arrays.iter().any(|array| array.len() != len) {
                return Err(bad("a container's arrays differ in length"));
            }
            let table = |t: usize, i: usize| {
                (tables[t].get(i).copied()).ok_or_else(|| bad("an index is past its table"))
            };
            let keys = (0..len)
                .map(|i| {
                    Ok(StatKey {
                        name: table(0, arrays[0][i])?,
                        sub: table(1, arrays[1][i])?,
                        context: table(2, arrays[2][i])?,
                    })
                })
                .collect::<Result<Vec<_>, SaveError>>()?;
            let c = stats.containers.len();
            for (i, key) in keys.iter().enumerate() {
                stats.at.entry(*key).or_insert((c, i));
            }
            stats.containers.push(Container {
                name: name.clone(),
                keys,
                values: values.clone(),
            });
        }
        Ok(stats)
    }

    /// Every stat: its container's key, its key and its value.
    pub fn entries(&self) -> impl Iterator<Item = (&str, StatKey, &Value)> {
        (self.containers.iter()).flat_map(|c| {
            (c.keys.iter().zip(&c.values)).map(move |(key, value)| (c.name.as_str(), *key, value))
        })
    }

    pub fn get(&self, key: StatKey) -> Option<&Value> {
        let (c, i) = *self.at.get(&key)?;
        self.containers[c].values.get(i)
    }
}

/// The text of every hash table and every container's index arrays: what an edit must never change.
#[cfg(test)]
pub(crate) fn key_texts(block: &Block) -> Vec<String> {
    let value = block.value().expect("the block is JSON");
    let root = value[ROOT[0]][ROOT[1]]
        .as_object()
        .expect("a statistics object");
    let mut paths: Vec<Vec<&str>> = TABLES.iter().map(|table| vec![*table]).collect();
    for (name, _) in root
        .iter()
        .filter(|(_, c)| c.get(INDEX_ARRAYS[0]).is_some())
    {
        paths.extend(INDEX_ARRAYS.iter().map(|array| vec![name.as_str(), *array]));
    }
    (paths.into_iter())
        .map(|path| {
            let path: Vec<&str> = ROOT.iter().copied().chain(path).collect();
            block.get(&path).expect("the keys are there").to_owned()
        })
        .collect()
}

#[cfg(test)]
#[path = "save_stats_tests.rs"]
mod tests;

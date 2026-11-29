//! A GTA VI story save's statistics block, read as stats keyed by name, sub name and context.
//!
//! The block is self-describing: three tables list the hashes of the names, sub names and
//! contexts it uses, and each typed container holds four parallel arrays, the index of every
//! stat's name, sub name and context into those tables and its value. A stat's position differs
//! from one save to the next, so a stat is found by its key and only its value is ever written.

use std::collections::{BTreeMap, HashMap};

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
/// The container of float stats.
pub const FLOATS: &str = "$0x0d49085d";
/// The context of the story's stats.
pub const STORY: &str = "Story000";
/// The stat whose float per category the Progress menu shows as a percentage.
pub const PROGRESS: &str = "TotalProgressMade";

/// The Progress menu's requirement counters, context [`STORY`]: a name, a sub name, the count it needs.
pub const PROGRESS_TARGETS: &[(&str, Option<&str>, u32)] = &[
    ("GangLocationsCleared", Some("AllGangs"), 39),
    ("RobUniqueHold", Some("BankRobbery"), 22),
    ("RobUniqueHold", Some("PaydayLoanRobbery"), 7),
    ("RobUniqueHold", Some("SmashNGrabsRobbery"), 34),
    ("RobUniqueHold", Some("HoldupsRobbery"), 50),
    ("LifetimeMoneyEarned", Some("SoldJewelry"), 100_000),
    ("LifetimeMoneyEarned", Some("SoldCash"), 250_000),
    ("UniqueRacesWon", None, 30),
    ("ShootingRangeGoldMedals", None, 42),
    ("UniqueStuntsCompleted", Some("TotalStunts"), 300),
    ("ChallengesCompleted", None, 70),
    ("UniqueMeditations", None, 15),
    ("NumGoldMedals", Some("RaceChallenges"), 999),
    ("OpponentsDefeated", Some("POoL"), 999),
    ("GolfCoursesCompleted", None, 999),
    ("HoopScored", Some("BasketballHoopAllLocations"), 999),
    ("DroneRacesRoutesCompleted", None, 999),
    ("HuntingSetsCompleted", None, 999),
    ("SideTasksCompleted", None, 999),
    ("RobbedVaultsUnique", None, 999),
    ("Studied", Some("VehiclesBaseOnly"), 999),
    ("Studied", Some("WeaponsBaseOnly"), 999),
    ("Studied", Some("Animals"), 999),
];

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

/// One typed container: each stat's key and value in the block's order, and the values changed.
#[derive(Debug, Clone)]
struct Container {
    name: String,
    keys: Vec<StatKey>,
    values: Vec<Value>,
    /// The path from the container to its values array: a values object's `$data`, or the array itself.
    values_path: Vec<&'static str>,
    edited: BTreeMap<usize, String>,
}

/// What [`Stats::complete_progress`] changed, and the requirement counters the save does not hold.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProgressDone {
    pub categories: usize,
    pub raised: usize,
    pub missing: Vec<String>,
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
            let (values, values_path) = match container.get(VALUES) {
                Some(Value::Array(values)) => (values, vec![]),
                Some(values) => match values.get("$data") {
                    Some(Value::Array(values)) => (values, vec!["$data"]),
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
                values_path,
                edited: BTreeMap::new(),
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

    /// Put `value` in place of the stat of key `key`; refused where the save holds no such stat.
    pub fn set(&mut self, key: StatKey, value: Value) -> Result<(), SaveError> {
        let (c, i) = *self.at.get(&key).ok_or_else(|| SaveError::NoValue {
            path: format!(
                "the stat {:#010x}/{:#010x}/{:#010x}",
                key.name, key.sub, key.context
            ),
        })?;
        self.put(c, i, value);
        Ok(())
    }

    fn put(&mut self, c: usize, i: usize, value: Value) {
        let container = &mut self.containers[c];
        container.edited.insert(i, value.to_string());
        container.values[i] = value;
    }

    /// Every completion counter at zero set to one, the others kept; how many changed.
    pub fn complete_missions(&mut self) -> usize {
        let Some(c) = self.containers.iter().position(|c| c.name == COMPLETIONS) else {
            return 0;
        };
        let zeros: Vec<usize> = (self.containers[c].values.iter())
            .enumerate()
            .filter(|(_, value)| value.as_i64() == Some(0))
            .map(|(i, _)| i)
            .collect();
        for &i in &zeros {
            self.put(c, i, Value::from(1));
        }
        zeros.len()
    }

    /// Every [`PROGRESS`] category of the story at 100, and every [`PROGRESS_TARGETS`] counter raised to its target.
    pub fn complete_progress(&mut self) -> ProgressDone {
        let mut done = ProgressDone::default();
        let (progress, story) = (string_hash_str(PROGRESS), string_hash_str(STORY));
        for c in 0..self.containers.len() {
            if self.containers[c].name != FLOATS {
                continue;
            }
            for i in 0..self.containers[c].keys.len() {
                let key = self.containers[c].keys[i];
                if key.name == progress && key.sub != 0 && key.context == story {
                    self.put(c, i, Value::from(100.0));
                    done.categories += 1;
                }
            }
        }
        for &(name, sub, target) in PROGRESS_TARGETS {
            let key = StatKey::new(name, sub, STORY);
            let Some(&(c, i)) = self.at.get(&key) else {
                done.missing.push(format!("{name}/{}", sub.unwrap_or("-")));
                continue;
            };
            let value = &self.containers[c].values[i];
            if value.as_f64().is_some_and(|v| v >= f64::from(target)) {
                continue;
            }
            let raised = if value.is_f64() {
                Value::from(f64::from(target))
            } else {
                Value::from(target)
            };
            self.put(c, i, raised);
            done.raised += 1;
        }
        done
    }

    /// Write the changed values into `block`, element by element; every other byte is kept.
    pub fn write(&self, block: &mut Block) -> Result<(), SaveError> {
        for container in self.containers.iter().filter(|c| !c.edited.is_empty()) {
            let path: Vec<&str> = (ROOT.iter().copied())
                .chain([container.name.as_str(), VALUES])
                .chain(container.values_path.iter().copied())
                .collect();
            let no_array = || SaveError::NoValue {
                path: path.join("/"),
            };
            let text = block.get(&path).ok_or_else(no_array)?;
            let inner =
                (text.strip_prefix('[').and_then(|t| t.strip_suffix(']'))).ok_or_else(no_array)?;
            // A value is a number or a boolean, so a comma only ever separates two.
            let mut elements: Vec<String> = inner.split(',').map(str::to_owned).collect();
            if elements.len() != container.values.len() {
                return Err(no_array());
            }
            for (&i, value) in &container.edited {
                let element = &mut elements[i];
                *element = element.replacen(element.trim(), value, 1);
            }
            block.set(&path, &format!("[{}]", elements.join(",")))?;
        }
        Ok(())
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

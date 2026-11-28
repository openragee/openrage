//! The typed forms of the GTA VI files modders change most: which structures a description names,
//! how its members are grouped and labelled, and where each one sits in a document. A description
//! is data over the document the generic form edits, and a member it does not name shows under Other.

use or_io::meta::binary::hash_index::spelled_hash;
use or_io::meta::schema::normalize::consistent_struct_short_name;
use or_io::meta::{FieldType, MetaInstance, SchemaLibrary, Value};

use crate::state::presets::MetaStep;

#[path = "typed_forms_handling.rs"]
mod handling;
#[path = "typed_forms_peds.rs"]
mod peds;
#[path = "typed_forms_population.rs"]
mod population;
#[path = "typed_forms_weapons.rs"]
mod weapons;

#[cfg(test)]
#[path = "typed_forms_tests.rs"]
mod tests;

/// The egui memory key of whether the form shows every field instead of the typed form.
pub(crate) const EVERY_FIELD: &str = "gta6_typed_form_every_field";

/// What a person calls one structure, and its members in groups.
#[derive(Debug)]
pub(crate) struct Description {
    /// The structure's name, as a `tr_key!` text.
    pub title: &'static str,
    /// The literal name hash of the structure, which is what a body's own table names it by.
    pub structure: u32,
    pub groups: &'static [Group],
}

/// A heading and the members under it: each a schema member name and the label a person reads.
#[derive(Debug)]
pub(crate) struct Group {
    pub heading: &'static str,
    pub members: &'static [(&'static str, &'static str)],
}

/// Every description, of vehicle handling, weapons, peds and population.
pub(crate) fn descriptions() -> impl Iterator<Item = &'static Description> {
    (handling::DESCRIPTIONS.iter())
        .chain(weapons::DESCRIPTIONS)
        .chain(peds::DESCRIPTIONS)
        .chain(population::DESCRIPTIONS)
}

/// The hash a structure or member name stands for: the hash it spells, else its literal name hash.
pub(crate) fn name_hash(name: &str) -> u32 {
    let spelled = spelled_hash(name).or_else(|| name.strip_prefix('_').and_then(spelled_hash));
    spelled.unwrap_or_else(|| {
        or_io::literal_string_hash(consistent_struct_short_name(name).as_bytes())
    })
}

/// The description of the structure `type_name` names, if any.
pub(crate) fn description_of(type_name: &str) -> Option<&'static Description> {
    if type_name.is_empty() {
        return None;
    }
    let hash = name_hash(type_name);
    descriptions().find(|d| d.structure == hash)
}

/// Whether the member `field` of a document is the member `described` a description names.
pub(crate) fn is_member(field: &str, described: &str) -> bool {
    field == described || name_hash(field) == or_io::literal_string_hash(described.as_bytes())
}

/// A row of a typed form: a field's index, its label, and whether it is the `_Base` twin of the member.
// The population tables hold a `_Base` twin beside each tuned value, labelled as its member is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Row {
    pub field: usize,
    pub label: &'static str,
    pub base: bool,
}

/// The fields `names` lists under `description`'s headings, and the indices of those it names in none.
pub(crate) fn grouped(
    description: &Description,
    names: &[&str],
) -> (Vec<(&'static str, Vec<Row>)>, Vec<usize>) {
    let mut placed = vec![false; names.len()];
    let mut groups = Vec::new();
    for group in description.groups {
        let mut rows = Vec::new();
        for &(member, label) in group.members {
            // The member first, then its twin.
            for base in [false, true] {
                for (field, name) in names.iter().enumerate() {
                    let hit = match base {
                        false => is_member(name, member),
                        true => (name.strip_suffix("_Base")).is_some_and(|n| is_member(n, member)),
                    };
                    if hit && !placed[field] {
                        placed[field] = true;
                        rows.push(Row { field, label, base });
                    }
                }
            }
        }
        if !rows.is_empty() {
            groups.push((group.heading, rows));
        }
    }
    let other = (0..names.len()).filter(|&i| !placed[i]).collect();
    (groups, other)
}

/// Whether a row labelled `label`, of the member `name`, shows for what was typed in the search box.
pub(crate) fn shown(search: &str, label: &str, name: &str) -> bool {
    let search = search.trim().to_lowercase();
    search.is_empty()
        || label.to_lowercase().contains(&search)
        || name.to_lowercase().contains(&search)
}

/// A unit a member's name states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unit {
    Kilograms,
    Metres,
    MetresPerSecond,
    KilometresPerHour,
    MilesPerHour,
    Degrees,
    Radians,
    Seconds,
    Milliseconds,
    Percent,
}

impl Unit {
    /// The unit's symbol, which every language writes the same.
    pub(crate) fn symbol(self) -> &'static str {
        match self {
            Unit::Kilograms => "kg",
            Unit::Metres => "m",
            Unit::MetresPerSecond => "m/s",
            Unit::KilometresPerHour => "km/h",
            Unit::MilesPerHour => "mph",
            Unit::Degrees => "°",
            Unit::Radians => "rad",
            Unit::Seconds => "s",
            Unit::Milliseconds => "ms",
            Unit::Percent => "%",
        }
    }
}

/// The words of a member name, split at its underscores and where its case turns.
fn words(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' {
            words.extend((!word.is_empty()).then(|| std::mem::take(&mut word)));
            continue;
        }
        let previous = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        let turns = c.is_uppercase()
            && previous.is_some_and(|p| {
                p.is_lowercase()
                    || p.is_ascii_digit()
                    || (p.is_uppercase() && next.is_some_and(char::is_lowercase))
            });
        if turns && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        word.push(c);
    }
    words.extend((!word.is_empty()).then_some(word));
    words
}

/// The unit the member name `name` states in a word of its own, such as `InDegrees` or `Kg`.
pub(crate) fn unit_stated_by(name: &str) -> Option<Unit> {
    const WORDS: &[(&str, Unit)] = &[
        ("kg", Unit::Kilograms),
        ("kilograms", Unit::Kilograms),
        ("metres", Unit::Metres),
        ("meters", Unit::Metres),
        ("mps", Unit::MetresPerSecond),
        ("kph", Unit::KilometresPerHour),
        ("kmh", Unit::KilometresPerHour),
        ("mph", Unit::MilesPerHour),
        ("degrees", Unit::Degrees),
        ("deg", Unit::Degrees),
        ("radians", Unit::Radians),
        ("seconds", Unit::Seconds),
        ("secs", Unit::Seconds),
        ("ms", Unit::Milliseconds),
        ("milliseconds", Unit::Milliseconds),
        ("percent", Unit::Percent),
        ("percentage", Unit::Percent),
    ];
    words(name).iter().find_map(|word| {
        let word = word.to_lowercase();
        WORDS
            .iter()
            .find(|(w, _)| *w == word)
            .map(|&(_, unit)| unit)
    })
}

/// The range a member's declared type allows, or the schema's own range where it states both ends.
pub(crate) fn range_of(field: &or_io::meta::Field) -> Option<(f64, f64)> {
    if let (Some(min), Some(max)) = (field.min, field.max) {
        return Some((min, max));
    }
    match field.ty {
        FieldType::U8 => Some((0.0, f64::from(u8::MAX))),
        FieldType::U16 => Some((0.0, f64::from(u16::MAX))),
        FieldType::U32 => Some((0.0, f64::from(u32::MAX))),
        FieldType::S8 => Some((f64::from(i8::MIN), f64::from(i8::MAX))),
        FieldType::S16 => Some((f64::from(i16::MIN), f64::from(i16::MAX))),
        FieldType::S32 => Some((f64::from(i32::MIN), f64::from(i32::MAX))),
        _ => None,
    }
}

/// The member `member` of the structure `type_name` as `library` declares it.
pub(crate) fn declared(
    library: &SchemaLibrary,
    type_name: &str,
    member: &str,
) -> Option<or_io::meta::Field> {
    let resolved = library.resolve_any(type_name)?;
    let found = resolved.fields.iter().find(|f| is_member(&f.name, member));
    found.map(|f| (*f).clone())
}

/// A described structure in a document: its path from the root, its description, and the name it goes by.
// The name is the first one it, or the nearest structure holding it, carries.
#[derive(Debug, Clone)]
pub(crate) struct Found {
    pub path: Vec<MetaStep>,
    pub description: &'static Description,
    pub title: Option<String>,
}

/// Every described structure in `root`, the root first, then in document order.
pub(crate) fn described_in(root: &MetaInstance) -> Vec<Found> {
    let mut found = Vec::new();
    walk(root, &mut Vec::new(), None, &mut found);
    found
}

/// The first name an instance carries: its first non-empty text or named hash.
fn title_of(inst: &MetaInstance) -> Option<String> {
    inst.fields.iter().find_map(|(_, value)| match value {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Hash(h) if !h.raw.is_empty() => Some(h.raw.clone()),
        _ => None,
    })
}

/// The step to the field `name` that `nth` others of that name come before, as the form steps.
fn step(name: &str, nth: usize) -> MetaStep {
    match nth {
        0 => MetaStep::Field(name.to_string()),
        nth => MetaStep::Nth(name.to_string(), nth),
    }
}

fn walk(
    inst: &MetaInstance,
    path: &mut Vec<MetaStep>,
    held_by: Option<&str>,
    found: &mut Vec<Found>,
) {
    let own = title_of(inst);
    let title = own.as_deref().or(held_by);
    if let Some(description) = description_of(&inst.type_name) {
        found.push(Found {
            path: path.clone(),
            description,
            title: title.map(str::to_string),
        });
    }
    let mut seen: std::collections::HashMap<&str, usize> = Default::default();
    for (name, value) in &inst.fields {
        let nth = seen.entry(name.as_str()).or_default();
        path.push(step(name, *nth));
        visit(value, path, title, found);
        path.pop();
        *nth += 1;
    }
}

fn visit(value: &Value, path: &mut Vec<MetaStep>, title: Option<&str>, found: &mut Vec<Found>) {
    match value {
        Value::Struct(inner) | Value::Pointer(Some(inner)) => walk(inner, path, title, found),
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                path.push(MetaStep::Index(index));
                visit(item, path, title, found);
                path.pop();
            }
        }
        _ => {}
    }
}

/// The value of the field `name` of `inst` that `nth` others of that name come before.
fn field_mut<'a>(inst: &'a mut MetaInstance, name: &str, nth: usize) -> Option<&'a mut Value> {
    let mut named = inst.fields.iter_mut().filter(|(n, _)| n == name);
    named.nth(nth).map(|(_, value)| value)
}

/// The structure at `path` from `root`, as [`described_in`] gives a path.
pub(crate) fn instance_at_mut<'a>(
    root: &'a mut MetaInstance,
    path: &[MetaStep],
) -> Option<&'a mut MetaInstance> {
    let mut inst = root;
    let mut at = 0;
    while at < path.len() {
        let mut value = match &path[at] {
            MetaStep::Field(name) => field_mut(inst, name, 0)?,
            MetaStep::Nth(name, nth) => field_mut(inst, name, *nth)?,
            MetaStep::Index(_) => return None,
        };
        at += 1;
        while let Some(MetaStep::Index(index)) = path.get(at) {
            value = match value {
                Value::Array(items) => items.get_mut(*index)?,
                _ => return None,
            };
            at += 1;
        }
        inst = match value {
            Value::Struct(inner) | Value::Pointer(Some(inner)) => &mut **inner,
            _ => return None,
        };
    }
    Some(inst)
}

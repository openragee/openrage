//! The keys the container adds to a project file: the modules it holds and the outputs it declares.
//!
//! ⚠ **Read field by field, through [`Value`].** A derived `Deserialize` turns one
//! unreadable field into an unreadable file. A field that fails to read costs itself and
//! a line in the findings, and a key this build does not know is carried and written back,
//! which is what lets an older build open a newer file and keep what it cannot read.

use std::collections::BTreeMap;

use or_io::Generation;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::contribution::is_type;
use crate::paths::is_component;

pub const MODULES_KEY: &str = "modules";
pub const OUTPUTS_KEY: &str = "outputs";

/// The key of a module entry that says its folder is another project's.
pub const LINK_KEY: &str = "link";

/// The key of a Files content that states the type of each of its files, by path.
pub const FILE_TYPES_KEY: &str = "file_types";

/// The id of the Files module a project with no `modules` key is read as holding.
pub const IMPLICIT_FILES: &str = "files";

/// What a project holds and what it declares to build.
#[derive(Debug, Clone, PartialEq)]
pub struct Container {
    pub modules: Vec<Module>,
    pub outputs: Vec<Output>,
}

/// A project of today, which is one Files module over its documents and no output.
impl Default for Container {
    fn default() -> Self {
        Self {
            modules: vec![Module::files(IMPLICIT_FILES)],
            outputs: Vec::new(),
        }
    }
}

/// A typed part of a project, shown on screen as Content.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub id: String,
    pub kind: ModuleKind,
    /// Keys on this entry this build does not read, written back as they came.
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleKind {
    /// The project's documents, copied as they are.
    Files,
    /// A Wardrobe: garments of a freemode ped, in a folder of the project that `or-wardrobe` reads.
    Clothing,
    /// Addon peds: streamed ped models and the data that defines them, in a folder of the project that `or-addonped` reads.
    AddonPed,
    /// Weapons: their models, textures and the metadata that defines them, in a folder of the project that `or-weapons` reads.
    Weapons,
    /// Particles: the effects of `.ypt` files as sources, in a folder of the project that `or-particles` reads.
    Particles,
    /// Maps: the map files, type files, models and textures of map sets as sources, in a folder of the project that `or-maps` reads.
    Maps,
    /// A type a newer build wrote: carried, and refused by a plan.
    Unknown(String),
}

/// Something the project builds, shown on screen as a Build.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub id: String,
    pub kind: OutputKind,
    /// The folder the build writes, and the resource's name.
    pub name: String,
    /// The ids of the modules whose content it ships.
    pub take: Vec<String>,
    /// A ceiling on the files a build writes; none when absent.
    pub max_files: Option<u64>,
    /// A ceiling on the bytes a build writes; none when absent.
    pub max_bytes: Option<u64>,
    /// Ceilings on the named figures that content contributes, such as an entry count, and on `memory`, the streaming memory the RSC7 files of a build take.
    pub limits: BTreeMap<String, u64>,
    /// Whether a build over a ceiling divides at content boundaries instead of being refused.
    pub split: bool,
    /// Whether a source that holds the game's own content and has not changed ships anyway, as a pack that replaces the game's file needs.
    pub ship_unchanged: bool,
    /// The layout every drawable and texture dictionary it ships ends in; each ships as authored when absent.
    pub target: Option<Target>,
    /// Keys on this entry this build does not read, written back as they came.
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputKind {
    FivemResource,
    /// A `dlc.rpf` for singleplayer, with the `dlclist.xml` line it needs.
    SingleplayerDlc,
    /// An `.oiv` package, for OpenIV to install.
    OivPackage,
    /// A kind a newer build wrote: carried, and refused by a plan.
    Unknown(String),
}

/// The layout of resource a build ships, which the screen calls the edition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Legacy,
    Enhanced,
}

impl Target {
    /// The word the project file stores.
    pub fn word(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::Enhanced => "enhanced",
        }
    }

    /// The RSC7 layout it names.
    pub fn generation(self) -> Generation {
        match self {
            Self::Legacy => Generation::Gen8,
            Self::Enhanced => Generation::Gen9,
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "legacy" => Some(Self::Legacy),
            "enhanced" => Some(Self::Enhanced),
            _ => None,
        }
    }
}

impl Module {
    /// A clothing module whose content is the folder `path` of the project, relative to its folder.
    pub fn clothing(id: &str, path: &str) -> Self {
        Self::in_folder(id, ModuleKind::Clothing, path)
    }

    /// An addon ped module whose content is the folder `path` of the project, relative to its folder.
    pub fn addon_ped(id: &str, path: &str) -> Self {
        Self::in_folder(id, ModuleKind::AddonPed, path)
    }

    /// A weapons module whose content is the folder `path` of the project, relative to its folder.
    pub fn weapons(id: &str, path: &str) -> Self {
        Self::in_folder(id, ModuleKind::Weapons, path)
    }

    /// A particles module whose content is the folder `path` of the project, relative to its folder.
    pub fn particles(id: &str, path: &str) -> Self {
        Self::in_folder(id, ModuleKind::Particles, path)
    }

    /// A maps module whose content is the folder `path` of the project, relative to its folder.
    pub fn maps(id: &str, path: &str) -> Self {
        Self::in_folder(id, ModuleKind::Maps, path)
    }

    fn in_folder(id: &str, kind: ModuleKind, path: &str) -> Self {
        let mut extra = Map::new();
        extra.insert("path".into(), Value::String(path.to_string()));
        Self {
            id: id.to_string(),
            kind,
            extra,
        }
    }

    /// The folder of the project the module's content is in, as the file states it: a module with no folder of its own, such as Files, has none.
    pub fn path(&self) -> Option<&str> {
        self.extra.get("path")?.as_str()
    }

    pub fn files(id: &str) -> Self {
        Self {
            id: id.to_string(),
            kind: ModuleKind::Files,
            extra: Map::new(),
        }
    }

    /// A module whose folder lives elsewhere, at `stored` as the project file spells it.
    pub fn linked(id: &str, kind: ModuleKind, stored: &str) -> Self {
        let mut extra = Map::new();
        extra.insert("path".into(), Value::String(stored.to_string()));
        extra.insert(LINK_KEY.into(), Value::Bool(true));
        Self {
            id: id.to_string(),
            kind,
            extra,
        }
    }
}

/// Why a change to a project's container was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ContainerError {
    #[error("content `{id}` is not the project's own Files content, so it states no file type")]
    NotOwnFiles { id: String },
    #[error("`{path}` is not a path inside the project: it needs `/` between names, and names every host can create")]
    InvalidPath { path: String },
    #[error("`{file_type}` is not a type the game knows by name: capitals, digits and underscores, such as HANDLING_FILE")]
    InvalidFileType { file_type: String },
    #[error("`{name}` cannot name a folder on every machine: it needs no slash, colon or other reserved character, no leading dot and no trailing dot or space")]
    InvalidBuildName { name: String },
    #[error("a build already writes a resource named `{name}`")]
    DuplicateBuildName { name: String },
    #[error("the project declares no build `{id}`")]
    UnknownBuild { id: String },
    #[error("the project holds no content `{id}`")]
    UnknownContent { id: String },
    #[error("build `{build}` takes `{content}` twice")]
    DuplicateTake { build: String, content: String },
    #[error(
        "`{total}` is not the name of a figure: the build's ceiling on {total} is `max_{total}`"
    )]
    TotalUsedAsLimit { total: &'static str },
}

impl Module {
    /// Whether its folder is another project's, read here and written there ([`crate::links`]).
    pub fn is_link(&self) -> bool {
        self.extra.get(LINK_KEY) == Some(&Value::Bool(true))
    }

    /// The types this Files content states for its files, by the path of each inside the project.
    pub fn file_types(&self) -> BTreeMap<String, String> {
        let stated = self.extra.get(FILE_TYPES_KEY).and_then(Value::as_object);
        (stated.into_iter().flatten())
            .filter_map(|(path, ty)| Some((path.clone(), ty.as_str()?.to_string())))
            .collect()
    }

    /// State the type the game is told for the file at `path` inside the project, or take the statement away.
    ///
    /// ⚠ Only the project's own Files content states one: a link's files are stated in the project that holds them.
    pub fn set_file_type(
        &mut self,
        path: &str,
        file_type: Option<&str>,
    ) -> Result<(), ContainerError> {
        if self.kind != ModuleKind::Files || self.is_link() {
            return Err(ContainerError::NotOwnFiles {
                id: self.id.clone(),
            });
        }
        if !path.split('/').all(is_component) {
            return Err(ContainerError::InvalidPath {
                path: path.to_string(),
            });
        }
        let mut types = match self.extra.remove(FILE_TYPES_KEY) {
            Some(Value::Object(types)) => types,
            _ => Map::new(),
        };
        let put_back = |extra: &mut Map<String, Value>, types: Map<String, Value>| {
            if !types.is_empty() {
                extra.insert(FILE_TYPES_KEY.into(), Value::Object(types));
            }
        };
        match file_type {
            Some(ty) if is_type(ty) => {
                types.insert(path.to_string(), Value::String(ty.to_string()));
            }
            Some(ty) => {
                put_back(&mut self.extra, types);
                return Err(ContainerError::InvalidFileType {
                    file_type: ty.to_string(),
                });
            }
            None => {
                types.remove(path);
            }
        }
        put_back(&mut self.extra, types);
        Ok(())
    }
}

impl Output {
    pub fn of(kind: OutputKind, id: &str, name: &str, take: &[&str]) -> Self {
        Self {
            id: id.to_string(),
            kind,
            name: name.to_string(),
            take: take.iter().map(|id| id.to_string()).collect(),
            max_files: None,
            max_bytes: None,
            limits: BTreeMap::new(),
            split: false,
            ship_unchanged: false,
            target: None,
            extra: Map::new(),
        }
    }

    pub fn fivem_resource(id: &str, name: &str, take: &[&str]) -> Self {
        Self::of(OutputKind::FivemResource, id, name, take)
    }
}

impl Container {
    /// Declare a build that writes `name` as a resource of `kind` from all the content, with every drawable and texture dictionary moved to `target` when there is one; its id.
    pub fn add_build(
        &mut self,
        name: &str,
        kind: OutputKind,
        target: Option<Target>,
    ) -> Result<String, ContainerError> {
        self.check_build_name(name, None)?;
        let id = unique_id(name, self.outputs.iter().map(|o| o.id.as_str()));
        let take: Vec<&str> = self.modules.iter().map(|m| m.id.as_str()).collect();
        let mut output = Output::of(kind, &id, name, &take);
        output.target = target;
        self.outputs.push(output);
        Ok(id)
    }

    /// Why `name` cannot be the name of the build `build` (none for a new one), none when it can.
    pub fn check_build_name(&self, name: &str, build: Option<&str>) -> Result<(), ContainerError> {
        if !is_name(name) {
            return Err(ContainerError::InvalidBuildName {
                name: name.to_string(),
            });
        }
        let taken = (self.outputs.iter())
            .any(|o| Some(o.id.as_str()) != build && o.name.eq_ignore_ascii_case(name));
        if taken {
            return Err(ContainerError::DuplicateBuildName {
                name: name.to_string(),
            });
        }
        Ok(())
    }

    /// The name a new build of `kind` for `target` is offered under, for the project called `base`: free, and never one a part of a split reads as.
    ///
    /// ⚠ `<name>_2` is what a split writes its second resource as, so a second build is named for what it is
    /// (`<base>_dlc`, `<base>_enhanced`) and, when that is taken too, `<base>_v2` and on.
    pub fn free_build_name(&self, base: &str, kind: &OutputKind, target: Option<Target>) -> String {
        let free = |name: &str| {
            !(self.outputs.iter())
                .any(|o| o.name.eq_ignore_ascii_case(name) || reads_as_a_part(&o.name, name))
        };
        let kind_word = match kind {
            OutputKind::SingleplayerDlc => Some("dlc"),
            OutputKind::OivPackage => Some("oiv"),
            _ => None,
        };
        let mut name = base.to_string();
        let mut candidates = vec![name.clone()];
        for word in [kind_word, target.map(Target::word)].into_iter().flatten() {
            name = format!("{name}_{word}");
            candidates.push(name.clone());
        }
        let fresh = (2..).map(|n| format!("{name}_v{n}"));
        (candidates.into_iter().chain(fresh))
            .find(|candidate| free(candidate))
            .unwrap_or(name)
    }

    /// Change the build `id` as `change` says, or refuse with the reason and change nothing.
    ///
    /// ⚠ What is kept is checked after the change: the name can name a folder and no other build writes it,
    /// every content it takes is the project's and is taken once, and a named limit is not one of the totals
    /// that `max_files` and `max_bytes` own. The id never changes.
    pub fn edit_build(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut Output),
    ) -> Result<(), ContainerError> {
        let at = (self.outputs.iter().position(|o| o.id == id))
            .ok_or_else(|| ContainerError::UnknownBuild { id: id.to_string() })?;
        let mut edited = self.outputs[at].clone();
        change(&mut edited);
        edited.id = id.to_string();
        self.check_build_name(&edited.name, Some(id))?;
        for (n, taken) in edited.take.iter().enumerate() {
            if self.module(taken).is_none() {
                return Err(ContainerError::UnknownContent { id: taken.clone() });
            }
            if edited.take[..n].contains(taken) {
                return Err(ContainerError::DuplicateTake {
                    build: id.to_string(),
                    content: taken.clone(),
                });
            }
        }
        if let Some(total) = TOTALS.iter().find(|t| edited.limits.contains_key(**t)) {
            return Err(ContainerError::TotalUsedAsLimit { total });
        }
        self.outputs[at] = edited;
        Ok(())
    }

    /// Make the build `build` take the content `content`, or leave it out, keeping the order of the content.
    pub fn set_taken(
        &mut self,
        build: &str,
        content: &str,
        taken: bool,
    ) -> Result<(), ContainerError> {
        if self.module(content).is_none() {
            return Err(ContainerError::UnknownContent {
                id: content.to_string(),
            });
        }
        let order: Vec<String> = self.modules.iter().map(|m| m.id.clone()).collect();
        let place = move |id: &String| order.iter().position(|m| m == id).unwrap_or(usize::MAX);
        self.edit_build(build, |output| {
            // ⚠ A build whose order was chosen (a split cuts in the order of `take`) keeps it.
            let in_order = output.take.is_sorted_by_key(&place);
            output.take.retain(|id| id != content);
            if taken {
                output.take.push(content.to_string());
                if in_order {
                    output.take.sort_by_key(&place);
                }
            }
        })
    }

    /// Stop declaring the build `id`, and say whether there was one; what it wrote stays until a clean.
    pub fn remove_build(&mut self, id: &str) -> bool {
        let before = self.outputs.len();
        self.outputs.retain(|o| o.id != id);
        self.outputs.len() != before
    }

    pub fn module(&self, id: &str) -> Option<&Module> {
        self.modules.iter().find(|m| m.id == id)
    }

    pub fn output(&self, id: &str) -> Option<&Output> {
        self.outputs.iter().find(|o| o.id == id)
    }

    /// Read the container out of a project file's top-level keys, which it leaves as they are.
    ///
    /// ⚠ **A file with no `modules` key holds one Files module**, because that is a project of
    /// today and its documents are what that module holds. The key's presence decides and
    /// never the schema number, since an older build saves a newer file under its own number.
    pub fn read(top: &Map<String, Value>, findings: &mut Vec<String>) -> Self {
        let modules = match top.get(MODULES_KEY) {
            None | Some(Value::Null) => Self::default().modules,
            Some(Value::Array(entries)) => read_modules(entries, findings),
            Some(v) => {
                findings.push(format!(
                    "`modules` is {v}, not a list; the project holds none"
                ));
                Vec::new()
            }
        };
        let outputs = match top.get(OUTPUTS_KEY) {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(entries)) => read_outputs(entries, findings),
            Some(v) => {
                findings.push(format!(
                    "`outputs` is {v}, not a list; the project declares none"
                ));
                Vec::new()
            }
        };
        Self { modules, outputs }
    }

    /// Write the container into a project file's top-level keys.
    pub fn write(&self, top: &mut Map<String, Value>) {
        let modules = self.modules.iter().map(|m| {
            let mut entry = m.extra.clone();
            entry.insert("id".into(), Value::String(m.id.clone()));
            entry.insert("type".into(), Value::String(m.kind.word().to_string()));
            Value::Object(entry)
        });
        top.insert(MODULES_KEY.into(), Value::Array(modules.collect()));
        let outputs = self.outputs.iter().map(|o| {
            let mut entry = o.extra.clone();
            entry.insert("id".into(), Value::String(o.id.clone()));
            entry.insert("kind".into(), Value::String(o.kind.word().to_string()));
            entry.insert("name".into(), Value::String(o.name.clone()));
            entry.insert(
                "take".into(),
                Value::Array(o.take.iter().cloned().map(Value::String).collect()),
            );
            for (key, limit) in [("max_files", o.max_files), ("max_bytes", o.max_bytes)] {
                if let Some(limit) = limit {
                    entry.insert(key.into(), limit.into());
                }
            }
            if let Some(target) = o.target {
                entry.insert("target".into(), Value::String(target.word().to_string()));
            }
            if o.split {
                entry.insert("split".into(), Value::Bool(true));
            }
            if o.ship_unchanged {
                entry.insert(SHIP_UNCHANGED_KEY.into(), Value::Bool(true));
            }
            if !o.limits.is_empty() {
                let limits = o
                    .limits
                    .iter()
                    .map(|(name, limit)| (name.clone(), (*limit).into()));
                entry.insert("limits".into(), Value::Object(limits.collect()));
            }
            Value::Object(entry)
        });
        top.insert(OUTPUTS_KEY.into(), Value::Array(outputs.collect()));
    }
}

impl ModuleKind {
    /// What the screen calls it.
    pub fn label(&self) -> String {
        match self {
            Self::Files => "Files".to_string(),
            Self::Clothing => "Clothing".to_string(),
            Self::AddonPed => "Addon ped".to_string(),
            Self::Weapons => "Weapons".to_string(),
            Self::Particles => "Particles".to_string(),
            Self::Maps => "Maps".to_string(),
            Self::Unknown(word) => format!("{word} (a newer version's)"),
        }
    }

    fn word(&self) -> &str {
        match self {
            Self::Files => "files",
            Self::Clothing => "clothing",
            Self::AddonPed => "addon-ped",
            Self::Weapons => "weapons",
            Self::Particles => "particles",
            Self::Maps => "maps",
            Self::Unknown(word) => word,
        }
    }
}

impl OutputKind {
    /// What the screen and the commands call it.
    pub fn label(&self) -> String {
        match self {
            Self::FivemResource => "FiveM resource".to_string(),
            Self::SingleplayerDlc => "singleplayer DLC".to_string(),
            Self::OivPackage => "OIV package".to_string(),
            Self::Unknown(word) => format!("{word} (a newer version's)"),
        }
    }
    /// The word the project file stores.
    pub fn word(&self) -> &str {
        match self {
            Self::FivemResource => "fivem-resource",
            Self::SingleplayerDlc => "singleplayer-dlc",
            Self::OivPackage => "oiv-package",
            Self::Unknown(word) => word,
        }
    }
}

const KNOWN_MODULE: [&str; 2] = ["id", "type"];
/// The key of an output entry that makes a build ship a source of the game's own content that has not changed.
pub const SHIP_UNCHANGED_KEY: &str = "ship_unchanged";

const KNOWN_OUTPUT: [&str; 10] = [
    "id",
    "kind",
    "name",
    "take",
    "max_files",
    "max_bytes",
    "limits",
    "split",
    SHIP_UNCHANGED_KEY,
    "target",
];

/// The names of the plan's own totals, whose ceilings are `max_files` and `max_bytes`.
pub(crate) const TOTALS: [&str; 2] = ["files", "bytes"];

fn read_modules(entries: &[Value], findings: &mut Vec<String>) -> Vec<Module> {
    let mut modules: Vec<Module> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some(fields) = entry_of("content", index, entry, findings) else {
            continue;
        };
        let Some(id) = read_id(
            fields,
            "content",
            index,
            |id| modules.iter().any(|m| m.id == id),
            findings,
        ) else {
            continue;
        };
        let Some(word) = fields.get("type").and_then(Value::as_str) else {
            findings.push(format!("content `{id}` has no readable `type`; skipped"));
            continue;
        };
        let kind = match word {
            "files" => ModuleKind::Files,
            "clothing" => ModuleKind::Clothing,
            "addon-ped" => ModuleKind::AddonPed,
            "weapons" => ModuleKind::Weapons,
            "particles" => ModuleKind::Particles,
            "maps" => ModuleKind::Maps,
            other => ModuleKind::Unknown(other.to_string()),
        };
        modules.push(Module {
            id,
            kind,
            extra: unread(fields, &KNOWN_MODULE),
        });
    }
    modules
}

fn read_outputs(entries: &[Value], findings: &mut Vec<String>) -> Vec<Output> {
    let mut outputs: Vec<Output> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some(fields) = entry_of("build", index, entry, findings) else {
            continue;
        };
        let Some(id) = read_id(
            fields,
            "build",
            index,
            |id| outputs.iter().any(|o| o.id == id),
            findings,
        ) else {
            continue;
        };
        let Some(word) = fields.get("kind").and_then(Value::as_str) else {
            findings.push(format!("build `{id}` has no readable `kind`; skipped"));
            continue;
        };
        let kind = match word {
            "fivem-resource" => OutputKind::FivemResource,
            "singleplayer-dlc" => OutputKind::SingleplayerDlc,
            "oiv-package" => OutputKind::OivPackage,
            other => OutputKind::Unknown(other.to_string()),
        };
        let name = match fields.get("name").and_then(Value::as_str) {
            Some(name) if is_name(name) => name.to_string(),
            Some(name) => {
                findings.push(format!(
                    "build `{id}` is named {name:?}, which is not a folder name; skipped"
                ));
                continue;
            }
            None => {
                findings.push(format!("build `{id}` has no readable `name`; skipped"));
                continue;
            }
        };
        let take = match fields.get("take") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|item| {
                    let module = item.as_str().map(str::to_string);
                    if module.is_none() {
                        findings.push(format!(
                            "build `{id}` takes {item}, not a content id; skipped"
                        ));
                    }
                    module
                })
                .collect(),
            Some(v) => {
                findings.push(format!(
                    "build `{id}` takes {v}, not a list; it takes nothing"
                ));
                Vec::new()
            }
        };
        outputs.push(Output {
            max_files: read_limit(fields, "max_files", &id, findings),
            max_bytes: read_limit(fields, "max_bytes", &id, findings),
            limits: read_limits(fields, &id, findings),
            split: read_flag(fields, "split", &id, "it does not split", findings),
            ship_unchanged: read_flag(
                fields,
                SHIP_UNCHANGED_KEY,
                &id,
                "it leaves out a source that has not changed from the game",
                findings,
            ),
            target: read_target(fields, &id, findings),
            extra: unread(fields, &KNOWN_OUTPUT),
            id,
            kind,
            name,
            take,
        });
    }
    outputs
}

fn entry_of<'a>(
    what: &str,
    index: usize,
    entry: &'a Value,
    findings: &mut Vec<String>,
) -> Option<&'a Map<String, Value>> {
    let fields = entry.as_object();
    if fields.is_none() {
        findings.push(format!("{what} {index} is {entry}, not an entry; skipped"));
    }
    fields
}

fn read_id(
    fields: &Map<String, Value>,
    what: &str,
    index: usize,
    declared: impl Fn(&str) -> bool,
    findings: &mut Vec<String>,
) -> Option<String> {
    let Some(id) = fields.get("id").and_then(Value::as_str) else {
        findings.push(format!("{what} {index} has no readable `id`; skipped"));
        return None;
    };
    if !is_name(id) {
        findings.push(format!(
            "{what} {index} has the id {id:?}, which is not a folder name; skipped"
        ));
        return None;
    }
    if declared(id) {
        findings.push(format!(
            "{what} `{id}` is declared twice; the first one holds"
        ));
        return None;
    }
    Some(id.to_string())
}

fn read_limit(
    fields: &Map<String, Value>,
    key: &str,
    id: &str,
    findings: &mut Vec<String>,
) -> Option<u64> {
    match fields.get(key) {
        None | Some(Value::Null) => None,
        Some(v) => {
            let limit = v.as_u64();
            if limit.is_none() {
                findings.push(format!(
                    "build `{id}` has `{key}` {v}, not a count; it has no ceiling"
                ));
            }
            limit
        }
    }
}

/// A key that is true or false; one that is neither is a finding and reads as false, with `otherwise` saying what that means.
fn read_flag(
    fields: &Map<String, Value>,
    key: &str,
    id: &str,
    otherwise: &str,
    findings: &mut Vec<String>,
) -> bool {
    match fields.get(key) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(v) => {
            findings.push(format!(
                "build `{id}` has `{key}` {v}, not true or false; {otherwise}"
            ));
            false
        }
    }
}

fn read_target(
    fields: &Map<String, Value>,
    id: &str,
    findings: &mut Vec<String>,
) -> Option<Target> {
    match fields.get("target") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let target = v.as_str().and_then(Target::from_word);
            if target.is_none() {
                findings.push(format!(
                    "build `{id}` has `target` {v}, which is not `legacy` or `enhanced`; it ships each file as it is"
                ));
            }
            target
        }
    }
}

fn read_limits(
    fields: &Map<String, Value>,
    id: &str,
    findings: &mut Vec<String>,
) -> BTreeMap<String, u64> {
    let mut limits = BTreeMap::new();
    match fields.get("limits") {
        None | Some(Value::Null) => {}
        Some(Value::Object(entries)) => {
            for (name, v) in entries {
                if TOTALS.contains(&name.as_str()) {
                    findings.push(format!(
                        "build `{id}` has a limit named `{name}`, which `max_{name}` sets; skipped"
                    ));
                } else if let Some(limit) = v.as_u64() {
                    limits.insert(name.clone(), limit);
                } else {
                    findings.push(format!(
                        "build `{id}` has limit `{name}` {v}, not a count; it has no ceiling"
                    ));
                }
            }
        }
        Some(v) => findings.push(format!(
            "build `{id}` has `limits` {v}, not a map of counts; it has none"
        )),
    }
    limits
}

fn unread(fields: &Map<String, Value>, known: &[&str]) -> Map<String, Value> {
    let mut extra = fields.clone();
    extra.retain(|key, _| !known.contains(&key.as_str()));
    extra
}

/// `base` in lower case, or with `-2`, `-3` and so on after it until no id of `taken` is it.
pub fn unique_id<'a>(base: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let id = base.to_lowercase();
    let mut candidate = id.clone();
    let mut n = 1;
    while taken.clone().any(|t| t == candidate) {
        n += 1;
        candidate = format!("{id}-{n}");
    }
    candidate
}

/// Whether `text` names a folder of a project or a build: a path component every host can create,
/// and not a hidden one, since the build keeps its own work in hidden folders beside the builds.
pub fn is_name(text: &str) -> bool {
    is_component(text) && !text.starts_with('.')
}

/// Whether `resource` is spelt as a part of a split of the build called `build`: its name, `_` and a number.
pub fn reads_as_a_part(build: &str, resource: &str) -> bool {
    let (build, resource) = (build.to_lowercase(), resource.to_lowercase());
    resource
        .strip_prefix(&build)
        .and_then(|rest| rest.strip_prefix('_'))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

//! What the effects of an install state about their techniques, programs and constant buffers: what a frame drawn by them has to know before it draws.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use or_io::gta5::shaders::fxc::{DxbcBlob, GrcEffect, GrcProgramStage};
use or_io::gta5::shaders::render_state::{block_of, StateBlock};
use or_io::gta5::shaders::spirv_pack::{Outcome, Reach, SignatureElement, SpirvPack};
use serde::Serialize;
use sha1::{Digest, Sha1};

use crate::inventory::{read_effect_files, InventoryError};
use crate::passes::program_index;
use crate::signature::{inputs_read, signatures};

/// The variables the game sets before a draw, where no list is given: a name ending in `*` stands for every name that starts so.
pub const PER_DRAW: &[&str] = &[
    "gWorld",
    "gWorldView",
    "gWorldViewProj",
    "gWorldInverse*",
    "globalScalars",
    "globalScalars2",
    "globalFade",
    "gBoneMtx",
    "matWheelWorld*",
    "tintPaletteSelector",
];

/// The variable a skinned program reads its bones from.
pub const BONES: &str = "gBoneMtx";

/// The technique groups a frame of the world draws with, each a label and the names it takes: a `*` stands for any run of characters.
pub const WORLD_GROUPS: &[(&str, &[&str])] = &[
    ("g-buffer", &["deferred_draw"]),
    ("g-buffer, alpha clip", &["deferredalphaclip_draw"]),
    (
        "g-buffer, skinned",
        &["deferred_drawskinned", "deferredalphaclip_drawskinned"],
    ),
    ("g-buffer, tint", &["deferred*tint_drawskinned"]),
    ("cascade", &["wdcascade_draw", "shadtexture_wdcascade_draw"]),
    ("forward, lit", &["lightweight*_draw"]),
    ("forward", &["draw"]),
    ("unlit", &["unlit_draw"]),
    ("water", &["alt*_draw"]),
    ("cube map", &["cube*_draw"]),
    ("water reflection", &["waterreflection*_draw"]),
];

/// Whether `name` is what `pattern` names, a `*` in it standing for any run of characters, without regard to case.
pub fn matches(pattern: &str, name: &str) -> bool {
    let (pattern, name) = (pattern.to_ascii_lowercase(), name.to_ascii_lowercase());
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// How often a constant buffer is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BufferClass {
    /// It holds a variable the game sets before a draw.
    PerDraw,
    /// A global of the engine that holds none: written once a frame, or once a view.
    PerFrame,
    /// An effect's own: its defaults and a material's parameters.
    Still,
}

impl BufferClass {
    fn label(self) -> &'static str {
        match self {
            Self::PerDraw => "per draw",
            Self::PerFrame => "per frame",
            Self::Still => "still",
        }
    }
}

/// A constant buffer as one program reflects it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BufferUse {
    pub name: String,
    pub size: u32,
    pub register: Option<u32>,
    /// Every variable the layout declares.
    pub variables: Vec<String>,
    /// The ones the program marks as read.
    pub used: Vec<String>,
}

/// One distinct program, by the SHA-1 of its container, which is its key in a pack.
#[derive(Debug, Clone, Serialize)]
pub struct ProgramCensus {
    pub stage: &'static str,
    pub buffers: Vec<BufferUse>,
    pub inputs: Vec<SignatureElement>,
    pub outputs: Vec<SignatureElement>,
    /// Whether the program reads the number of the instance it draws, and does not only declare it.
    pub reads_instance: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PassCensus {
    /// The key of the program at each stage the pass binds.
    pub stages: BTreeMap<&'static str, String>,
    /// The render states the pass sets, as pairs of the engine's numbers.
    pub states: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TechniqueCensus {
    pub name: String,
    pub passes: Vec<PassCensus>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EffectCensus {
    pub name: String,
    pub techniques: Vec<TechniqueCensus>,
    /// The names of the constant buffers the effect lists among the engine's globals.
    pub globals: BTreeSet<String>,
}

/// A constant buffer of a name, over every program that binds one.
#[derive(Debug, Clone, Serialize)]
pub struct BufferCensus {
    pub class: BufferClass,
    /// Whether some effect lists it among the engine's globals.
    pub global: bool,
    pub sizes: BTreeSet<u32>,
    /// Distinct programs that bind it.
    pub programs: usize,
    /// The per-draw variables it declares.
    pub per_draw: BTreeSet<String>,
    pub variables: BTreeSet<String>,
}

/// What one draw of a technique writes: the per-draw buffers of its first pass, and their bytes.
#[derive(Debug, Clone, Serialize)]
pub struct DrawCost {
    pub effect: String,
    pub technique: String,
    pub buffers: BTreeMap<String, u32>,
    pub bytes: u32,
}

/// A vertex input an effect's programs ask for in more than one shape.
#[derive(Debug, Clone, Serialize)]
pub struct SemanticConflict {
    pub effect: String,
    pub semantic: String,
    pub index: u32,
    /// Each component type and mask asked for, with a technique that asks it.
    pub shapes: BTreeMap<String, String>,
    /// Whether the component types differ, and not only how many components are read.
    pub types_differ: bool,
}

/// An effect that has a technique of a group and no pass of it that builds.
#[derive(Debug, Clone, Serialize)]
pub struct Unbuildable {
    pub group: &'static str,
    pub effect: String,
    pub technique: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GroupCensus {
    /// The technique names the group's patterns took.
    pub techniques: BTreeSet<String>,
    /// Effects that have at least one of them.
    pub effects: usize,
    /// Effects none of whose techniques of the group has a pass that builds.
    pub unbuildable: usize,
}

/// What the techniques named for instancing and the programs that read an instance's number are.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Instancing {
    /// Technique names holding `instanced`, with how many effects have each.
    pub instanced_techniques: BTreeMap<String, usize>,
    pub instanced_passes: usize,
    /// Of those passes, the ones that bind a geometry stage.
    pub instanced_passes_with_geometry: usize,
    /// Distinct geometry programs those passes bind.
    pub geometry_programs: usize,
    /// Of those, the ones whose outputs are their inputs and a viewport or target index, and nothing else.
    pub geometry_pass_through: usize,
    /// Of those, the ones that bind a constant buffer.
    pub geometry_with_buffers: usize,
    /// Technique names that hold both `deferred` and `instanced`.
    pub deferred_instanced: BTreeSet<String>,
    /// Effects with an instanced technique whose name less `instanced` is no technique of theirs.
    pub without_twin: BTreeSet<String>,
    /// Effects some pass of which, of a vertex and at most a pixel stage, reads the instance's number in its vertex stage, with the techniques.
    pub instance_id_readers: BTreeMap<String, BTreeSet<String>>,
    /// Effects whose such passes declare the instance's number and read it in none.
    pub instance_id_declared_only: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Skinning {
    /// Technique names holding `skinned`, with how many effects have each.
    pub techniques: BTreeMap<String, usize>,
    pub effects: usize,
    /// The sizes of the buffer that holds the bones, with how many distinct programs bind each.
    pub bone_buffer_sizes: BTreeMap<u32, usize>,
    pub bone_buffer: Option<String>,
    /// Skinned passes whose vertex program binds no bone buffer.
    pub passes_without_bones: usize,
    pub passes: usize,
}

/// What the passes of a set state: how many set a state of each block, how many set none, and each state's values.
#[derive(Debug, Clone, Default, Serialize)]
pub struct StateCensus {
    pub passes: usize,
    /// Passes that set at least one state of the block.
    pub stating: BTreeMap<StateBlock, usize>,
    /// Passes that set no state of any block.
    pub stating_nothing: usize,
    /// How many passes set each state to each value, by the engine's numbers.
    pub values: BTreeMap<u32, BTreeMap<u32, usize>>,
}

impl StateCensus {
    fn add(&mut self, pass: &PassCensus) {
        self.passes += 1;
        let blocks: BTreeSet<StateBlock> = (pass.states.iter())
            .filter_map(|(state, _)| block_of(*state))
            .collect();
        self.stating_nothing += usize::from(blocks.is_empty());
        for block in blocks {
            *self.stating.entry(block).or_default() += 1;
        }
        for (state, value) in &pass.states {
            *(self.values.entry(*state).or_default())
                .entry(*value)
                .or_default() += 1;
        }
    }

    fn line(&self) -> String {
        let of = |block| self.stating.get(&block).copied().unwrap_or(0);
        format!(
            "{:>6} passes: rasterizer {:>6}, depth and stencil {:>6}, blend {:>6}, none {:>6}",
            self.passes,
            of(StateBlock::Rasterizer),
            of(StateBlock::DepthStencil),
            of(StateBlock::Blend),
            self.stating_nothing,
        )
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Census {
    pub unreadable: usize,
    pub per_draw_names: Vec<String>,
    /// Whether a pack said which programs translate.
    pub with_pack: bool,
    pub effects: Vec<EffectCensus>,
    pub programs: BTreeMap<String, ProgramCensus>,
    pub passes: usize,
    /// Passes by the stages they bind.
    pub passes_by_stages: BTreeMap<String, usize>,
    /// The render states of every pass.
    pub states: StateCensus,
    /// The render states of the passes of each technique group.
    pub group_states: BTreeMap<&'static str, StateCensus>,
    pub buffers: BTreeMap<String, BufferCensus>,
    pub draw_costs: Vec<DrawCost>,
    pub conflicts: Vec<SemanticConflict>,
    pub groups: BTreeMap<&'static str, GroupCensus>,
    pub unbuildable: Vec<Unbuildable>,
    pub instancing: Instancing,
    pub skinning: Skinning,
}

fn sha1_hex(bytes: &[u8]) -> String {
    Sha1::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn short(stage: GrcProgramStage) -> &'static str {
    match stage {
        GrcProgramStage::Vertex => "VS",
        GrcProgramStage::Pixel => "PS",
        GrcProgramStage::Compute => "CS",
        GrcProgramStage::Domain => "DS",
        GrcProgramStage::Geometry => "GS",
        GrcProgramStage::Hull => "HS",
    }
}

fn describe(blob: &[u8], stage: GrcProgramStage) -> ProgramCensus {
    let container = DxbcBlob {
        offset: 0,
        size: blob.len(),
        bytes: blob,
    };
    let (inputs, outputs) = signatures(&container);
    let mut buffers = Vec::new();
    if let Some(Ok(reflection)) = container.reflect() {
        for buffer in &reflection.constant_buffers {
            let register = reflection
                .bindings
                .iter()
                .find(|b| b.name == buffer.name)
                .map(|b| b.register);
            buffers.push(BufferUse {
                name: buffer.name.clone(),
                size: buffer.size,
                register,
                variables: buffer.variables.iter().map(|v| v.name.clone()).collect(),
                used: (buffer.variables.iter())
                    .filter(|v| v.used)
                    .map(|v| v.name.clone())
                    .collect(),
            });
        }
    }
    ProgramCensus {
        stage: short(stage),
        buffers,
        reads_instance: (inputs_read(&container).iter()).any(|i| is_system(i, "SV_InstanceID")),
        inputs,
        outputs,
    }
}

/// Why the program of `key` cannot be built, by what `pack` says of it; `None` where it can or no pack says.
fn refusal(pack: Option<&SpirvPack>, key: &str) -> Option<String> {
    let program = match pack?.programs.get(key) {
        Some(program) => program,
        None => return Some("the pack has no such program".into()),
    };
    match &program.outcome {
        Outcome::Translated { naga, .. } if naga.reached == Reach::MslWritten => None,
        Outcome::Translated { naga, .. } => Some(format!(
            "naga: {}",
            naga.cause.as_deref().unwrap_or("it stopped with no cause")
        )),
        Outcome::Refused { reason } => Some(reason.clone()),
        Outcome::Skipped { reason } => Some(format!("set aside: {reason}")),
    }
}

/// Why `pass` cannot be built as a pipeline of a vertex stage and at most a pixel stage; `None` where it can.
fn pass_refusal(pass: &PassCensus, pack: Option<&SpirvPack>) -> Option<String> {
    let others: Vec<&str> = (pass.stages.keys())
        .filter(|s| !matches!(**s, "VS" | "PS"))
        .copied()
        .collect();
    if !others.is_empty() {
        return Some(format!(
            "a stage the graphics library lacks: {}",
            others.join("+")
        ));
    }
    if !pass.stages.contains_key("VS") {
        return Some("no vertex stage".into());
    }
    pass.stages.values().find_map(|key| refusal(pack, key))
}

fn is_system(element: &SignatureElement, name: &str) -> bool {
    element.semantic.eq_ignore_ascii_case(name)
}

/// Whether a geometry program's outputs are its inputs and the index of a viewport or a target, and nothing else: of its inputs it leaves out at most the one that carries that index, and the one it writes as the position where no input is the position.
fn passes_through(program: &ProgramCensus) -> bool {
    let named = |elements: &[SignatureElement]| -> BTreeSet<(String, u32)> {
        elements
            .iter()
            .filter(|e| {
                !is_system(e, "SV_ViewportArrayIndex") && !is_system(e, "SV_RenderTargetArrayIndex")
            })
            .map(|e| (e.semantic.to_ascii_uppercase(), e.index))
            .collect()
    };
    let routed = program.outputs.iter().any(|e| {
        is_system(e, "SV_ViewportArrayIndex") || is_system(e, "SV_RenderTargetArrayIndex")
    });
    let (inputs, outputs) = (named(&program.inputs), named(&program.outputs));
    let added: Vec<_> = outputs.difference(&inputs).collect();
    let only_the_position = added.iter().all(|(name, _)| name == "SV_POSITION");
    routed && only_the_position && inputs.difference(&outputs).count() <= 1 + added.len()
}

impl Census {
    /// The census of `effects`, each a name and its parsed file with the bytes its programs index into.
    pub fn of(
        effects: &[(String, GrcEffect, &[u8])],
        per_draw: &[String],
        pack: Option<&SpirvPack>,
    ) -> Self {
        let mut census = Census {
            per_draw_names: per_draw.to_vec(),
            with_pack: pack.is_some(),
            ..Census::default()
        };
        for (name, effect, bytes) in effects {
            let mut techniques = Vec::new();
            for technique in &effect.techniques {
                let mut passes = Vec::new();
                for pass in &technique.passes {
                    let mut stages = BTreeMap::new();
                    for (slot, stage) in GrcProgramStage::ALL.iter().enumerate() {
                        let position = usize::from(pass.programs[slot]);
                        let Some(program) = (position > 0)
                            .then(|| program_index(effect, *stage, position))
                            .flatten()
                            .and_then(|index| effect.programs.get(index))
                        else {
                            continue;
                        };
                        let Some(blob) = (program.bytecode_offset)
                            .checked_add(program.bytecode_size)
                            .and_then(|end| bytes.get(program.bytecode_offset..end))
                        else {
                            continue;
                        };
                        let key = sha1_hex(blob);
                        census
                            .programs
                            .entry(key.clone())
                            .or_insert_with(|| describe(blob, *stage));
                        stages.insert(short(*stage), key);
                    }
                    let label = stages.keys().copied().collect::<Vec<_>>().join("+");
                    *census.passes_by_stages.entry(label).or_default() += 1;
                    census.passes += 1;
                    passes.push(PassCensus {
                        stages,
                        states: pass.render_states.clone(),
                    });
                }
                techniques.push(TechniqueCensus {
                    name: technique.name.clone(),
                    passes,
                });
            }
            census.effects.push(EffectCensus {
                name: name.clone(),
                techniques,
                globals: (effect.cbuffers.iter())
                    .take(effect.global_cbuffers)
                    .map(|b| b.name.clone())
                    .collect(),
            });
        }
        census.count_states();
        census.classify();
        census.cost_draws();
        census.find_conflicts();
        census.judge_groups(pack);
        census.count_instancing();
        census.count_skinning();
        census
    }

    fn count_states(&mut self) {
        let mut all = StateCensus::default();
        let mut groups: BTreeMap<&'static str, StateCensus> = BTreeMap::new();
        for technique in self.effects.iter().flat_map(|e| &e.techniques) {
            for pass in &technique.passes {
                all.add(pass);
                for (group, patterns) in WORLD_GROUPS {
                    if patterns.iter().any(|p| matches(p, &technique.name)) {
                        groups.entry(group).or_default().add(pass);
                    }
                }
            }
        }
        self.states = all;
        self.group_states = groups;
    }

    fn is_per_draw(&self, variable: &str) -> bool {
        self.per_draw_names.iter().any(|p| matches(p, variable))
    }

    fn classify(&mut self) {
        let globals: BTreeSet<&String> = self.effects.iter().flat_map(|e| &e.globals).collect();
        let mut buffers: BTreeMap<String, BufferCensus> = BTreeMap::new();
        for program in self.programs.values() {
            for buffer in &program.buffers {
                let entry = buffers
                    .entry(buffer.name.clone())
                    .or_insert_with(|| BufferCensus {
                        class: BufferClass::Still,
                        global: globals.contains(&buffer.name),
                        sizes: BTreeSet::new(),
                        programs: 0,
                        per_draw: BTreeSet::new(),
                        variables: BTreeSet::new(),
                    });
                entry.sizes.insert(buffer.size);
                entry.programs += 1;
                entry.variables.extend(buffer.variables.iter().cloned());
            }
        }
        for buffer in buffers.values_mut() {
            buffer.per_draw = (buffer.variables.iter())
                .filter(|v| self.is_per_draw(v))
                .cloned()
                .collect();
            buffer.class = match (buffer.per_draw.is_empty(), buffer.global) {
                (false, _) => BufferClass::PerDraw,
                (true, true) => BufferClass::PerFrame,
                (true, false) => BufferClass::Still,
            };
        }
        self.buffers = buffers;
    }

    /// The per-draw buffers the programs of `pass` bind, by name, each at its largest size.
    fn per_draw_buffers(&self, pass: &PassCensus) -> BTreeMap<String, u32> {
        let mut found = BTreeMap::new();
        for buffer in (pass.stages.values())
            .filter_map(|key| self.programs.get(key))
            .flat_map(|p| &p.buffers)
        {
            if self.buffers.get(&buffer.name).map(|b| b.class) == Some(BufferClass::PerDraw) {
                let size = found.entry(buffer.name.clone()).or_insert(0);
                *size = (*size).max(buffer.size);
            }
        }
        found
    }

    fn cost_draws(&mut self) {
        let mut costs = Vec::new();
        for effect in &self.effects {
            for technique in &effect.techniques {
                let Some(pass) = technique.passes.first() else {
                    continue;
                };
                let buffers = self.per_draw_buffers(pass);
                costs.push(DrawCost {
                    effect: effect.name.clone(),
                    technique: technique.name.clone(),
                    bytes: buffers.values().sum(),
                    buffers,
                });
            }
        }
        self.draw_costs = costs;
    }

    fn find_conflicts(&mut self) {
        for effect in &self.effects {
            // What each input is asked as, with the first technique that asks it so
            let mut asked: BTreeMap<(String, u32), BTreeMap<(u32, u8), String>> = BTreeMap::new();
            for technique in &effect.techniques {
                for program in (technique.passes.iter())
                    .filter_map(|p| p.stages.get("VS"))
                    .filter_map(|key| self.programs.get(key))
                {
                    for input in program.inputs.iter().filter(|i| i.system_value == 0) {
                        asked
                            .entry((input.semantic.to_ascii_uppercase(), input.index))
                            .or_default()
                            .entry((input.component_type, input.mask))
                            .or_insert_with(|| technique.name.clone());
                    }
                }
            }
            for ((semantic, index), shapes) in asked {
                if shapes.len() < 2 {
                    continue;
                }
                let types: BTreeSet<u32> = shapes.keys().map(|(kind, _)| *kind).collect();
                self.conflicts.push(SemanticConflict {
                    effect: effect.name.clone(),
                    semantic,
                    index,
                    types_differ: types.len() > 1,
                    shapes: shapes
                        .into_iter()
                        .map(|((kind, mask), technique)| {
                            (format!("type {kind} mask {mask:#06b}"), technique)
                        })
                        .collect(),
                });
            }
        }
    }

    fn judge_groups(&mut self, pack: Option<&SpirvPack>) {
        for (group, patterns) in WORLD_GROUPS {
            let mut tally = GroupCensus::default();
            for effect in &self.effects {
                let of_group: Vec<&TechniqueCensus> = (effect.techniques.iter())
                    .filter(|t| patterns.iter().any(|p| matches(p, &t.name)))
                    .collect();
                if of_group.is_empty() {
                    continue;
                }
                tally.effects += 1;
                tally
                    .techniques
                    .extend(of_group.iter().map(|t| t.name.clone()));
                let mut refusals = Vec::new();
                let mut builds = false;
                for technique in &of_group {
                    let reasons: Vec<String> = (technique.passes.iter())
                        .map(|pass| pass_refusal(pass, pack))
                        .map(|r| r.unwrap_or_default())
                        .collect();
                    if reasons.iter().any(String::is_empty) {
                        builds = true;
                        break;
                    }
                    let reason = (reasons.into_iter().next())
                        .unwrap_or_else(|| "the technique has no pass".into());
                    refusals.push((technique.name.clone(), reason));
                }
                if !builds {
                    tally.unbuildable += 1;
                    for (technique, reason) in refusals {
                        self.unbuildable.push(Unbuildable {
                            group,
                            effect: effect.name.clone(),
                            technique,
                            reason,
                        });
                    }
                }
            }
            self.groups.insert(group, tally);
        }
    }

    fn count_instancing(&mut self) {
        let mut found = Instancing::default();
        let mut geometry = BTreeSet::new();
        for effect in &self.effects {
            let names: BTreeSet<String> = (effect.techniques.iter())
                .map(|t| t.name.to_ascii_lowercase())
                .collect();
            for technique in &effect.techniques {
                let lower = technique.name.to_ascii_lowercase();
                if lower.contains("instanced") {
                    *found
                        .instanced_techniques
                        .entry(technique.name.clone())
                        .or_default() += 1;
                    if lower.contains("deferred") {
                        found.deferred_instanced.insert(technique.name.clone());
                    }
                    if !names.contains(&lower.replace("instanced", "")) {
                        found.without_twin.insert(effect.name.clone());
                    }
                    for pass in &technique.passes {
                        found.instanced_passes += 1;
                        if let Some(key) = pass.stages.get("GS") {
                            found.instanced_passes_with_geometry += 1;
                            geometry.insert(key.clone());
                        }
                    }
                }
                for pass in &technique.passes {
                    let plain = pass.stages.keys().all(|s| matches!(*s, "VS" | "PS"));
                    let vertex = (pass.stages.get("VS")).and_then(|key| self.programs.get(key));
                    let declares = vertex
                        .is_some_and(|p| p.inputs.iter().any(|i| is_system(i, "SV_InstanceID")));
                    if plain && vertex.is_some_and(|p| p.reads_instance) {
                        found
                            .instance_id_readers
                            .entry(effect.name.clone())
                            .or_default()
                            .insert(technique.name.clone());
                    } else if plain && declares {
                        found.instance_id_declared_only.insert(effect.name.clone());
                    }
                }
            }
        }
        found
            .instance_id_declared_only
            .retain(|effect| !found.instance_id_readers.contains_key(effect));
        found.geometry_programs = geometry.len();
        found.geometry_with_buffers = (geometry.iter())
            .filter_map(|key| self.programs.get(key))
            .filter(|p| !p.buffers.is_empty())
            .count();
        found.geometry_pass_through = (geometry.iter())
            .filter_map(|key| self.programs.get(key))
            .filter(|p| passes_through(p))
            .count();
        self.instancing = found;
    }

    fn count_skinning(&mut self) {
        let mut found = Skinning::default();
        let mut bone_programs: BTreeMap<&String, u32> = BTreeMap::new();
        for effect in &self.effects {
            let mut any = false;
            for technique in (effect.techniques.iter())
                .filter(|t| t.name.to_ascii_lowercase().contains("skinned"))
            {
                any = true;
                *found.techniques.entry(technique.name.clone()).or_default() += 1;
                for pass in &technique.passes {
                    found.passes += 1;
                    let bones = (pass.stages.values())
                        .filter_map(|key| Some((key, self.programs.get(key)?)))
                        .find_map(|(key, program)| {
                            let buffer = (program.buffers.iter())
                                .find(|b| b.variables.iter().any(|v| v == BONES))?;
                            Some((key, buffer))
                        });
                    match bones {
                        Some((key, buffer)) => {
                            found.bone_buffer = Some(buffer.name.clone());
                            bone_programs.insert(key, buffer.size);
                        }
                        None => found.passes_without_bones += 1,
                    }
                }
            }
            found.effects += usize::from(any);
        }
        for size in bone_programs.values() {
            *found.bone_buffer_sizes.entry(*size).or_default() += 1;
        }
        self.skinning = found;
    }

    /// The census as tables: the counts, and the lists short enough to read.
    pub fn report(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        let techniques: usize = self.effects.iter().map(|e| e.techniques.len()).sum();
        let _ = writeln!(
            out,
            "{} effects ({} unreadable), {} techniques, {} passes, {} distinct programs",
            self.effects.len(),
            self.unreadable,
            techniques,
            self.passes,
            self.programs.len(),
        );
        let _ = writeln!(out, "\nPasses by the stages they bind:");
        for (stages, count) in &self.passes_by_stages {
            let _ = writeln!(out, "  {stages:<14} {count}");
        }

        let _ = writeln!(
            out,
            "\nConstant buffers, {} names (per draw: {}):",
            self.buffers.len(),
            self.per_draw_names.join(", ")
        );
        let _ = writeln!(
            out,
            "  {:<28} {:<10} {:<7} {:>9}  {:>8}  per-draw variables",
            "name", "class", "bank", "bytes", "programs"
        );
        let mut stills = (0usize, u32::MAX, 0u32);
        for (name, buffer) in &self.buffers {
            let sizes = match (buffer.sizes.first(), buffer.sizes.last()) {
                (Some(a), Some(b)) if a == b => a.to_string(),
                (Some(a), Some(b)) => format!("{a}-{b}"),
                _ => String::new(),
            };
            if buffer.class == BufferClass::Still {
                stills.0 += 1;
                stills.1 = stills.1.min(*buffer.sizes.first().unwrap_or(&0));
                stills.2 = stills.2.max(*buffer.sizes.last().unwrap_or(&0));
                continue;
            }
            let _ = writeln!(
                out,
                "  {:<28} {:<10} {:<7} {:>9}  {:>8}  {}",
                name,
                buffer.class.label(),
                if buffer.global { "global" } else { "local" },
                sizes,
                buffer.programs,
                buffer
                    .per_draw
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        let _ = writeln!(
            out,
            "  and {} still buffers of the effects' own, {} to {} bytes",
            stills.0,
            if stills.0 == 0 { 0 } else { stills.1 },
            stills.2
        );

        let _ = writeln!(
            out,
            "\nBytes one draw writes, by technique group (the per-draw buffers of the first pass):"
        );
        let _ = writeln!(
            out,
            "  {:<22} {:>10} {:>6} {:>6} {:>6}  buffers",
            "group", "techniques", "least", "median", "most"
        );
        for (group, patterns) in WORLD_GROUPS {
            let mut bytes: Vec<u32> = Vec::new();
            let mut sets: BTreeMap<String, usize> = BTreeMap::new();
            for cost in (self.draw_costs.iter())
                .filter(|c| patterns.iter().any(|p| matches(p, &c.technique)))
            {
                bytes.push(cost.bytes);
                let set = (cost.buffers.iter())
                    .map(|(name, size)| format!("{name} {size}"))
                    .collect::<Vec<_>>()
                    .join(" + ");
                *sets.entry(set).or_default() += 1;
            }
            bytes.sort_unstable();
            let Some((least, most)) = bytes.first().zip(bytes.last()) else {
                let _ = writeln!(out, "  {group:<22} {:>10}", 0);
                continue;
            };
            let _ = writeln!(
                out,
                "  {:<22} {:>10} {:>6} {:>6} {:>6}  {}",
                group,
                bytes.len(),
                least,
                bytes[bytes.len() / 2],
                most,
                sets.iter()
                    .map(|(set, n)| format!("[{set}] x{n}"))
                    .collect::<Vec<_>>()
                    .join("; "),
            );
        }

        let differing = self.conflicts.iter().filter(|c| c.types_differ).count();
        let _ = writeln!(
            out,
            "\nVertex inputs asked in two shapes by one effect's vertex programs: {} of a differing component type, {} of a differing width only",
            differing,
            self.conflicts.len() - differing
        );
        for conflict in self.conflicts.iter().filter(|c| c.types_differ) {
            let _ = writeln!(
                out,
                "  {} {}{}: {}",
                conflict.effect,
                conflict.semantic,
                conflict.index,
                (conflict.shapes.iter())
                    .map(|(shape, technique)| format!("{shape} ({technique})"))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }

        let _ = writeln!(
            out,
            "\nEffects with a technique of a group and no pass of it that builds{}:",
            if self.with_pack {
                ""
            } else {
                " (no pack given: only the stages are judged)"
            }
        );
        for (group, _) in WORLD_GROUPS {
            let Some(tally) = self.groups.get(group) else {
                continue;
            };
            let _ = writeln!(
                out,
                "  {:<22} {} of {} effects; techniques: {}",
                group,
                tally.unbuildable,
                tally.effects,
                tally
                    .techniques
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            let mut reasons: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
            for refused in self.unbuildable.iter().filter(|u| u.group == *group) {
                reasons
                    .entry(&refused.reason)
                    .or_default()
                    .insert(&refused.effect);
            }
            for (reason, effects) in reasons {
                let _ = writeln!(
                    out,
                    "      {} ({}): {}",
                    reason,
                    effects.len(),
                    effects.into_iter().collect::<Vec<_>>().join(" ")
                );
            }
        }

        let _ = writeln!(
            out,
            "\nRender states: the passes that set a state of each of the three blocks, and of none"
        );
        let _ = writeln!(out, "  {:<22} {}", "every pass", self.states.line());
        for (group, _) in WORLD_GROUPS {
            if let Some(states) = self.group_states.get(group) {
                let _ = writeln!(out, "  {:<22} {}", group, states.line());
            }
        }
        let _ = writeln!(out, "  each state's values, as state: value x passes");
        for (state, values) in &self.states.values {
            let _ = writeln!(
                out,
                "    {:>2}: {}",
                state,
                (values.iter())
                    .take(12)
                    .map(|(value, n)| format!("{value} x{n}"))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }

        let skinning = &self.skinning;
        let _ = writeln!(
            out,
            "\nSkinned techniques: {} names in {} effects, {} passes of which {} bind no bone buffer; the bone buffer {} by size: {}",
            skinning.techniques.len(),
            skinning.effects,
            skinning.passes,
            skinning.passes_without_bones,
            skinning.bone_buffer.as_deref().unwrap_or("(none)"),
            (skinning.bone_buffer_sizes.iter())
                .map(|(size, n)| format!("{size} bytes x{n} programs"))
                .collect::<Vec<_>>()
                .join(", "),
        );

        let instancing = &self.instancing;
        let _ = writeln!(
            out,
            "\nInstancing: {} technique names hold `instanced`, in {} passes of which {} bind a geometry stage; {} distinct geometry programs, {} of them a pass-through that names a viewport or a target, {} that bind a constant buffer",
            instancing.instanced_techniques.len(),
            instancing.instanced_passes,
            instancing.instanced_passes_with_geometry,
            instancing.geometry_programs,
            instancing.geometry_pass_through,
            instancing.geometry_with_buffers,
        );
        let _ = writeln!(
            out,
            "  names that are both deferred and instanced: {}; effects with an instanced technique and no ordinary twin: {}",
            instancing.deferred_instanced.len(),
            instancing.without_twin.len(),
        );
        let _ = writeln!(
            out,
            "  effects whose vertex and pixel passes read the instance's number: {}; {} more declare it and read it in none",
            (instancing.instance_id_readers.iter())
                .map(|(effect, techniques)| format!("{effect} ({} techniques)", techniques.len()))
                .collect::<Vec<_>>()
                .join(", "),
            instancing.instance_id_declared_only.len(),
        );
        out
    }
}

/// The census of the effects of `folder` in an install, or of every `.fxc` under a folder of loose files.
pub fn census(
    path: &Path,
    folder: &str,
    per_draw: &[String],
    pack: Option<&SpirvPack>,
) -> Result<Census, InventoryError> {
    let files = read_effect_files(path, folder)?;
    let mut unreadable = 0;
    let mut effects = Vec::new();
    for (name, bytes) in &files {
        match GrcEffect::parse(bytes) {
            Ok(effect) => {
                let stem = Path::new(name)
                    .file_stem()
                    .map_or_else(|| name.clone(), |s| s.to_string_lossy().into_owned());
                effects.push((stem, effect, bytes.as_slice()));
            }
            Err(_) => unreadable += 1,
        }
    }
    let mut census = Census::of(&effects, per_draw, pack);
    census.unreadable = unreadable;
    Ok(census)
}

#[cfg(test)]
mod tests;

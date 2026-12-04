//! GTA VI characters put together from the kits of ped catalogues: a kit's values and map keys
//! taken up its template chain, an outfit's members expanded through the sets it names, and each
//! part's layer covered by the hide masks the other parts apply to it.
//!
//! ⚠ A kit id can occur more than once across catalogues, each time with other states: every
//! lookup keeps each occurrence, and which one is worn is chosen by the state a member asks for.

use std::collections::HashMap;

use super::ped_assets::BASE;
use super::ped_catalogue::{AssetKit, AssetState, PedCatalogue, SetKit, SetMember};

/// The further asset of a garment's state that holds the drawable with its covered faces cut away,
/// worn in place of the whole one where another part covers some of its layer.
pub const CULL_DRAWABLE: u32 = 0x46E1_A048;

/// Every kit of a set of catalogues by its id, each occurrence kept with its catalogue's position.
pub struct Library<'a> {
    catalogues: &'a [PedCatalogue],
    asset_kits: HashMap<u32, Vec<(usize, &'a AssetKit)>>,
    set_kits: HashMap<u32, Vec<(usize, &'a SetKit)>>,
}

/// An asset kit as worn: every value, tag and state word from the nearest kit of its chain that
/// states it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ResolvedKit {
    /// The position in the library of the catalogue the kit was found in.
    pub catalogue: usize,
    pub id: u32,
    pub template: u32,
    pub category: u32,
    pub palette: u32,
    /// The rows of the palette its three tints pick; 255 picks none.
    pub tints: [u8; 3],
    pub layered: u32,
    pub tags: Vec<(u32, Vec<u32>)>,
    /// The state worn, its words, further assets, layer and hide masks inherited key by key.
    pub state: AssetState,
}

impl ResolvedKit {
    /// The values of its tag `key`; empty where no kit of its chain states it.
    pub fn tag(&self, key: u32) -> &[u32] {
        (self.tags.iter())
            .find_map(|(k, values)| (*k == key).then_some(&values[..]))
            .unwrap_or(&[])
    }

    /// Its `kitType` tag's first value, 0 where it states none.
    pub fn kind(&self) -> u32 {
        self.tag(crate::string_hash(b"kitType"))
            .first()
            .copied()
            .unwrap_or(0)
    }
}

/// One part of an assembled character.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CharacterPart {
    pub kit: ResolvedKit,
    /// What the other parts' masks cover of this part's layer, a bit a region.
    pub cull_mask: [u8; 32],
    /// Whether the other parts cover every region of its layer.
    pub hidden: bool,
}

impl CharacterPart {
    /// The drawable word worn: the cut one where something covers part of its layer and its state
    /// names one, else the whole one; 0 for a part with no mesh.
    pub fn drawable(&self) -> u64 {
        let cut = (self.cull_mask != [0; 32])
            .then(|| self.kit.state.more_asset(CULL_DRAWABLE))
            .flatten();
        cut.unwrap_or(self.kit.state.drawable)
    }
}

/// A character as its kits assemble it.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Character {
    pub parts: Vec<CharacterPart>,
    /// Each id asked for, or named by a set, that no kit of the library has.
    pub missing: Vec<u32>,
}

impl<'a> Library<'a> {
    pub fn new(catalogues: &'a [PedCatalogue]) -> Self {
        let mut asset_kits: HashMap<u32, Vec<(usize, &AssetKit)>> = HashMap::new();
        let mut set_kits: HashMap<u32, Vec<(usize, &SetKit)>> = HashMap::new();
        for (at, catalogue) in catalogues.iter().enumerate() {
            for kit in catalogue.asset_kits() {
                asset_kits.entry(kit.id).or_default().push((at, kit));
            }
            for kit in catalogue.set_kits() {
                set_kits.entry(kit.id).or_default().push((at, kit));
            }
        }
        Self {
            catalogues,
            asset_kits,
            set_kits,
        }
    }

    /// Every asset kit, in catalogue and body order, with its catalogue's position.
    pub fn every_asset_kit(&self) -> impl Iterator<Item = (usize, &'a AssetKit)> {
        let catalogues = self.catalogues;
        (catalogues.iter().enumerate()).flat_map(|(at, c)| c.asset_kits().map(move |k| (at, k)))
    }

    /// Every set kit, in catalogue and body order, with its catalogue's position.
    pub fn every_set_kit(&self) -> impl Iterator<Item = (usize, &'a SetKit)> {
        let catalogues = self.catalogues;
        (catalogues.iter().enumerate()).flat_map(|(at, c)| c.set_kits().map(move |k| (at, k)))
    }

    /// Each occurrence of the asset kit `id`.
    pub fn asset_kits(&self, id: u32) -> &[(usize, &'a AssetKit)] {
        self.asset_kits.get(&id).map_or(&[], Vec::as_slice)
    }

    /// Each occurrence of the set kit `id`.
    pub fn set_kits(&self, id: u32) -> &[(usize, &'a SetKit)] {
        self.set_kits.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The kit `kit`, of the catalogue at `at`, takes its template from: of the kits of that id,
    /// the one in its own catalogue, else the first.
    pub fn template_of(&self, at: usize, kit: &AssetKit) -> Option<(usize, &'a AssetKit)> {
        if kit.template_name == 0 || kit.template_name == kit.id {
            return None;
        }
        let found = self.asset_kits(kit.template_name);
        (found.iter().find(|(c, _)| *c == at))
            .or_else(|| found.first())
            .copied()
    }

    /// `kit` and each kit up its template chain, nearest first; a chain that loops ends before
    /// the kit it would repeat.
    pub fn chain(&self, at: usize, kit: &'a AssetKit) -> Vec<(usize, &'a AssetKit)> {
        let mut chain = vec![(at, kit)];
        while let Some(next) = chain.last().and_then(|(c, k)| self.template_of(*c, k)) {
            let seen = |(c, k): &(usize, &AssetKit)| *c == next.0 && std::ptr::eq(*k, next.1);
            if chain.iter().any(seen) {
                break;
            }
            chain.push(next);
        }
        chain
    }

    /// The category of `kit`: its own, else the nearest of its chain's; 0 where none states one.
    pub fn category(&self, at: usize, kit: &'a AssetKit) -> u32 {
        (self.chain(at, kit).iter())
            .map(|(_, k)| k.category)
            .find(|c| *c != 0)
            .unwrap_or(0)
    }

    /// `kit` worn in state `state`, each value and each map key from the nearest kit of its chain
    /// that states it; state 0 is `Base` where the chain states it, else the first state it states.
    pub fn resolve(&self, at: usize, kit: &'a AssetKit, state: u32) -> ResolvedKit {
        let chain = self.chain(at, kit);
        let state = match state {
            0 => default_state(&chain),
            named => named,
        };
        let mut out = ResolvedKit {
            catalogue: at,
            id: kit.id,
            template: kit.template_name,
            category: 0,
            palette: 0,
            tints: [255; 3],
            layered: 0,
            tags: Vec::new(),
            state: empty_state(state),
        };
        let mut tinted = false;
        for (_, link) in &chain {
            fill(&mut out.category, link.category);
            fill(&mut out.palette, link.palette);
            fill(&mut out.layered, link.layered);
            // A kit that picks no row of any tint leaves the choice to its template.
            if !tinted && link.tints != [255; 3] {
                out.tints = link.tints;
                tinted = true;
            }
            for (key, values) in &link.tags {
                if out.tags.iter().all(|(k, _)| k != key) {
                    out.tags.push((*key, values.clone()));
                }
            }
            if let Some(own) = link.states.iter().find(|s| s.name == state) {
                inherit(&mut out.state, own);
            }
        }
        out
    }

    /// The occurrence of the asset kit `kit` that is worn in `state`: of those whose chain states
    /// it, the one in catalogue `near`, else the first; else the first of any.
    fn occurrence(
        &self,
        kit: u32,
        state: u32,
        near: Option<usize>,
    ) -> Option<(usize, &'a AssetKit)> {
        let found = self.asset_kits(kit);
        let states = |(c, k): &&(usize, &'a AssetKit)| {
            state == 0
                || (self.chain(*c, k).iter())
                    .any(|(_, link)| link.states.iter().any(|s| s.name == state))
        };
        let stating = || found.iter().filter(states);
        (stating().find(|(c, _)| Some(*c) == near))
            .or_else(|| stating().next())
            .or_else(|| found.first())
            .copied()
    }

    /// The asset kits `ids` wear, each with the state it is worn in: an asset kit's id stands for
    /// itself, a set kit's for its members, a member set expanded in place; an id no kit has is
    /// named in the second list.
    pub fn expand(&self, ids: &[u32]) -> (Vec<(usize, &'a AssetKit, u32)>, Vec<u32>) {
        let (mut worn, mut missing) = (Vec::new(), Vec::new());
        let mut open = Vec::new();
        for &id in ids {
            self.expand_member(id, 0, None, &mut open, &mut worn, &mut missing);
        }
        (worn, missing)
    }

    fn expand_member(
        &self,
        id: u32,
        state: u32,
        near: Option<usize>,
        open: &mut Vec<u32>,
        worn: &mut Vec<(usize, &'a AssetKit, u32)>,
        missing: &mut Vec<u32>,
    ) {
        if let Some((at, kit)) = self.occurrence(id, state, near) {
            worn.push((at, kit, state));
            return;
        }
        let sets = self.set_kits(id);
        let Some(&(at, set)) = (sets.iter().find(|(c, _)| Some(*c) == near)).or(sets.first())
        else {
            missing.push(id);
            return;
        };
        // A set that names a set being expanded would loop.
        if open.contains(&id) {
            return;
        }
        open.push(id);
        for member in &set.members {
            self.expand_member(member.kit, member.state, Some(at), open, worn, missing);
        }
        open.pop();
    }

    /// The character `ids` assemble, each part resolved up its chain once, and with
    /// `hide_covered` each part's layer covered by the masks the others apply to it.
    pub fn assemble(&self, ids: &[u32], hide_covered: bool) -> Character {
        let members: Vec<SetMember> = (ids.iter())
            .map(|&kit| SetMember { kit, state: 0 })
            .collect();
        self.assemble_members(&members, hide_covered)
    }

    /// [`Self::assemble`] of kits each named with the state it is worn in, 0 for its default.
    pub fn assemble_members(&self, members: &[SetMember], hide_covered: bool) -> Character {
        let (mut worn, mut missing, mut open) = (Vec::new(), Vec::new(), Vec::new());
        for member in members {
            self.expand_member(
                member.kit,
                member.state,
                None,
                &mut open,
                &mut worn,
                &mut missing,
            );
        }
        let mut seen = Vec::new();
        let mut parts = Vec::new();
        for (at, kit, state) in worn {
            let kit = self.resolve(at, kit, state);
            // The same kit in the same state named by two sets is one part.
            let key = (kit.catalogue, kit.id, kit.state.name);
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            parts.push(CharacterPart {
                kit,
                cull_mask: [0; 32],
                hidden: false,
            });
        }
        if hide_covered {
            apply_hide_masks(&mut parts);
        }
        Character { parts, missing }
    }
}

/// Give each part the union of the masks every other part applies to its layer, and hide a part
/// whose every region is covered.
pub fn apply_hide_masks(parts: &mut [CharacterPart]) {
    let masks: Vec<[u8; 32]> = (0..parts.len())
        .map(|i| {
            let mut covered = [0u8; 32];
            let layer = parts[i].kit.state.cull_group;
            if layer == 0 {
                return covered;
            }
            let others = (parts.iter().enumerate()).filter(|(j, _)| *j != i);
            for (_, other) in others {
                for (target, mask) in &other.kit.state.cull_masks {
                    if *target == layer {
                        for (dst, src) in covered.iter_mut().zip(mask) {
                            *dst |= src;
                        }
                    }
                }
            }
            covered
        })
        .collect();
    for (part, mask) in parts.iter_mut().zip(masks) {
        part.cull_mask = mask;
        part.hidden = mask == [0xFF; 32];
    }
}

/// The state a kit is worn in when none is named: `Base` where its chain states it, else the
/// first state the chain states, nearest first; 0 where it states none.
fn default_state(chain: &[(usize, &AssetKit)]) -> u32 {
    let states = || chain.iter().flat_map(|(_, k)| &k.states);
    (states().find(|s| s.name == BASE))
        .or_else(|| states().next())
        .map_or(0, |s| s.name)
}

fn empty_state(name: u32) -> AssetState {
    AssetState {
        name,
        drawable: 0,
        albedo: 0,
        normal: 0,
        material: 0,
        more: Vec::new(),
        cull_group: 0,
        cull_masks: Vec::new(),
    }
}

/// Set `value` to `stated` where nothing nearer stated one.
fn fill<T: PartialEq + Default + Copy>(value: &mut T, stated: T) {
    if *value == T::default() {
        *value = stated;
    }
}

/// Take into `worn` each word, further asset, layer and hide mask `own` states that nothing
/// nearer stated.
fn inherit(worn: &mut AssetState, own: &AssetState) {
    fill(&mut worn.drawable, own.drawable);
    fill(&mut worn.albedo, own.albedo);
    fill(&mut worn.normal, own.normal);
    fill(&mut worn.material, own.material);
    for (key, word) in &own.more {
        if *word != 0 && worn.more_asset(*key).is_none() {
            worn.more.push((*key, *word));
        }
    }
    fill(&mut worn.cull_group, own.cull_group);
    for (target, mask) in &own.cull_masks {
        if *target != 0 && worn.cull_masks.iter().all(|(t, _)| t != target) {
            worn.cull_masks.push((*target, *mask));
        }
    }
}

#[cfg(test)]
mod tests;

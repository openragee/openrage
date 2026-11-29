//! A level-of-detail parent removed with its children: each child, in its own map or another,
//! takes the form a parentless entity of its level holds.
//!
//! ⚠ An entity or prop list with selector −1 and a `parentIndex` names an element of its own map,
//! so a removal there lowers every such index above the entity that goes, and an addition raises
//! every one into the lists.

use std::ops::Range;

use crate::container::rpf::Rpf9Sections;
use crate::meta::binary::rbm::gta6_grow::{
    give_back_slot, remove_element, shrink_block, slots_stated,
};
use crate::meta::binary::rbm::schema::RbmModel;

use super::super::links::{LodLink, MapLinks};
use super::super::{u64_at, Entity, ENTITY_SIZE, ORPHAN_HD, PROP_LIST_SIZE};
use super::{
    check, data, map_data, map_links, put_in, record, MapGrowError, Result, ENTITIES, EXTENSIONS,
    HD, INSTANCE, LOD_LEVEL, NUM_CHILDREN, PARENT_INDEX, PROP_LISTS, SELECTOR,
};

/// `contentFlags` bit 15, which no map that selects no parent map holds.
const CONTENT_BIT_15: u32 = 1 << 15;
/// The bytes of a `CEntityDef` an orphan's form is judged by.
const READ: usize = 0x84;

/// Entity `index` removed, its children in its own map made parentless and the later own-map
/// links lowered; `elsewhere` counts its children in other maps, `None` where none were looked for.
/// Returns the bytes of its record left in its block.
pub(super) fn remove_own(
    sections: &mut Rpf9Sections,
    index: usize,
    elsewhere: Option<u32>,
) -> Result<usize> {
    let stated = slots_stated(&sections.virtual_section);
    let mut s = sections.clone();
    let (model, map) = map_data(&s)?;
    let (_, l) = map_links(&s)?;
    let count = map.entities.len();
    let e = (map.entities.get(index)).ok_or(MapGrowError::NoEntity { index, count })?;
    let link = *(l.entities.get(index)).ok_or(MapGrowError::NoEntity { index, count })?;
    let own = own_children(&l, index);
    let found = u32::try_from(own.len())
        .unwrap_or(u32::MAX)
        .saturating_add(elsewhere.unwrap_or(0));
    if found != e.num_children {
        return Err(match elsewhere {
            None => MapGrowError::Children {
                index,
                children: e.num_children,
            },
            Some(_) => MapGrowError::ChildrenNotFound {
                index,
                children: e.num_children,
                found,
            },
        });
    }
    let mut expected = map.clone();
    let mut links = l.clone();
    for &k in &own {
        let (Some(e), Some(link)) = (expected.entities.get_mut(k), links.entities.get_mut(k))
        else {
            return Err(MapGrowError::Pointer(k));
        };
        orphan(&mut s, &model, map.name, k, e, link)?;
    }
    // An in-map parent loses the child that goes.
    if link.map.is_none() && link.parent_index >= 0 {
        let p = (usize::try_from(link.parent_index).ok())
            .filter(|p| *p < count)
            .ok_or(MapGrowError::NotAnEntity(link.parent_index))?;
        let held = expected.entities[p].num_children;
        let Some(now) = held.checked_sub(1).filter(|n| *n > 0) else {
            return Err(MapGrowError::ChildCount {
                index: p,
                children: held,
                by: -1,
            });
        };
        expected.entities[p].num_children = now;
        let (block, at) = record(&model, p)?;
        put_in(&mut s, &model, block, at + NUM_CHILDREN, &now.to_le_bytes())?;
    }
    for (k, link) in l.entities.iter().enumerate() {
        let later = usize::try_from(link.parent_index).is_ok_and(|at| at > index);
        if link.map.is_some() || !later {
            continue;
        }
        let now = link.parent_index - 1;
        let (block, at) = record(&model, k)?;
        put_in(&mut s, &model, block, at + PARENT_INDEX, &now.to_le_bytes())?;
        if let (Some(e), Some(held)) = (expected.entities.get_mut(k), links.entities.get_mut(k)) {
            (e.parent_index, held.parent_index) = (now, now);
        }
    }
    let lists = prop_lists(&model)?;
    for (k, link) in l.prop_lists.iter().enumerate() {
        let Some(at) = usize::try_from(link.parent_index)
            .ok()
            .filter(|at| *at >= index)
        else {
            continue;
        };
        if link.map.is_some() {
            continue;
        }
        if at == index {
            return Err(MapGrowError::Orphaned {
                what: "prop list",
                index: k,
                at,
            });
        }
        let now = link.parent_index - 1;
        let (block, at) = prop_list_record(lists, k)?;
        put_in(&mut s, &model, block, at + PARENT_INDEX, &now.to_le_bytes())?;
        if let Some(held) = links.prop_lists.get_mut(k) {
            held.parent_index = now;
        }
    }
    let (block, at) = record(&model, index)?;
    remove_element(&mut s, model.root_block_id, ENTITIES, index)?;
    // The record goes with the padding and the block-map slot an addition took, so an entity
    // added and removed again leaves the bytes it found; one whose block holds other bytes after
    // it, or cannot give its end back, stays as bytes nothing names. An interior's record always
    // stays: an addition never makes one. A pointer array an addition moved or filled stays as it
    // is, and the count says only the record's bytes.
    let moved = match e.interior {
        true => None,
        false => freed(&s, block, at)?,
    };
    let left = match moved {
        Some(f) => {
            s = f;
            0
        }
        None => match record_len(&model, block) {
            0 => ENTITY_SIZE as usize,
            n => n,
        },
    };
    expected.entities.remove(index);
    links.entities.remove(index);
    let mut given = s.clone();
    if give_back_slot(&mut given, stated).unwrap_or(false) && check(&given, &expected).is_ok() {
        s = given;
    }
    check(&s, &expected)?;
    links_hold(&s, &links)?;
    *sections = s;
    Ok(left)
}

/// The size of the records of block `block`'s class, 0 where it names none.
fn record_len(model: &RbmModel, block: u32) -> usize {
    (i32::try_from(block).ok())
        .and_then(|id| model.block(id))
        .and_then(|b| model.classes.get(&b.data_type))
        .map_or(0, |c| c.data_size as usize)
}

/// `s` with the record at `at` of block `block`, which no entity left names, taken out: the
/// records after it move down over it, and the block gives back its end, with the zero bytes from
/// the record before a last one up to the 16-byte edge it starts at, which an addition pads with.
// `None` where the bytes after it are not only the records left, a word other than an entity's
// pointer names them, the block would be emptied, or the result reads otherwise.
fn freed(s: &Rpf9Sections, block: u32, at: usize) -> Result<Option<Rpf9Sections>> {
    let (model, map) = map_data(s)?;
    let stride = record_len(&model, block);
    let Some(bytes) = data(&model, block) else {
        return Ok(None);
    };
    let len = bytes.len();
    if stride == 0 || at + stride > len {
        return Ok(None);
    }
    let mut held = Vec::new();
    for k in 0..map.entities.len() {
        let (b, o) = record(&model, k)?;
        if b == block {
            held.push((k, o));
        }
    }
    let before = (held.iter())
        .filter(|(_, o)| *o <= at)
        .map(|(_, o)| o + stride)
        .max()
        .unwrap_or(0);
    let mut tail: Vec<(usize, usize)> = held.into_iter().filter(|(_, o)| *o > at).collect();
    tail.sort_unstable_by_key(|(_, o)| *o);
    let packed = (tail.iter().enumerate()).all(|(j, (_, o))| *o == at + stride * (j + 1));
    if before > at || !packed || at + stride * (tail.len() + 1) != len {
        return Ok(None);
    }
    let kept = match (tail.is_empty(), at % 16) {
        (false, _) => len - stride,
        // An addition's padding runs from what the block held to the 16-byte edge, under 16 bytes.
        // ⚠ Zeros the block itself ended in cannot be told from it, so they go too.
        (true, 0) => {
            let floor = before.max(at.saturating_sub(15));
            let mut q = at;
            while q > floor && bytes[q - 1] == 0 {
                q -= 1;
            }
            q
        }
        (true, _) => at,
    };
    if kept == 0 {
        return Ok(None);
    }
    let mut f = s.clone();
    if !tail.is_empty() {
        let outside = || MapGrowError::Outside("entity pointers");
        let root = data(&model, model.root_block_id).ok_or(MapGrowError::Outside("root block"))?;
        let array = u64_at(root, ENTITIES)?;
        let slots = (array & 0xFFF) as u32;
        let first = usize::try_from(array >> 20).map_err(|_| outside())?;
        let entity_pointers = (slots, first..first + 8 * map.entities.len());
        // A word naming the removed record would name the one that slides into its place; only
        // the removed record's own extension pointers, which go with it, may.
        let dead = extensions_of(bytes, at);
        if named_elsewhere(&model, block, at..len, &entity_pointers, dead.as_ref()) {
            return Ok(None);
        }
        put_in(&mut f, &model, block, at, &bytes[at + stride..])?;
        let held = data(&model, slots).ok_or_else(outside)?;
        for (k, o) in &tail {
            let raw = u64_at(held, first + 8 * k)?;
            let now = (raw & 0xF_FFFF) | (((o - stride) as u64) << 20);
            put_in(&mut f, &model, slots, first + 8 * k, &now.to_le_bytes())?;
        }
    }
    if shrink_block(&mut f, block, len - kept).is_err() {
        return Ok(None);
    }
    Ok(map_data(&f).ok().filter(|(_, m)| *m == map).map(|_| f))
}

/// The block and span of the elements of the `extensions` array of the record at `at`, if any.
fn extensions_of(bytes: &[u8], at: usize) -> Option<(u32, Range<usize>)> {
    let field = at + EXTENSIONS as usize;
    let raw = u64_at(bytes, field).ok()?;
    let count = bytes.get(field + 8..field + 10)?;
    let count = usize::from(u16::from_le_bytes([count[0], count[1]]));
    let first = usize::try_from(raw >> 20).ok()?;
    let block = (raw & 0xFFF) as u32;
    (block != 0 && (raw >> 12) & 0xFF == 0 && count > 0).then(|| (block, first..first + 8 * count))
}

/// Whether a word of a block, other than an entity pointer of `entity_pointers` or a word of
/// `skipped` (each their block and span), packs a pointer into `span` of block `block`.
fn named_elsewhere(
    model: &RbmModel,
    block: u32,
    span: Range<usize>,
    entity_pointers: &(u32, Range<usize>),
    skipped: Option<&(u32, Range<usize>)>,
) -> bool {
    let (slots, own) = entity_pointers;
    (model.data_blocks.iter().enumerate()).any(|(i, b)| {
        let id = i as u32 + 1;
        (0..b.data.len() / 8).map(|w| 8 * w).any(|o| {
            if id == *slots && own.contains(&o) && (o - own.start).is_multiple_of(8) {
                return false;
            }
            if skipped.is_some_and(|(dead, words)| id == *dead && words.contains(&o)) {
                return false;
            }
            let raw = u64_at(&b.data, o).unwrap_or(0);
            let target = usize::try_from(raw >> 20).unwrap_or(usize::MAX);
            raw & 0xFFF == u64::from(block) && (raw >> 12) & 0xFF == 0 && span.contains(&target)
        })
    })
}

/// How many entities of `others` pick the map `parent` and name its entity `index`.
pub(super) fn children_across(others: &[Rpf9Sections], parent: u32, index: usize) -> Result<u32> {
    let mut found = 0usize;
    for other in others {
        match map_links(other) {
            Ok((_, l)) => found += selected_children(&l, parent, index).len(),
            Err(MapGrowError::NotMapData) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(u32::try_from(found).unwrap_or(u32::MAX))
}

/// The entities that pick the map `parent` and name its entity `index` made parentless; returns
/// how many.
pub(super) fn orphan_selected(
    sections: &mut Rpf9Sections,
    parent: u32,
    index: usize,
) -> Result<usize> {
    let mut s = sections.clone();
    let (model, map) = map_data(&s)?;
    let (_, l) = map_links(&s)?;
    let children = selected_children(&l, parent, index);
    if children.is_empty() {
        return Ok(0);
    }
    let mut expected = map.clone();
    let mut links = l.clone();
    for &k in &children {
        let (Some(e), Some(link)) = (expected.entities.get_mut(k), links.entities.get_mut(k))
        else {
            return Err(MapGrowError::Pointer(k));
        };
        orphan(&mut s, &model, map.name, k, e, link)?;
    }
    let selects = (links.entities.iter().chain(&links.prop_lists)).any(|k| k.map.is_some());
    if !selects && map.content_flags & CONTENT_BIT_15 != 0 {
        return Err(MapGrowError::SelectsNothing {
            map: map.name,
            held: "its contentFlags hold bit 15",
        });
    }
    if !selects && map.parent != 0 {
        return Err(MapGrowError::SelectsNothing {
            map: map.name,
            held: "its parent word is set",
        });
    }
    check(&s, &expected)?;
    links_hold(&s, &links)?;
    *sections = s;
    Ok(children.len())
}

/// The entities of `l` with selector −1 whose `parentIndex` is `index`.
fn own_children(l: &MapLinks, index: usize) -> Vec<usize> {
    (l.entities.iter().enumerate())
        .filter(|(_, k)| k.map.is_none() && usize::try_from(k.parent_index).ok() == Some(index))
        .map(|(k, _)| k)
        .collect()
}

/// The entities of `l` that pick the map `parent` and name its entity `index`.
fn selected_children(l: &MapLinks, parent: u32, index: usize) -> Vec<usize> {
    let Some(selected) = l.lod_parents.iter().position(|p| p.name == parent) else {
        return Vec::new();
    };
    (l.entities.iter().enumerate())
        .filter(|(_, k)| {
            k.map == Some(selected) && usize::try_from(k.parent_index).ok() == Some(index)
        })
        .map(|(k, _)| k)
        .collect()
}

/// Entity `k`'s record written parentless: an HD entity becomes ORPHANHD, another keeps its
/// level and `numChildren`, and no other byte changes.
fn orphan(
    s: &mut Rpf9Sections,
    model: &RbmModel,
    map: u32,
    k: usize,
    e: &mut Entity,
    link: &mut LodLink,
) -> Result<()> {
    let (block, at) = record(model, k)?;
    let bytes = (data(model, block))
        .and_then(|d| d.get(at..at + READ))
        .ok_or(MapGrowError::Pointer(k))?;
    if e.lod_level == HD && !shipped_orphan(e, bytes) {
        return Err(MapGrowError::OrphanForm { map, index: k });
    }
    let none = (-1i16).to_le_bytes();
    put_in(s, model, block, at + PARENT_INDEX, &none)?;
    put_in(s, model, block, at + INSTANCE, &none)?;
    put_in(s, model, block, at + SELECTOR, &[0xFF])?;
    if e.lod_level == HD {
        put_in(s, model, block, at + LOD_LEVEL, &[ORPHAN_HD])?;
        e.lod_level = ORPHAN_HD;
    }
    (e.parent_index, e.hash_e74c3c23) = (-1, -1);
    *link = LodLink {
        map: None,
        parent_index: -1,
        instance: -1,
    };
    Ok(())
}

/// Whether an HD entity's other fields are ones a shipped ORPHANHD holds.
// No ORPHANHD holds a `numChildren`, flag bit 15, or together +0x7D 0, +0x82 0, a `childLodDist`
// of 0 or less, flag bits 19 and 20 set, bit 7 clear and a `lodDist` of −1.
fn shipped_orphan(e: &Entity, record: &[u8]) -> bool {
    let bit = |b: u32| e.flags & (1 << b) != 0;
    let signature = record.get(0x7D) == Some(&0)
        && record.get(0x82..0x84) == Some(&[0, 0][..])
        && e.child_lod_dist <= 0.0
        && bit(19)
        && bit(20)
        && !bit(7)
        && e.lod_dist.to_bits() == (-1.0f32).to_bits();
    e.num_children == 0 && !bit(15) && !signature
}

/// Each own-map link (selector −1) of an entity or prop list into the lists, at `count` or past,
/// raised for an entity added at `count`, in place; returns the links as they now read.
pub(super) fn own_links_raised(sections: &mut Rpf9Sections, count: usize) -> Result<MapLinks> {
    let (model, l) = map_links(sections)?;
    let lists = prop_lists(&model)?;
    let raised = |link: &LodLink| {
        link.map.is_none() && usize::try_from(link.parent_index).is_ok_and(|at| at >= count)
    };
    let mut links = l.clone();
    for (k, link) in l
        .entities
        .iter()
        .enumerate()
        .filter(|(_, link)| raised(link))
    {
        let (block, at) = record(&model, k)?;
        let now = (link.parent_index.checked_add(1)).ok_or(MapGrowError::IndexRange {
            what: "entity",
            index: k,
        })?;
        put_in(
            sections,
            &model,
            block,
            at + PARENT_INDEX,
            &now.to_le_bytes(),
        )?;
        links.entities[k].parent_index = now;
    }
    for (k, link) in l
        .prop_lists
        .iter()
        .enumerate()
        .filter(|(_, link)| raised(link))
    {
        let (block, at) = prop_list_record(lists, k)?;
        let now = (link.parent_index.checked_add(1)).ok_or(MapGrowError::IndexRange {
            what: "prop list",
            index: k,
        })?;
        put_in(
            sections,
            &model,
            block,
            at + PARENT_INDEX,
            &now.to_le_bytes(),
        )?;
        links.prop_lists[k].parent_index = now;
    }
    Ok(links)
}

/// The map's `PropInstanceList` word, which holds its prop list records in place.
fn prop_lists(model: &RbmModel) -> Result<u64> {
    let root = data(model, model.root_block_id).ok_or(MapGrowError::Outside("root block"))?;
    Ok(u64_at(root, PROP_LISTS)?)
}

/// The block and offset of prop list `k`'s record, of those the word `lists` holds in place.
fn prop_list_record(lists: u64, k: usize) -> Result<(u32, usize)> {
    let at = (usize::try_from(lists >> 20).ok())
        .and_then(|first| first.checked_add(PROP_LIST_SIZE as usize * k))
        .ok_or(MapGrowError::Outside("prop list"))?;
    Ok(((lists & 0xFFF) as u32, at))
}

pub(super) fn links_hold(s: &Rpf9Sections, expected: &MapLinks) -> Result<()> {
    let (_, again) = map_links(s).map_err(|e| MapGrowError::ReadBack(e.to_string()))?;
    match again == *expected {
        true => Ok(()),
        false => Err(MapGrowError::ReadBack(
            "a parent link reads back otherwise than it was written".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{entity, links_of, lod_entity, loose, map, map_of, put};
    use super::super::{remove_entity, remove_entity_across};
    use super::*;
    use crate::gta6::map::links::LodTarget;

    const MAP: u32 = 0x1111_0001;
    const PARENT: u32 = 0x3333_0001;
    const CHILD: u32 = 0x5555_0001;

    /// An entity record of level `level` with selector −1 and in-map `parentIndex` `parent`.
    fn in_map(seed: u32, level: u8, parent: i16, children: u32) -> Vec<u8> {
        let mut r = lod_entity(seed, children);
        r[LOD_LEVEL] = level;
        put(&mut r, PARENT_INDEX, &parent.to_le_bytes());
        r
    }

    /// A LOD entity whose parent is entity 0 of the first parent map, with `children` children.
    fn parented_lod(seed: u32, children: u32) -> Vec<u8> {
        let mut r = entity(seed, 1, 0);
        put(&mut r, NUM_CHILDREN, &children.to_le_bytes());
        r
    }

    fn content_flags(s: &mut Rpf9Sections, flags: u32) {
        let (model, _) = map_data(s).expect("a map");
        put_in(s, &model, model.root_block_id, 0x84, &flags.to_le_bytes()).expect("written");
    }

    /// The map, its parent map, and a child map whose entities are `children`.
    fn three(children: &[Vec<u8>], parent_word: u32) -> (Rpf9Sections, [Rpf9Sections; 2]) {
        let m = map_of(
            MAP,
            0,
            &[PARENT],
            &[parented_lod(0x100, 2), parented_lod(0x101, 1)],
        );
        let parent = map_of(PARENT, 0, &[], &[lod_entity(0x300, 3)]);
        (m, [parent, map_of(CHILD, parent_word, &[MAP], children)])
    }

    #[test]
    fn a_removed_parent_s_children_elsewhere_take_the_parentless_form_and_the_rest_renumber() {
        let children = [
            entity(0x500, 0, 0),
            entity(0x501, 0, 0),
            entity(0x502, 0, 1),
        ];
        let (mut m, mut others) = three(&children, 0);

        // Without the child map its children are not found, and nothing is written.
        let kept = (m.clone(), others[0].clone());
        let mut alone = [others[0].clone()];
        let err = remove_entity_across(&mut m, &mut alone, 0)
            .expect_err("refused")
            .to_string();
        assert!(err.contains("holds 2 children, and 0 are found"), "{err}");
        assert_eq!((&m, &alone[0]), (&kept.0, &kept.1));

        let before = map(&others[1]);
        let listed = links_of(&others[1]).lod_parents;
        let changed = remove_entity_across(&mut m, &mut others, 0).expect("removed");
        assert_eq!(changed, [0, 1]);
        assert_eq!(map(&m).entities.len(), 1);
        assert_eq!(map(&others[0]).entities[0].num_children, 2);
        let mut want = before.clone();
        for e in &mut want.entities[..2] {
            (e.parent_index, e.hash_e74c3c23, e.lod_level) = (-1, -1, ORPHAN_HD);
        }
        want.entities[2].parent_index = 0;
        assert_eq!(map(&others[1]), want);
        let l = links_of(&others[1]);
        assert_eq!(l.entities[0].map, None);
        assert_eq!(l.entities[2].map, Some(0));
        assert_eq!(l.lod_parents, listed, "the 0x58 list is kept");
        assert_eq!(map(&loose(&others[1])), want);
    }

    #[test]
    fn a_child_map_left_selecting_nothing_is_refused_where_its_parent_word_or_bit_15_is_set() {
        let one = [entity(0x500, 0, 1)];
        for (word, flags, why) in [(MAP, 0, "parent word"), (0, CONTENT_BIT_15, "bit 15")] {
            let (mut m, mut others) = three(&one, word);
            content_flags(&mut others[1], flags);
            let kept = others.clone();
            let err = remove_entity_across(&mut m, &mut others, 1)
                .expect_err("refused")
                .to_string();
            assert!(err.contains(why), "{err}");
            assert_eq!(others, kept);
        }
        let (mut m, mut others) = three(&one, 0);
        remove_entity_across(&mut m, &mut others, 1).expect("removed");
        let l = links_of(&others[1]);
        assert_eq!(l.entities[0].map, None);
        assert_eq!(l.lod_parents.len(), 1, "the entry no element selects stays");
    }

    #[test]
    fn an_hd_child_whose_fields_no_orphan_holds_and_a_grandparent_left_childless_are_refused() {
        let mut odd = entity(0x500, 0, 1);
        put(&mut odd, 0x64, &0f32.to_le_bytes());
        let (mut m, mut others) = three(&[odd], 0);
        let err = remove_entity_across(&mut m, &mut others, 1)
            .expect_err("refused")
            .to_string();
        assert!(err.contains("no shipped ORPHANHD"), "{err}");

        let (mut m, [_, child]) = three(&[entity(0x500, 0, 1)], 0);
        let mut others = [map_of(PARENT, 0, &[], &[lod_entity(0x300, 1)]), child];
        let err = remove_entity_across(&mut m, &mut others, 1)
            .expect_err("refused")
            .to_string();
        assert!(err.contains("holds 1 children"), "{err}");
    }

    #[test]
    fn an_in_map_child_goes_parentless_and_later_in_map_links_lower_with_its_parent() {
        // Level 6, a level 4 under it, a level 3 under that, all in one map with no parent maps.
        let entities = [
            in_map(0x100, 6, -1, 1),
            in_map(0x101, 4, 0, 1),
            in_map(0x102, 3, 1, 1),
        ];
        let s = map_of(MAP, 0, &[], &entities);

        // Entity 1 goes: entity 2 is its child, and entity 0 would be left with no child.
        let mut work = s.clone();
        let err = remove_entity(&mut work, 1)
            .expect_err("refused")
            .to_string();
        assert!(err.contains("entity 0 holds 1 children"), "{err}");
        assert_eq!(work, s);

        let before = map(&s);
        remove_entity(&mut work, 0).expect("removed");
        let mut want = vec![before.entities[1].clone(), before.entities[2].clone()];
        (want[0].parent_index, want[0].hash_e74c3c23) = (-1, -1);
        want[1].parent_index = 0;
        assert_eq!(map(&work).entities, want);
        assert_eq!(map(&work).entities[0].lod_level, 4, "a LOD level is kept");
        assert_eq!(map(&work).entities[0].num_children, 1);
        assert_eq!(links_of(&work).entities[1].parent_index, 0);
        assert_eq!(map(&loose(&work)).entities, want);

        // A level 3 whose child is in another map is refused alone.
        let err = remove_entity(&mut work, 1)
            .expect_err("refused")
            .to_string();
        assert!(err.contains("parent of 1 elements"), "{err}");
    }

    /// A prop list record whose own-map link (selector −1) is `parent`.
    fn own_list(parent: i16) -> Vec<u8> {
        let mut r = vec![0u8; PROP_LIST_SIZE as usize];
        put(&mut r, PARENT_INDEX, &parent.to_le_bytes());
        put(&mut r, INSTANCE, &(-1i16).to_le_bytes());
        r[LOD_LEVEL] = 2;
        r[SELECTOR] = 0xFF;
        r
    }

    #[test]
    fn an_entity_added_then_removed_gives_back_every_byte_it_found() {
        for orphan in [false, true] {
            let entities = [entity(0x100, 0, 3), entity(0x200, 5, -1)];
            let s = map_of(MAP, 0, &[PARENT], &entities);
            let mut work = s.clone();
            let at = super::super::add_entity(&mut work, 0, orphan).expect("added");
            assert!(work.virtual_section.len() > s.virtual_section.len());
            remove_entity(&mut work, at).expect("removed");
            assert_eq!(work, s, "orphan {orphan}");
        }
    }

    /// The map of an HD entity and an orphan whose record block ends in `pad` bytes that are no
    /// record, `filler` zero bytes in a block after it.
    fn padded(pad: usize, filler: usize) -> Rpf9Sections {
        let entities = [entity(0x100, 0, 3), entity(0x200, 5, -1)];
        let tail = vec![0xEE; pad];
        super::super::tests::map_shaped(MAP, 0, &[PARENT], &entities, &[], &tail, filler)
    }

    /// [`padded`] with no pad, its virtual section one whole 64 KiB piece, which an addition passes.
    fn a_whole_piece() -> Rpf9Sections {
        let short = 0x1_0000 - padded(0, 16).virtual_section.len();
        let s = padded(0, 16 + short);
        assert_eq!(s.virtual_section.len(), 0x1_0000);
        s
    }

    /// The slots the block map states.
    fn slots(s: &Rpf9Sections) -> usize {
        slots_stated(&s.virtual_section)
    }

    #[test]
    fn an_entity_added_then_removed_gives_back_every_byte_at_each_alignment_of_its_block() {
        let size = super::super::super::ENTITY_SIZE as usize;
        for pad in 0..16 {
            let s = padded(pad, 0);
            for orphan in [false, true] {
                let mut work = s.clone();
                let at = super::super::add_entity(&mut work, 0, orphan).expect("added");
                let (model, _) = map_data(&work).expect("a map");
                let edge = (2 * size + pad).next_multiple_of(16);
                assert_eq!(
                    record(&model, at).expect("a record").1,
                    edge,
                    "padded to 16"
                );
                assert_eq!(remove_entity(&mut work, at).expect("removed"), 0);
                assert_eq!(
                    work, s,
                    "a block {pad} bytes past its edge, orphan {orphan}"
                );
            }
        }
    }

    #[test]
    fn an_entity_another_was_added_after_goes_and_the_second_s_removal_gives_back_every_byte() {
        for pad in [0, 1, 8, 15] {
            let s = padded(pad, 0);
            let mut work = s.clone();
            let first = super::super::add_entity(&mut work, 0, false).expect("added");
            let second = super::super::add_entity(&mut work, 1, false).expect("added");
            let mut want = map(&work);
            want.entities.remove(first);
            assert_eq!(
                remove_entity(&mut work, first).expect("removed"),
                0,
                "its room comes back"
            );
            assert_eq!(map(&work), want);
            assert_eq!(map(&loose(&work)), want);
            assert_eq!(remove_entity(&mut work, second - 1).expect("removed"), 0);
            assert_eq!(work, s, "a block {pad} bytes past its edge");
        }
    }

    #[test]
    fn an_addition_that_takes_a_block_map_slot_gives_it_back_when_removed() {
        let s = a_whole_piece();
        assert_eq!(slots(&s), 1);
        for orphan in [false, true] {
            let mut work = s.clone();
            let at = super::super::add_entity(&mut work, 0, orphan).expect("added");
            assert_eq!(slots(&work), 2, "the section passed a whole piece");
            assert_eq!(remove_entity(&mut work, at).expect("removed"), 0);
            assert_eq!(work, s, "orphan {orphan}");
        }
    }

    #[test]
    fn a_removal_after_another_edit_or_before_bytes_it_cannot_move_still_goes_and_says_so() {
        // A second addition keeps the slot the first took in use: the first's removal moves the
        // second down, and the map reads as the edits leave it.
        let s = a_whole_piece();
        let mut work = s.clone();
        let first = super::super::add_entity(&mut work, 0, true).expect("added");
        super::super::add_entity(&mut work, 1, false).expect("added");
        let mut want = map(&work);
        want.entities.remove(first);
        assert_eq!(remove_entity(&mut work, first).expect("removed"), 0);
        assert_eq!(slots(&work), 2, "the second addition's slot stays");
        assert_eq!(map(&work), want);
        assert_eq!(map(&loose(&work)), want);
        assert_eq!(links_of(&loose(&work)), links_of(&work));

        // A record that bytes which are no record follow stays where it is, and the count says so.
        let s = padded(4, 0);
        let mut work = s.clone();
        let mut want = map(&s);
        want.entities.remove(0);
        let size = super::super::super::ENTITY_SIZE as usize;
        assert_eq!(remove_entity(&mut work, 0).expect("removed"), size);
        assert_eq!(map(&work), want);
        assert_eq!(map(&loose(&work)), want);
    }

    #[test]
    fn an_own_prop_list_link_follows_its_entity_and_its_list_through_an_add_and_a_removal() {
        // Two orphans and a LOD entity whose child is prop list 0; prop list 1 names prop list 0,
        // element 3 of the map's own index space.
        let entities = [
            entity(0x100, 5, -1),
            entity(0x200, 5, -1),
            lod_entity(0x300, 1),
        ];
        let lists = [own_list(2), own_list(3)];
        let s = super::super::tests::map_with_lists(MAP, 0, &[], &entities, &lists);
        let before = map(&s);
        let indices = |s: &Rpf9Sections| -> Vec<i16> {
            links_of(s)
                .prop_lists
                .iter()
                .map(|l| l.parent_index)
                .collect()
        };
        assert_eq!(indices(&s), [2, 3]);

        let mut removed = s.clone();
        remove_entity(&mut removed, 0).expect("removed");
        let after = map(&removed);
        assert_eq!(indices(&removed), [1, 2]);
        assert_eq!(
            after.entities[1].id, before.entities[2].id,
            "the same parent"
        );
        let named = links_of(&removed).prop_lists[1].target(2, 2, 0);
        assert_eq!(
            named,
            Some(LodTarget::PropList {
                list: 0,
                instance: None
            })
        );
        assert_eq!(indices(&loose(&removed)), [1, 2]);

        // A copy goes after the entities: the link into the lists moves past it, the one to an
        // entity stays, and the copy's removal gives the map back.
        let mut added = s.clone();
        let at = super::super::add_entity(&mut added, 0, true).expect("added");
        assert_eq!((at, indices(&added)), (3, vec![2, 4]));
        remove_entity(&mut added, at).expect("removed");
        assert_eq!(added, s);

        // The entity a prop list names is its parent, which a removal does not leave childless.
        let mut parent = s.clone();
        let err = remove_entity(&mut parent, 2)
            .expect_err("refused")
            .to_string();
        assert!(err.contains("parent of 1 elements"), "{err}");
        assert_eq!(parent, s);
    }
}

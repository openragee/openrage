//! Pointers a file aims at what a pointer elsewhere in the tree owns, on
//! invented owned records: a record a non-ancestor owns, an element of a
//! sibling run, an element of a run of pointers, and a string.

// A counted array of pointers is spelled `Vec<Box<T>>`: the box is the pointer.
#![allow(clippy::vec_box)]

use std::sync::Arc;

use or_io::constants::FIXED_VIRTUAL_BASE;
use or_io::decl::{self, Aligned, Doc, Owned, Raw, Record, Ref, View, WriteCtx};
use or_io::desc::{self, Pack, Value};

#[decl::record(size = 0x10)]
pub struct Rig {
    pub name: String,
    pub bones: u32,
    pub flags: u32,
}

#[decl::record(size = 0x10)]
pub struct Body {
    pub rig: Ref<Option<Box<Rig>>>,
    #[pad_after(4)]
    pub mass: f32,
}

/// Parts whose rig is the main body's, as a fragment's child drawables' skeleton is the common drawable's.
#[decl::record(size = 0x18)]
pub struct Wreck {
    pub main: Box<Body>,
    pub parts: Vec<Box<Body>>,
}

#[decl::record(size = 0x18)]
pub struct Curve {
    pub keys: Vec<u32>,
    pub hash: u32,
    pub blend: u32,
}

#[decl::record(size = 0x10)]
pub struct CurveEntry {
    #[pad_after(4)]
    pub hash: u32,
    pub item: Ref<Box<Curve>>,
}

/// A map whose entries point into the sibling run of curves, as an evolution list's is.
#[decl::record(size = 0x20)]
pub struct Evolutions {
    pub curves: Vec<Curve>,
    pub map: Vec<CurveEntry>,
}

#[decl::record(size = 0x08)]
pub struct Step {
    pub kind: u32,
    pub weight: f32,
}

/// Lists of steps that `all` owns, as a particle rule's behaviour lists are.
#[decl::record(size = 0x30)]
pub struct Rule {
    pub all: Vec<Box<Step>>,
    pub init: Vec<Ref<Box<Step>>>,
    pub draw: Vec<Ref<Box<Step>>>,
}

#[decl::record(size = 0x10)]
pub struct Rules {
    pub rules: Vec<Box<Rule>>,
}

#[decl::record(size = 0x10)]
pub struct Archetype {
    pub filename: Ref<String>,
    #[pad_after(4)]
    pub mass: f32,
}

/// A damaged archetype whose file name is the undamaged one's string.
#[decl::record(size = 0x10)]
pub struct Physics {
    pub archetype: Box<Archetype>,
    pub damaged: Option<Box<Archetype>>,
}

fn pack() -> Arc<Pack> {
    let roots: &[fn(&mut decl::Reach)] = &[
        decl::root::<Raw<Wreck>>,
        decl::root::<Raw<Evolutions>>,
        decl::root::<Raw<Rules>>,
        decl::root::<Raw<Physics>>,
        decl::root::<Raw<Stage>>,
    ];
    Arc::new(decl::describe("synthetic", "gen8", roots).expect("describes"))
}

/// A saved image: its bytes, its virtual size and where its root is.
struct Saved {
    bytes: Aligned,
    virtual_size: usize,
    root: usize,
}

impl Saved {
    fn image(&self) -> desc::Image<'_> {
        desc::Image::new(self.bytes.bytes(), self.virtual_size)
    }

    /// The eight bytes at `address`.
    fn word(&self, address: u64) -> u64 {
        let at = (address - FIXED_VIRTUAL_BASE) as usize;
        u64::from_le_bytes(self.bytes.bytes()[at..at + 8].try_into().unwrap())
    }
}

fn build(pack: &Arc<Pack>, tree: &Value) -> Result<Saved, String> {
    let built = or_io::write::build(pack, tree).map_err(|e| e.to_string())?;
    let virtual_size = built.virtual_data.len();
    let mut bytes = built.virtual_data;
    bytes.extend_from_slice(&built.physical_data);
    Ok(Saved {
        bytes: Aligned::from_bytes(&bytes),
        virtual_size,
        root: (built.root - FIXED_VIRTUAL_BASE) as usize,
    })
}

fn tree<T: Owned>(value: &T) -> Value {
    value
        .to_element(&WriteCtx::new(pack().plans().clone()))
        .unwrap()
}

fn save<T: Owned>(value: &T) -> Result<Saved, String> {
    let pack = pack();
    let tree = value
        .to_element(&WriteCtx::new(pack.plans().clone()))
        .map_err(|e| e.to_string())?;
    build(&pack, &tree)
}

fn open<T: Owned>(saved: &Saved) -> Result<T, String>
where
    Raw<T>: Record,
{
    let doc = Doc::<Raw<T>>::read(pack(), saved.image(), saved.root).map_err(|e| e.to_string())?;
    T::from_element(doc.value()).map_err(|e| e.to_string())
}

/// `saved` read as a tree and laid out again by the canonical writer.
fn tree_save<T: Owned>(saved: &Saved) -> Saved
where
    Raw<T>: Record,
{
    let doc = Doc::<Raw<T>>::read(pack(), saved.image(), saved.root).unwrap();
    build(&pack(), doc.value()).unwrap()
}

fn kids(tree: &mut Value) -> &mut desc::Record {
    match tree {
        Value::Struct(record) => record,
        other => panic!("a struct, not {other:?}"),
    }
}

/// What the live pointer `v` points at.
fn target(v: &mut Value) -> &mut Value {
    match v {
        Value::Ptr {
            target: Some(t), ..
        } => t,
        other => panic!("a live pointer, not {other:?}"),
    }
}

/// The elements of the run the live pointer `v` points at.
fn elements(v: &mut Value) -> &mut Vec<Value> {
    match target(v) {
        Value::Array { elements, .. } => elements,
        other => panic!("an array, not {other:?}"),
    }
}

/// The source the pointer `v` owns its target under, set to `address`.
fn own_at(v: &mut Value, address: u64) {
    match v {
        Value::Ptr {
            source,
            target: Some(_),
        } => *source = address,
        other => panic!("a live pointer, not {other:?}"),
    }
}

fn child(record: &mut Value, at: usize) -> &mut Value {
    kids(record).child_at_mut(at).unwrap()
}

/// `value` saved, opened and saved again: equal to itself, and the second save byte-identical.
fn round_trip<T: Owned + PartialEq + std::fmt::Debug>(value: &T) -> Saved
where
    Raw<T>: Record,
{
    let first = save(value).unwrap();
    let again: T = open(&first).unwrap();
    assert_eq!(&again, value);
    let second = save(&again).unwrap();
    assert_eq!(second.bytes.bytes(), first.bytes.bytes(), "a fixed point");
    first
}

/// `file` opened owned saves as its tree saves, and is a fixed point of its own save.
fn saves_as_tree<T: Owned + PartialEq + std::fmt::Debug>(file: &Saved) -> (T, Saved)
where
    Raw<T>: Record,
{
    let value: T = open(file).unwrap();
    assert_eq!(
        save(&value).unwrap().bytes.bytes(),
        tree_save::<T>(file).bytes.bytes(),
        "the owned save is the tree's"
    );
    let saved = round_trip(&value);
    (value, saved)
}

fn to(path: &str) -> Ref<Box<Step>> {
    Ref::To(path.into())
}

const SHARED: u64 = 0x5000_1000;

fn rig() -> Option<Box<Rig>> {
    Some(Box::new(Rig {
        name: "rig".into(),
        bones: 3,
        flags: 1,
        ..Default::default()
    }))
}

fn step(kind: u32) -> Box<Step> {
    Box::new(Step {
        kind,
        weight: kind as f32 / 2.0,
        ..Default::default()
    })
}

/// Two rules alike, each listing its own steps again in `init` and `draw`.
fn rules_file() -> Saved {
    let rule = || {
        Box::new(Rule {
            all: vec![step(7), step(8), step(9)],
            init: vec![Ref::Own(step(7)), Ref::Own(step(9))],
            draw: vec![Ref::Own(step(8))],
            ..Default::default()
        })
    };
    let rules = Rules {
        rules: vec![rule(), rule()],
        ..Default::default()
    };
    let mut t = tree(&rules);
    let rules = child(&mut t, std::mem::offset_of!(Raw<Rules>, rules));
    for (r, rule) in elements(rules).iter_mut().enumerate() {
        let rule = target(rule);
        let at = |k: usize| SHARED + (r * 0x100 + k * 0x10) as u64;
        for (k, s) in elements(child(rule, std::mem::offset_of!(Raw<Rule>, all)))
            .iter_mut()
            .enumerate()
        {
            own_at(s, at(k));
        }
        let init = elements(child(rule, std::mem::offset_of!(Raw<Rule>, init)));
        init[0] = Value::Alias(at(0));
        init[1] = Value::Alias(at(2));
        elements(child(rule, std::mem::offset_of!(Raw<Rule>, draw)))[0] = Value::Alias(at(1));
    }
    build(&pack(), &t).unwrap()
}

/// Per saved rule, where each of its `all`, `init` and `draw` pointers points.
fn rule_pointers(saved: &Saved) -> Vec<[Vec<u64>; 3]> {
    let words = |a: or_io::decl::Array<or_io::decl::Ptr<Raw<Step>>>| {
        (0..a.count() as u64)
            .map(|i| saved.word(a.raw() + 8 * i))
            .collect::<Vec<_>>()
    };
    let rs = {
        View::<Raw<Rules>>::at_offset(saved.image(), saved.root)
            .unwrap()
            .rules
    };
    (0..rs.count() as u64)
        .map(|i| {
            let r =
                View::<Raw<Rule>>::at_address(saved.image(), saved.word(rs.raw() + 8 * i)).unwrap();
            [words(r.all), words(r.init), words(r.draw)]
        })
        .collect()
}

#[test]
fn a_reference_to_a_removed_run_element_is_refused_and_later_ones_follow_theirs() {
    let (rules, _) = saves_as_tree::<Rules>(&rules_file());

    let mut removed = rules.clone();
    removed.rules[1].all.remove(1);
    removed.rules[1].all.push(step(10));
    let Err(why) = save(&removed) else {
        panic!("a reference to a removed element is refused")
    };
    assert!(why.contains("rules[1].all[1]"), "{why}");

    let mut edited = rules.clone();
    edited.rules[1].all.remove(0);
    edited.rules[1].init.remove(0);
    let saved = save(&edited).unwrap();
    let [all, init, draw] = &rule_pointers(&saved)[1];
    assert_eq!(
        (init, draw),
        (&vec![all[1]], &vec![all[0]]),
        "each reference follows its step"
    );
    let reopened: Rules = open(&saved).unwrap();
    assert_eq!(reopened.rules[1].init, [to("rules[1].all[1]")]);
    assert_eq!(reopened.rules[1].draw, [to("rules[1].all[0]")]);

    let mut fewer = rules;
    fewer.rules.remove(0);
    let saved = save(&fewer).unwrap();
    let [all, init, draw] = &rule_pointers(&saved)[0];
    assert_eq!(
        (init, draw),
        (&vec![all[0], all[2]], &vec![all[1]]),
        "references follow their rule"
    );
}

/// The `all` run of saved rule `r`: its count and capacity.
fn all_header(saved: &Saved, r: usize) -> (usize, usize) {
    let rs = {
        View::<Raw<Rules>>::at_offset(saved.image(), saved.root)
            .unwrap()
            .rules
    };
    let rule =
        View::<Raw<Rule>>::at_address(saved.image(), saved.word(rs.raw() + 8 * r as u64)).unwrap();
    let all = { rule.all };
    (all.count(), all.capacity())
}

#[test]
fn an_aliased_counted_array_states_its_owners_count_and_capacity() {
    let rules = Rules {
        rules: (0..2)
            .map(|_| {
                Box::new(Rule {
                    all: vec![step(1), step(2), step(3)],
                    ..Default::default()
                })
            })
            .collect(),
        ..Default::default()
    };
    // The alias comes after its owner, then before it.
    for (owner, alias) in [(0, 1), (1, 0)] {
        let mut t = tree(&rules);
        let list = elements(child(&mut t, std::mem::offset_of!(Raw<Rules>, rules)));
        let all = std::mem::offset_of!(Raw<Rule>, all);
        let run = child(target(&mut list[owner]), all);
        own_at(run, SHARED);
        match target(run) {
            Value::Array { capacity, .. } => *capacity = Some(5),
            other => panic!("an array, not {other:?}"),
        }
        *child(target(&mut list[alias]), all) = Value::Alias(SHARED);
        let saved = build(&pack(), &t).unwrap();
        assert_eq!(all_header(&saved, owner), (3, 5));
        assert_eq!(
            all_header(&saved, alias),
            (3, 5),
            "the alias states its owner's"
        );
    }
}

#[decl::record(size = 0x10)]
pub struct Shelf {
    pub steps: Vec<Box<Step>>,
}

/// Steps `all` and `shelf` own, which `lead` and `spare` read by value and `pick` and `spot` name; an owner comes before its copy, so a read makes it the owner.
#[decl::record(size = 0x38)]
pub struct Stage {
    pub all: Vec<Box<Step>>,
    pub lead: Option<Box<Step>>,
    pub pick: Ref<Option<Box<Step>>>,
    pub shelf: Option<Box<Shelf>>,
    pub spare: Option<Box<Shelf>>,
    pub spot: Ref<Option<Box<Step>>>,
}

fn shelf() -> Option<Box<Shelf>> {
    Some(Box::new(Shelf {
        steps: vec![step(4), step(5), step(6)],
        ..Default::default()
    }))
}

/// A stage whose `lead` and `pick` point at `all[1]`, whose `spare` is its `shelf`, and whose `spot` points at the shelf's second step.
fn stage_file() -> Saved {
    let stage = Stage {
        all: vec![step(7), step(8), step(9)],
        lead: Some(step(8)),
        pick: Ref::Own(Some(step(8))),
        shelf: shelf(),
        spare: shelf(),
        spot: Ref::Own(Some(step(5))),
        ..Default::default()
    };
    let mut t = tree(&stage);
    let at = |k: usize| SHARED + 0x10 * k as u64;
    let all = child(&mut t, std::mem::offset_of!(Raw<Stage>, all));
    for (k, s) in elements(all).iter_mut().enumerate() {
        own_at(s, at(k));
    }
    let shelf = child(&mut t, std::mem::offset_of!(Raw<Stage>, shelf));
    own_at(shelf, at(0x10));
    let steps = child(target(shelf), std::mem::offset_of!(Raw<Shelf>, steps));
    for (k, s) in elements(steps).iter_mut().enumerate() {
        own_at(s, at(0x20 + k));
    }
    for (field, address) in [
        (std::mem::offset_of!(Raw<Stage>, lead), at(1)),
        (std::mem::offset_of!(Raw<Stage>, pick), at(1)),
        (std::mem::offset_of!(Raw<Stage>, spare), at(0x10)),
        (std::mem::offset_of!(Raw<Stage>, spot), at(0x21)),
    ] {
        *child(&mut t, field) = Value::Alias(address);
    }
    build(&pack(), &t).unwrap()
}

#[test]
fn a_reference_to_a_removed_owner_is_refused_rather_than_moved_onto_its_copy() {
    let (stage, _) = saves_as_tree::<Stage>(&stage_file());
    assert_eq!((&stage.lead, &stage.spare), (&Some(step(8)), &shelf()));
    assert_eq!(stage.pick, Ref::To("all[1]".into()));
    assert_eq!(stage.spot, Ref::To("shelf.steps[1]".into()));

    let mut removed = stage.clone();
    removed.all.remove(1);
    let Err(why) = save(&removed) else {
        panic!("a reference to an owner a copy survives is refused")
    };
    assert!(why.contains("all[1]"), "{why}");

    let mut removed = stage;
    removed.shelf.as_mut().unwrap().steps.remove(1);
    let Err(why) = save(&removed) else {
        panic!("a reference to an owner a copy of its record survives is refused")
    };
    assert!(why.contains("shelf.steps[1]"), "{why}");
}

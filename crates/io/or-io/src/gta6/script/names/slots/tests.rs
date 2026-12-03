use super::*;
use crate::gta6::script::ir::Kind;
use crate::gta6::script::program::TypeRow;
use crate::gta6::script::project::{index, types};
use crate::gta6::script::Pass;

/// The runtime's root type, as a program's type ids state a builtin.
const OBJECT: u32 = 0x8000_0000;

fn f(at: u32) -> SlotRow {
    SlotRow::Function {
        import: 0,
        at,
        unboxes: false,
    }
}

fn runtime(ty: u32, method: u32) -> SlotRow {
    SlotRow::Builtin {
        ty,
        method,
        unboxes: false,
    }
}

/// A type of invented hash, base and table; `interfaces` holds each with the slot it starts at.
fn ty(name: u64, base: Option<u32>, vtable: Vec<SlotRow>, interfaces: &[(u32, u32)]) -> TypeRow {
    let mut listed: Vec<(u32, u32)> = base.into_iter().map(|b| (b, 0)).collect();
    listed.extend_from_slice(interfaces);
    TypeRow {
        name,
        base,
        interfaces: listed.iter().map(|(id, _)| *id).collect(),
        first_slots: listed.iter().map(|(_, first)| *first).collect(),
        vtable,
        ..TypeRow::default()
    }
}

fn program(rows: Vec<TypeRow>) -> (Program, Project) {
    let program = Program {
        program: 0x00C0_FFEE,
        types: rows,
        ..Program::default()
    };
    let mut part = Project::default();
    types::of_program(&mut part, &program);
    (program, index::merge(vec![part]))
}

const A: u64 = 0x0A00_0000_0000_0001;
const B: u64 = 0x0B00_0000_0000_0002;
const C: u64 = 0x0C00_0000_0000_0003;
const I: u64 = 0x0100_0000_0000_0004;
const D: u64 = 0x0D00_0000_0000_0005;

#[test]
fn a_name_one_place_of_a_line_has_names_its_every_place() {
    // B derives from A and overrides slot 1; C derives from B and adds slot 3.
    let (p, project) = program(vec![
        ty(A, Some(OBJECT), vec![f(0x10), f(0x20)], &[]),
        ty(B, Some(0), vec![f(0x10), f(0x30), f(0x40)], &[]),
        ty(C, Some(1), vec![f(0x10), f(0x30), f(0x40), f(0x50)], &[]),
    ]);
    let mut names = Names::default();
    names.methods.insert((TypeKey(C), 1), "Tick".to_owned());
    let derived = derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(
        names.method(TypeKey(A), 1),
        Some("Tick"),
        "up to the declaring type"
    );
    assert_eq!(names.method(TypeKey(B), 1), Some("Tick"));
    assert_eq!(
        names.method(TypeKey(A), 0),
        None,
        "another slot of the line"
    );
    assert_eq!(names.method(TypeKey(C), 3), None);
    assert_eq!(derived.named, 2);
    assert_eq!(derived.refused, 0);
}

#[test]
fn a_slot_two_names_meet_in_names_nothing_more() {
    let (p, project) = program(vec![
        ty(A, Some(OBJECT), vec![f(0x10)], &[]),
        ty(B, Some(0), vec![f(0x20)], &[]),
        ty(C, Some(0), vec![f(0x30)], &[]),
    ]);
    let mut names = Names::default();
    names.methods.insert((TypeKey(B), 0), "Open".to_owned());
    names.methods.insert((TypeKey(C), 0), "Close".to_owned());
    let derived = derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(TypeKey(A), 0), None);
    assert_eq!(
        derived,
        Derived {
            refused: 1,
            ..Derived::default()
        }
    );
}

#[test]
fn an_interface_slot_and_the_slot_a_type_fills_it_with_are_one() {
    // D implements I from its slot 2 and holds a slot of its own past I's two; an interface's
    // table holds its slots, each empty.
    let (p, project) = program(vec![
        ty(I, None, vec![SlotRow::Empty; 2], &[]),
        ty(
            D,
            Some(OBJECT),
            vec![f(0x10), f(0x20), f(0x30), f(0x40), f(0x45)],
            &[(0, 2)],
        ),
        ty(A, Some(OBJECT), vec![f(0x50), f(0x60)], &[(0, 0)]),
    ]);
    let mut names = Names::default();
    names.methods.insert((TypeKey(I), 1), "Reset".to_owned());
    derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(TypeKey(D), 3), Some("Reset"));
    assert_eq!(names.method(TypeKey(A), 1), Some("Reset"));
    assert_eq!(
        names.method(TypeKey(D), 1),
        None,
        "below the interface's first slot"
    );
    assert_eq!(names.method(TypeKey(A), 0), None);
    names.methods.insert((TypeKey(I), 0), "Open".to_owned());
    derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(TypeKey(D), 2), Some("Open"));
    assert_eq!(
        names.method(TypeKey(D), 4),
        None,
        "past the interface's slots"
    );
}

#[test]
fn a_runtime_method_a_vtable_holds_names_its_slot_on_the_runtime_type() {
    let (p, project) = program(vec![
        ty(A, Some(OBJECT), vec![runtime(0, 7), f(0x20), f(0x30)], &[]),
        ty(B, Some(OBJECT), vec![f(0x40), runtime(0, 9)], &[]),
    ]);
    let mut names = Names::default();
    names
        .builtins
        .insert((0, 7), "System.Object.Describe".to_owned());
    let derived = derive(&mut names, [&p], &project, &Options::default());
    let object = TypeKey(u64::from(OBJECT));
    assert_eq!(names.method(object, 0), Some("Describe"));
    assert_eq!(
        names.method(TypeKey(B), 0),
        Some("Describe"),
        "where B overrides it"
    );
    assert_eq!(
        names.method(object, 1),
        None,
        "a runtime method no list names"
    );
    assert_eq!(
        names.method(TypeKey(A), 2),
        None,
        "past the runtime type's slots"
    );
    // A's slot 0, which holds the method, the runtime type's, and B's, which overrides it.
    assert_eq!(derived.runtime, 3, "{derived:?}");
    assert_eq!(derived.named, 3, "{derived:?}");
}

#[test]
fn every_instance_of_a_generic_type_shares_its_slots() {
    let mut x = ty(B, Some(OBJECT), vec![f(0x10), f(0x20)], &[]);
    x.generic = Some((0, vec![OBJECT]));
    let mut y = ty(C, Some(OBJECT), vec![f(0x30), f(0x40)], &[]);
    y.generic = Some((0, vec![OBJECT | 11]));
    let g = ty(A, Some(OBJECT), vec![SlotRow::Empty, SlotRow::Empty], &[]);
    let (p, project) = program(vec![g, x, y]);
    let mut names = Names::default();
    names.methods.insert((TypeKey(B), 1), "Add".to_owned());
    derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(TypeKey(C), 1), Some("Add"));
    assert_eq!(names.method(TypeKey(A), 1), Some("Add"));
}

/// The signature of a function of `cells` parameter cells, the receiver among them, that returns `returns` cells of `result`.
fn signed(project: &mut Project, at: u32, cells: u32, returns: u32, result: Kind) {
    use crate::gta6::script::ir::FunctionKey;
    use crate::gta6::script::project::{Param, Signature};
    let params = (0..cells)
        .map(|_| Param {
            kind: Kind::Unknown,
            cells: 1,
        })
        .collect();
    let signature = Signature {
        params,
        returns,
        result,
    };
    project
        .signatures
        .insert(FunctionKey::new(0x00C0_FFEE, at), signature);
}

/// The runtime's name of the dictionary interface the tests make, of an invented argument.
const DICTIONARY: &str = "System.Collections.Generic.IDictionary`2<Demo, Demo>";

/// The key of that interface: the hash of its name, as a list's row proves it.
fn dictionary_key() -> TypeKey {
    TypeKey(crate::gta6::hash::literal_hash64(DICTIONARY.as_bytes()))
}

/// A dictionary interface of `argument`, named by a list's row, and a type that fills its eight slots from its slot 1.
fn dictionary(argument: u32) -> (Program, Project, Names) {
    let mut interface = ty(dictionary_key().0, None, vec![SlotRow::Empty; 8], &[]);
    interface.generic = Some((2, vec![argument, argument]));
    let filled = (0..9).map(|n| f(0x10 * (n + 1))).collect();
    let rows = vec![
        interface,
        ty(D, Some(OBJECT), filled, &[(0, 1)]),
        ty(A, None, vec![], &[]),
        ty(B, Some(0x8000_0001), vec![], &[]),
        // An array type the runtime fills the interface's slots of: no shape of a function.
        ty(
            C,
            Some(OBJECT),
            (0..8).map(|n| runtime(20, n)).collect(),
            &[(0, 0)],
        ),
    ];
    let (p, mut project) = program(rows);
    // Slot n of the interface is the function at 0x10 * (n + 2): as Mono orders the members.
    let shapes = [
        (2, 1),
        (3, 0),
        (1, 1),
        (1, 1),
        (3, 0),
        (2, 1),
        (2, 1),
        (3, 1),
    ];
    for (n, (cells, returns)) in (0u32..).zip(shapes) {
        signed(&mut project, 0x10 * (n + 2), cells, returns, Kind::Unknown);
    }
    let mut names = Names::default();
    let folded = crate::hash::literal_string_hash(DICTIONARY.to_ascii_lowercase().as_bytes());
    let row = format!(
        "0x{:016X}\t0x{folded:08X}\t{DICTIONARY}\n",
        dictionary_key().0
    );
    names
        .read_list("demo", &row)
        .expect("the row proves itself");
    names
        .types
        .insert(u64::from(OBJECT), "System.Object".to_owned());
    (p, project, names)
}

#[test]
fn a_slot_of_a_standard_interface_takes_the_one_member_whose_shape_fits_it() {
    let (p, project, mut names) = dictionary(OBJECT);
    let derived = derive(&mut names, [&p], &project, &Options::default());
    let i = dictionary_key();
    assert_eq!(names.method(i, 7), Some("TryGetValue"));
    assert_eq!(
        names.method(TypeKey(D), 8),
        Some("TryGetValue"),
        "the type that fills it"
    );
    assert_eq!(
        names.method(TypeKey(A), 7),
        Some("TryGetValue"),
        "the generic type itself"
    );
    for slot in 0..7 {
        assert_eq!(names.method(i, slot), None, "slot {slot} has a twin shape");
    }
    assert!(derived.standard >= 3, "{derived:?}");
}

#[test]
fn an_argument_of_more_cells_than_one_leaves_the_shapes_uncounted() {
    // The interface's arguments are the type at id 3: a value of 16 bytes.
    let (mut p, _, mut names) = dictionary(3);
    p.types[3].byte_size = 16;
    p.types[3].flags = 0x04;
    let mut part = Project::default();
    types::of_program(&mut part, &p);
    let mut project = index::merge(vec![part]);
    for (n, (cells, returns)) in (0u32..).zip([
        (2, 1),
        (3, 0),
        (1, 1),
        (1, 1),
        (3, 0),
        (2, 1),
        (2, 1),
        (3, 1),
    ]) {
        signed(&mut project, 0x10 * (n + 2), cells, returns, Kind::Unknown);
    }
    derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(dictionary_key(), 7), None);
}

#[test]
fn of_members_of_one_shape_the_one_every_result_kind_can_be_is_the_slot() {
    let (p, mut project, mut names) = dictionary(OBJECT);
    // The results' kinds: an object for the item, the two collections by their types' names, a
    // truth for the two tests of a key.
    let keys = "type_0000000000000A0A";
    let values = "type_0000000000000B0B";
    let results = [
        (0, Kind::Pointer),
        (2, Kind::Object(keys.to_owned())),
        (3, Kind::Object(values.to_owned())),
        (5, Kind::Bool),
        (6, Kind::Bool),
    ];
    let shapes = [
        (2, 1),
        (3, 0),
        (1, 1),
        (1, 1),
        (3, 0),
        (2, 1),
        (2, 1),
        (3, 1),
    ];
    for (slot, result) in results {
        let (cells, returns) = shapes[slot as usize];
        signed(&mut project, 0x10 * (slot + 2), cells, returns, result);
    }
    let collection = |end: &str| format!("System.Collections.Generic.Dictionary<Demo, Demo>.{end}");
    names.types.insert(0xA0A, collection("KeyCollection"));
    names.types.insert(0xB0B, collection("ValueCollection"));
    derive(&mut names, [&p], &project, &Options::default());
    let i = dictionary_key();
    assert_eq!(
        names.method(i, 0),
        Some("get_Item"),
        "an object, and no truth"
    );
    assert_eq!(names.method(i, 2), Some("get_Keys"));
    assert_eq!(names.method(i, 3), Some("get_Values"));
    // ContainsKey and Remove are both truths, and set_Item and Add return nothing: no kind tells
    // them apart, and the order names them once half the slots are named.
    let order = Some(&Grade::Order);
    assert_eq!(names.method(i, 5), Some("ContainsKey"));
    assert_eq!(names.slots.places.get(&(i, 5)), order);
    assert_eq!(names.slots.places.get(&(i, 6)), order);
    assert_eq!(names.method(i, 1), Some("set_Item"));
    assert_eq!(names.slots.places.get(&(i, 1)), order);
}

#[test]
fn a_pick_by_the_kind_of_a_result_names_only_a_line_nothing_else_names() {
    let (p, mut project, mut names) = dictionary(OBJECT);
    signed(&mut project, 0x20, 2, 1, Kind::Pointer);
    // A list names the slot D fills the interface's first slot with otherwise.
    names.methods.insert((TypeKey(D), 1), "Fetch".to_owned());
    let derived = derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(dictionary_key(), 0), Some("Fetch"));
    assert_eq!(derived.refused, 0, "{derived:?}");
}

#[test]
fn instances_of_one_generic_type_of_two_layouts_share_no_slot() {
    // I has two slots; X fills it from slot 1, Y from slot 2, Y's slot 1 being its own method.
    let mut x = ty(B, Some(OBJECT), vec![f(0x10), f(0x20), f(0x30)], &[(0, 1)]);
    x.generic = Some((3, vec![OBJECT]));
    let mut y = ty(
        C,
        Some(OBJECT),
        vec![f(0x40), f(0x50), f(0x60), f(0x70)],
        &[(0, 2)],
    );
    y.generic = Some((3, vec![OBJECT | 11]));
    let i = ty(I, None, vec![SlotRow::Empty; 2], &[]);
    let g = ty(A, Some(OBJECT), vec![], &[]);
    let (p, project) = program(vec![i, x, y, g]);
    let mut names = Names::default();
    names.methods.insert((TypeKey(I), 0), "Open".to_owned());
    let derived = derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(TypeKey(B), 1), Some("Open"));
    assert_eq!(names.method(TypeKey(C), 2), Some("Open"));
    assert_eq!(names.method(TypeKey(C), 1), None, "Y's own method");
    assert_eq!(names.method(TypeKey(B), 2), None, "I's other slot");
    assert_eq!(derived.apart, 2, "{derived:?}");
    assert_eq!(derived.crossed, 0, "{derived:?}");
}

#[test]
fn instances_of_one_layout_share_their_slots_and_the_generic_type_of_another_none() {
    // X and Z are laid out alike; the generic type states a table of another length.
    let mut x = ty(B, Some(OBJECT), vec![f(0x10), f(0x20)], &[]);
    x.generic = Some((2, vec![OBJECT]));
    let mut z = ty(C, Some(OBJECT), vec![f(0x30), f(0x40)], &[]);
    z.generic = Some((2, vec![OBJECT | 11]));
    let g = ty(A, Some(OBJECT), vec![SlotRow::Empty; 3], &[]);
    let (p, project) = program(vec![x, z, g]);
    let mut names = Names::default();
    names.methods.insert((TypeKey(B), 1), "Add".to_owned());
    let derived = derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(TypeKey(C), 1), Some("Add"));
    assert_eq!(
        names.method(TypeKey(A), 1),
        None,
        "the generic type's own layout"
    );
    assert_eq!(derived.apart, 1);
}

#[test]
fn a_line_that_holds_two_slots_of_one_type_names_none_of_its_slots() {
    // T implements I again past its base's slots, where B fills it at slot 1: T's slots 1 and 2
    // are then one line, which no vtable makes one method.
    let rows = vec![
        ty(I, None, vec![SlotRow::Empty], &[]),
        ty(B, Some(OBJECT), vec![f(0x10), f(0x20)], &[(0, 1)]),
        ty(C, Some(1), vec![f(0x10), f(0x20), f(0x30)], &[(0, 2)]),
    ];
    let (p, project) = program(rows);
    let mut names = Names::default();
    names.methods.insert((TypeKey(I), 0), "Open".to_owned());
    let derived = derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(TypeKey(B), 1), None);
    assert_eq!(names.method(TypeKey(C), 2), None);
    assert_eq!(derived.crossed, 1, "{derived:?}");
    assert_eq!(derived.named, 0, "{derived:?}");
}

#[test]
fn slot_names_off_names_nothing_and_slot_likely_off_names_by_shape_nothing() {
    let (p, project, names) = dictionary(OBJECT);
    let mut off = names.clone();
    let none = Options::default().without(Pass::SlotNames);
    assert_eq!(derive(&mut off, [&p], &project, &none), Derived::default());
    assert_eq!(off.method(dictionary_key(), 7), None);
    let mut stated = names.clone();
    let no_shapes = Options::default().without(Pass::SlotLikely);
    let derived = derive(&mut stated, [&p], &project, &no_shapes);
    assert_eq!(stated.method(dictionary_key(), 7), None);
    assert_eq!(derived.standard, 0, "{derived:?}");
    // The runtime's methods the array type's slots hold are named by no builtins list here.
    let mut all = names;
    let derived = derive(&mut all, [&p], &project, &Options::default());
    assert_eq!(all.method(dictionary_key(), 7), Some("TryGetValue"));
    assert!(derived.standard > 0);
}

#[test]
fn a_programs_header_counts_the_slots_of_the_types_it_states_and_says_what_shape_named() {
    let (p, project, mut names) = dictionary(OBJECT);
    let other = Program {
        program: 0x0BAD_F00D,
        ..Program::default()
    };
    let derived = derive(&mut names, [&p, &other], &project, &Options::default());
    assert_eq!(names.slots.all, derived);
    let mine = names.slots.of(p.program);
    assert_eq!(
        mine.named, derived.named,
        "every place named is of a type it states"
    );
    assert_eq!(names.slots.of(other.program), Derived::default());
    let said = mine.said();
    assert!(
        said.contains("likely readings, off with --no slot-likely"),
        "{said}"
    );
}

#[test]
fn a_runtime_type_argument_counts_as_one_cell_only_where_a_list_names_it_as_one() {
    // The dictionary of a runtime type no list names: its shapes say nothing.
    let unnamed = OBJECT | 21;
    let (p, project, mut names) = dictionary(unnamed);
    derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(dictionary_key(), 7), None);
    let (p, project, mut names) = dictionary(unnamed);
    names
        .types
        .insert(u64::from(unnamed), "System.Int32".to_owned());
    derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(dictionary_key(), 7), Some("TryGetValue"));
}

#[test]
fn an_item_of_a_runtime_truth_is_no_object_where_a_list_names_the_truth() {
    let truth = OBJECT | 17;
    let item = |listed: bool| {
        let (p, mut project, mut names) = dictionary(truth);
        names
            .types
            .insert(u64::from(truth), "System.Boolean".to_owned());
        if !listed {
            names
                .types
                .insert(u64::from(truth), "System.Double".to_owned());
        }
        // Slot 0 returns an object: no truth's item, where the item is a truth.
        signed(&mut project, 0x20, 2, 1, Kind::Pointer);
        derive(&mut names, [&p], &project, &Options::default());
        names.method(dictionary_key(), 0).map(str::to_owned)
    };
    assert_eq!(item(true), None);
    assert_eq!(item(false).as_deref(), Some("get_Item"));
}

#[test]
fn a_runtime_interface_a_list_names_holds_as_many_slots_as_it_has_members() {
    // T fills the runtime's enumerator from its slot 1: three slots, as the interface has members.
    let enumerator = OBJECT | 84;
    let rows = vec![ty(
        D,
        Some(OBJECT),
        (0..5).map(|n| f(0x10 * (n + 1))).collect(),
        &[(enumerator, 1)],
    )];
    let (p, mut project) = program(rows);
    // The function in T's slot 2 takes the receiver alone and returns nothing.
    signed(&mut project, 0x30, 1, 0, Kind::Unknown);
    let key = TypeKey(u64::from(enumerator));
    let named = |listed: bool| {
        let mut names = Names::default();
        if listed {
            let name = "System.Collections.IEnumerator".to_owned();
            names.types.insert(key.0, name);
        }
        names.methods.insert((key, 0), "MoveNext".to_owned());
        derive(&mut names, [&p], &project, &Options::default());
        let at = |slot| names.method(TypeKey(D), slot).map(str::to_owned);
        (at(1), at(2), at(4))
    };
    let (moves, resets, past) = named(true);
    assert_eq!(moves.as_deref(), Some("MoveNext"));
    assert_eq!(
        resets.as_deref(),
        Some("Reset"),
        "the one member of its shape"
    );
    assert_eq!(past, None, "past the interface's three slots");
    assert_eq!(
        named(false),
        (None, None, None),
        "no list names the interface"
    );
}

#[test]
fn the_table_of_slots_reads_back_as_a_names_list_with_each_name_graded() {
    let (p, project, mut names) = dictionary(OBJECT);
    names.methods.insert((TypeKey(D), 0), "Open".to_owned());
    derive(&mut names, [&p], &project, &Options::default());
    let table = table(&names);
    let i = dictionary_key().0;
    assert!(table.starts_with(TABLE_HEAD), "{table}");
    assert!(
        table.contains(&format!("0x{i:016X}\t7\tTryGetValue\tshape\n")),
        "{table}"
    );
    let d = format!("0x{:016X}\t0\tOpen\tstated\n", D);
    assert!(table.contains(&d), "{table}");
    let mut read = Names::default();
    read.read_list("slots", &table)
        .expect("the table is a names list");
    assert_eq!(read.methods, names.methods);
    // Read back, each name keeps its grade: written again, the table is the same.
    assert_eq!(super::table(&read), table);
    // ⚠ A name read by shape stays a likely reading: off where no likely slot name is written, and every derived one where no slot name is derived.
    let exact = Options::default().profiled(crate::gta6::script::Profile::Exact);
    let mut settled = read.clone();
    settled.settled(&exact);
    assert_eq!(settled.method(dictionary_key(), 7), None);
    assert_eq!(settled.method(TypeKey(D), 0), Some("Open"));
    let mut none = read.clone();
    none.settled(&Options::default().without(Pass::SlotNames));
    assert!(none.slots.places.is_empty());
    assert!(none
        .methods
        .keys()
        .all(|place| !names.slots.places.contains_key(place)));
    let mut kept = read.clone();
    kept.settled(&Options::default());
    assert_eq!(kept.methods, names.methods);
    // Another table's words in that column are no grade: its names are a list's.
    let mut other = Names::default();
    let row = format!("{TABLE_HEAD}\n0x{:016X}\t3\tDispose\tthe one member\n", D);
    other.read_list("other", &row).expect("a names list");
    assert_eq!(other.method(TypeKey(D), 3), Some("Dispose"));
    assert!(other.slots.places.is_empty());
}

/// A second interface of two slots, beside `I` of one.
const E: u64 = 0x0E00_0000_0000_0006;

/// `I` of one slot and `E` of two at ids 0 and 1, with `others` after them.
fn twins(others: Vec<TypeRow>) -> (Program, Project) {
    let mut rows = vec![
        ty(I, None, vec![SlotRow::Empty], &[]),
        ty(E, None, vec![SlotRow::Empty; 2], &[]),
    ];
    rows.extend(others);
    program(rows)
}

#[test]
fn a_slot_takes_the_name_of_the_slot_of_its_type_that_holds_the_same_function() {
    // D fills I's slot and E's first with one function; C fills E alone.
    let d = ty(
        D,
        Some(OBJECT),
        vec![f(0x10), f(0x20), f(0x20), f(0x30)],
        &[(0, 1), (1, 2)],
    );
    let c = ty(C, Some(OBJECT), vec![f(0x40), f(0x50)], &[(1, 0)]);
    let (p, project) = twins(vec![d, c]);
    let mut names = Names::default();
    names.methods.insert((TypeKey(I), 0), "Count".to_owned());
    let derived = derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(TypeKey(E), 0), Some("Count"));
    assert_eq!(names.method(TypeKey(C), 0), Some("Count"), "down E's line");
    assert_eq!(names.method(TypeKey(E), 1), None);
    assert_eq!(derived.shared, 3, "{derived:?}");
    assert_eq!(
        names.slots.places.get(&(TypeKey(C), 0)),
        Some(&Grade::Function)
    );
    let mut off = Names::default();
    off.methods.insert((TypeKey(I), 0), "Count".to_owned());
    let likely = Options::default().without(Pass::SlotLikely);
    derive(&mut off, [&p], &project, &likely);
    assert_eq!(
        off.method(TypeKey(E), 0),
        None,
        "a likely reading, off with its pass"
    );
}

#[test]
fn a_shared_function_names_no_line_two_slots_of_one_interface_would_share() {
    let d = ty(
        D,
        Some(OBJECT),
        vec![f(0x10), f(0x20), f(0x20), f(0x30)],
        &[(0, 1), (1, 2)],
    );
    // B fills I's slot and E's second with one function: E's two slots would both be Count.
    let b = ty(
        B,
        Some(OBJECT),
        vec![f(0x60), f(0x70), f(0x60)],
        &[(0, 0), (1, 1)],
    );
    let (p, project) = twins(vec![d, b]);
    let mut names = Names::default();
    names.methods.insert((TypeKey(I), 0), "Count".to_owned());
    derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(TypeKey(E), 0), None);
    assert_eq!(names.method(TypeKey(E), 1), None);
}

#[test]
fn a_shared_function_names_no_line_two_names_reach() {
    // A fills E's first slot with the function its own named slot holds, under another name.
    let d = ty(
        D,
        Some(OBJECT),
        vec![f(0x10), f(0x20), f(0x20), f(0x30)],
        &[(0, 1), (1, 2)],
    );
    let a = ty(A, Some(OBJECT), vec![f(0x80), f(0x80), f(0x90)], &[(1, 1)]);
    let (p, project) = twins(vec![d, a]);
    let mut names = Names::default();
    names.methods.insert((TypeKey(I), 0), "Count".to_owned());
    names.methods.insert((TypeKey(A), 0), "Total".to_owned());
    derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(
        names.method(TypeKey(E), 0),
        None,
        "Count and Total reach it"
    );
    assert_eq!(names.method(TypeKey(A), 1), None);
}

/// The runtime's name of the collection interface the tests make, of an invented argument.
const COLLECTION: &str = "System.Collections.Generic.ICollection`1<Demo>";

/// A collection interface named by a list's row, and D filling its seven slots from slot 1, each function of the shape its member has in C#'s order.
fn collection() -> (Program, Project, Names, TypeKey) {
    let key = TypeKey(crate::gta6::hash::literal_hash64(COLLECTION.as_bytes()));
    let mut interface = ty(key.0, None, vec![SlotRow::Empty; 7], &[]);
    interface.generic = Some((2, vec![OBJECT]));
    let filled = (0..8).map(|n| f(0x10 * (n + 1))).collect();
    let rows = vec![
        interface,
        ty(D, Some(OBJECT), filled, &[(0, 1)]),
        ty(A, None, vec![], &[]),
    ];
    let (p, mut project) = program(rows);
    let shapes = [(1, 1), (1, 1), (2, 0), (1, 0), (2, 1), (3, 0), (2, 1)];
    for (n, (cells, returns)) in (0u32..).zip(shapes) {
        signed(&mut project, 0x10 * (n + 2), cells, returns, Kind::Unknown);
    }
    let mut names = Names::default();
    let folded = crate::hash::literal_string_hash(COLLECTION.to_ascii_lowercase().as_bytes());
    let row = format!("0x{:016X}\t0x{folded:08X}\t{COLLECTION}\n", key.0);
    names
        .read_list("demo", &row)
        .expect("the row proves itself");
    names
        .types
        .insert(u64::from(OBJECT), "System.Object".to_owned());
    (p, project, names, key)
}

#[test]
fn of_twins_of_one_shape_the_slot_left_takes_the_member_left() {
    let (p, project, mut names, key) = collection();
    names.methods.insert((key, 0), "get_Count".to_owned());
    let derived = derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(key, 1), Some("get_IsReadOnly"));
    assert_eq!(
        names.method(TypeKey(D), 2),
        Some("get_IsReadOnly"),
        "down the line"
    );
    assert_eq!(names.method(key, 3), Some("Clear"), "a shape of its own");
    assert_eq!(
        derived.left, 3,
        "the interface, D and the generic type: {derived:?}"
    );
    // A name that is no twin of the shape leaves the other slot open.
    let (p, project, mut names, key) = collection();
    names.methods.insert((key, 0), "Total".to_owned());
    derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(key, 1), None);
}

#[test]
fn a_standard_interface_names_its_slots_left_in_its_order_where_every_slot_named_agrees() {
    let (p, project, mut names, key) = collection();
    names.methods.insert((key, 0), "get_Count".to_owned());
    let derived = derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(key, 4), Some("Contains"));
    assert_eq!(names.method(key, 6), Some("Remove"));
    assert_eq!(
        names.method(TypeKey(D), 5),
        Some("Contains"),
        "down the line"
    );
    assert_eq!(names.slots.places.get(&(key, 4)), Some(&Grade::Order));
    assert_eq!(derived.ordered, 6, "{derived:?}");
    // The count where the order says the truth: the order names nothing more.
    let (p, project, mut names, key) = collection();
    names.methods.insert((key, 0), "get_IsReadOnly".to_owned());
    derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(
        names.method(key, 1),
        Some("get_Count"),
        "the one member left"
    );
    assert_eq!(names.method(key, 4), None);
    assert_eq!(names.method(key, 6), None);
}

#[test]
fn a_runtime_interface_names_its_slots_left_in_the_order_of_its_members_names() {
    let collection = OBJECT | 87;
    let rows = vec![ty(
        D,
        Some(OBJECT),
        (0..5).map(|n| f(0x10 * (n + 1))).collect(),
        &[(collection, 1)],
    )];
    let (p, mut project) = program(rows);
    for (at, cells, returns) in [(0x20, 3, 0), (0x30, 1, 1), (0x40, 1, 1), (0x50, 1, 1)] {
        signed(&mut project, at, cells, returns, Kind::Unknown);
    }
    let key = TypeKey(u64::from(collection));
    let mut names = Names::default();
    names
        .types
        .insert(key.0, "System.Collections.ICollection".to_owned());
    names.methods.insert((key, 1), "get_Count".to_owned());
    derive(&mut names, [&p], &project, &Options::default());
    assert_eq!(names.method(key, 0), Some("CopyTo"), "a shape of its own");
    assert_eq!(names.method(key, 2), Some("get_IsSynchronized"));
    assert_eq!(names.method(TypeKey(D), 4), Some("get_SyncRoot"));
}

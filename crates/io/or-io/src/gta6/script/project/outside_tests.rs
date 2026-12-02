use super::*;
use crate::gta6::script::ir::{FunctionKey, TypeKey};
use crate::gta6::script::project::{index, ImportInfo, ProgramInfo};
use std::collections::BTreeMap;

/// The program asked of, one that imports it, and one more; no game's hashes.
const P: u32 = 0x0000_0A11;
const Q: u32 = 0x0000_0B22;
const R: u32 = 0x0000_0C33;

/// Types of P, and one of Q.
const T: TypeKey = TypeKey(0x0A11_0000_0000_0001);
const M: TypeKey = TypeKey(0x0A11_0000_0000_0003);
const N: TypeKey = TypeKey(0x0A11_0000_0000_0004);
const V: TypeKey = TypeKey(0x0B22_0000_0000_0001);

fn at(program: u32, offset: u32) -> FunctionKey {
    FunctionKey::new(program, offset)
}

/// A type row of `home` whose slots hold the functions of `home` at these offsets.
fn row(
    key: TypeKey,
    home: u32,
    base: Option<TypeKey>,
    interfaces: &[TypeKey],
    vtable: &[Option<u32>],
) -> Row {
    let vtable = vtable
        .iter()
        .map(|held| held.map(|offset| at(home, offset)));
    Row {
        key,
        home,
        base,
        interfaces: interfaces.to_vec(),
        generic: None,
        unresolved: false,
        vtable: vtable.collect(),
    }
}

/// A row of P with no slot.
fn bare(key: TypeKey) -> Row {
    row(key, P, None, &[], &[])
}

/// A project whose parts read each of `programs` from a compiled program.
fn stated(programs: &[u32]) -> Project {
    let mut project = Project::default();
    project.naming.stated.extend(programs.iter().copied());
    project
}

fn reached(project: &Project, program: u32, offsets: &[u32]) {
    for offset in offsets {
        let key = at(program, *offset);
        assert!(project.reached_from_outside(key), "{offset:#x} is reached");
    }
}

fn unreached(project: &Project, program: u32, offsets: &[u32]) {
    for offset in offsets {
        let key = at(program, *offset);
        assert!(
            !project.reached_from_outside(key),
            "{offset:#x} is unreached"
        );
    }
}

#[test]
fn a_function_is_reached_from_outside_only_where_something_outside_names_it() {
    let mut project = stated(&[P, Q]);
    // Q's code calls P's function at 0x40, and the engine runs P's at 0x10.
    project.naming.functions.extend([at(P, 0x40), at(P, 0x10)]);
    settle(&mut project);
    reached(&project, P, &[0x40, 0x10]);
    unreached(&project, P, &[0x50]);
    unreached(&project, Q, &[0x40]);
    // A program no part states proves nothing, nor does a project no merge settled.
    reached(&project, R, &[0x40]);
    assert!(Project::empty().reached_from_outside(at(P, 0x50)));
    assert!(Project::empty().type_named_outside(T));
    assert_eq!(project.naming, Naming::default());
}

#[test]
fn parts_merge_to_what_every_part_names_in_any_order() {
    let parts = || {
        let own = stated(&[P]);
        let mut theirs = stated(&[Q]);
        theirs.naming.functions.insert(at(P, 0x40));
        theirs.naming.rows.push(row(V, Q, None, &[], &[Some(0x80)]));
        vec![own, theirs]
    };
    let merged = index::merge(parts());
    reached(&merged, P, &[0x40]);
    unreached(&merged, P, &[0x50]);
    unreached(&merged, Q, &[0x80]);
    assert!(!merged.type_named_outside(V));
    let saved = index::save(&merged).expect("the project saves");
    let mut turned = parts();
    turned.reverse();
    let again = index::save(&index::merge(turned)).expect("the project saves");
    assert!(again == saved);
}

#[test]
fn code_no_part_read_proves_nothing_of_what_it_may_name() {
    let mut project = stated(&[P, Q, R]);
    project.naming.rows = vec![row(N, R, None, &[], &[Some(0x60)]), bare(T)];
    // A function of Q that did not decode, where Q imports P.
    project.naming.unread(Q, [P]);
    settle(&mut project);
    reached(&project, P, &[0x50]);
    reached(&project, Q, &[0x50]);
    assert!(project.type_named_outside(T));
    // R is read whole, but such code may call through any slot.
    unreached(&project, R, &[0x50]);
    reached(&project, R, &[0x60]);

    // A body of the set that did not read as a program leaves every program open.
    let mut project = stated(&[P]);
    project.naming.unread_file = true;
    settle(&mut project);
    reached(&project, P, &[0x50]);

    // A listing states no value's type: no type of what it imports is unnamed, though its functions may be unreached.
    let mut project = stated(&[P]);
    project.naming.rows = vec![bare(T)];
    listed(&mut project, &[P]);
    settle(&mut project);
    assert!(project.type_named_outside(T));
    unreached(&project, P, &[0x50]);
    // ⚠ Such code names the type by no name: what is written of it never says the type's.
    assert!(!project.outside.type_seen(T));

    // A settled project told that a program of its install was not read proves nothing.
    let mut project = stated(&[P]);
    project.naming.rows = vec![bare(T)];
    settle(&mut project);
    unreached(&project, P, &[0x50]);
    assert!(!project.type_named_outside(T));
    index::left_unread(&mut project);
    reached(&project, P, &[0x50]);
    assert!(project.type_named_outside(T));
    assert!(project.outside.type_seen(T));
}

#[test]
fn a_settled_table_reads_back_and_a_view_keeps_what_its_programs_are_asked() {
    let mut project = stated(&[P, Q]);
    project.naming.rows = vec![bare(T), row(V, Q, None, &[], &[])];
    project.naming.functions.insert(at(P, 0x40));
    let import = ImportInfo {
        program: P,
        first: 1,
        end: 2,
    };
    for (program, imports) in [(P, Vec::new()), (Q, vec![import])] {
        let info = ProgramInfo {
            program,
            imports,
            ..ProgramInfo::default()
        };
        project.programs.insert(program, info);
    }
    settle(&mut project);
    let saved = index::save(&project).expect("the project saves");
    let read = index::load(&saved).expect("the file reads back");
    assert_eq!(read, project);
    // A file kept before the table answers that anything may be reached and named.
    let before = index::save(&Project::default()).expect("the project saves");
    let before = index::load(&before).expect("the file reads back");
    assert!(before.reached_from_outside(at(P, 0x50)));
    assert!(before.type_named_outside(T));

    let seen = index::view(&project, P);
    unreached(&seen, P, &[0x50]);
    reached(&seen, P, &[0x40]);
    assert!(!seen.type_named_outside(T));
    // What a view leaves out it proves nothing of.
    reached(&seen, Q, &[0x50]);
    assert!(seen.type_named_outside(V));
    let both = index::view(&project, Q);
    unreached(&both, Q, &[0x50]);
    unreached(&both, P, &[0x50]);
    assert!(!both.type_named_outside(V));
}

#[test]
fn a_file_read_back_is_looked_up_whatever_order_it_holds() {
    let project = Project {
        outside: Outside {
            closed: vec![Q, P],
            reached: BTreeMap::from([(P, vec![0x60, 0x50, 0x40])]),
            unnamed: vec![(M, P), (T, P), (M, Q)],
            shared_cells: Vec::new(),
            asyncs: Asyncs::default(),
        },
        ..Project::default()
    };
    let saved = index::save(&project).expect("the project saves");
    let read = index::load(&saved).expect("the file reads back");
    reached(&read, P, &[0x40, 0x50, 0x60]);
    unreached(&read, P, &[0x70]);
    unreached(&read, Q, &[0x70]);
    assert!(!read.type_named_outside(T));
    // A type stated of two homes has neither.
    assert!(read.type_named_outside(M));
}

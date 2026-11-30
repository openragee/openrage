use std::ops::Range;

use super::*;
use crate::gta6::script::cfg::{Block, Cfg, Function, Terminator};
use crate::gta6::script::ir::{Head, Returns, Stmt};
use crate::gta6::script::program::ImportRow;

// Three program hashes, in rising order.
const A: u32 = 0x1000_0001;
const B: u32 = 0x2000_0002;
const C: u32 = 0x3000_0003;
/// The builtin a class with no base of its own has as its base.
const OBJECT: TypeKey = TypeKey(0x8000_0000);

/// The hash of a name: any 64 bits with an upper half.
fn name(n: u64) -> TypeKey {
    TypeKey(n << 40 | 0xABCD)
}

/// The record of a class of 16 bytes under the builtin object.
fn class(name: TypeKey) -> TypeRow {
    TypeRow {
        name: name.0,
        byte_size: 16,
        flags: 0x22,
        base: Some(OBJECT.0 as u32),
        ..TypeRow::default()
    }
}

fn program(hash: u32, imports: &[(u32, Range<u32>)], types: Vec<TypeRow>) -> Program {
    let imports = imports.iter().cloned();
    Program {
        program: hash,
        types,
        imports: imports
            .map(|(program, types)| ImportRow { program, types })
            .collect(),
        ..Program::default()
    }
}

/// The part of a project a compiled program's type table gives.
fn table(program: &Program) -> Project {
    let mut part = Project::default();
    of_program(&mut part, program);
    part
}

/// A type as code names it.
fn vm(name: TypeKey, id: u32, byte_size: u32, flags: u32) -> VmType {
    VmType {
        name: name.to_string(),
        byte_size,
        id,
        flags,
    }
}

/// The part of a project a listing gives whose one function makes an object of each type.
fn code(program: u32, imports: &[ImportInfo], types: &[VmType]) -> Project {
    let made = types
        .iter()
        .map(|ty| Stmt::Eval(Expr::NewObject(ty.clone())));
    let block = Block {
        at: None,
        stmts: made.collect(),
        term: Terminator::Return(None),
    };
    let head = Head {
        value_types: Default::default(),
        program,
        at: 0x40,
        name: "func_000040".to_owned(),
        returns: Returns::Void,
        params: 0,
        locals: 0,
        vars: BTreeMap::new(),
        incomplete: None,
    };
    let f = Function {
        head,
        cfg: Cfg {
            blocks: vec![block],
        },
    };
    let info = ProgramInfo {
        program,
        imports: imports.to_vec(),
        ..ProgramInfo::default()
    };
    let mut part = Project::default();
    part.programs.insert(program, info);
    of_function(&mut part, &f);
    part
}

/// The parts as the index merges them: each part's program, then its types, and the whole settled.
fn merged(parts: Vec<Project>) -> Project {
    let mut project = Project::default();
    for mut part in parts {
        project.programs.append(&mut part.programs);
        absorb(&mut project, &mut part);
    }
    settle(&mut project);
    project
}

#[test]
fn an_id_of_an_importer_reaches_the_type_its_range_names() {
    let [derived, orphan, face, base] = [1, 2, 3, 4].map(name);
    // Ids 2 and 3 of program A are types 0 and 1 of program B; id 4 is type 0 of a program not read.
    let a = program(
        A,
        &[(B, 2..4), (C, 4..5)],
        vec![
            TypeRow {
                base: Some(3),
                interfaces: vec![2],
                ..class(derived)
            },
            TypeRow {
                base: Some(4),
                flags: NOT_ALLOCATED,
                ..class(orphan)
            },
        ],
    );
    let interface = TypeRow {
        base: None,
        flags: NOT_ALLOCATED,
        ..class(face)
    };
    let b = program(B, &[], vec![interface, class(base)]);
    let project = merged(vec![table(&a), table(&b)]);

    assert_eq!(project.type_key(A, 3), Some(base));
    let facts = &project.types[&derived];
    assert_eq!(
        (facts.home, facts.base, &facts.interfaces),
        (A, Some(base), &vec![face])
    );
    assert!(project.is_a(derived, base) && project.is_a(derived, face));
    assert_eq!(project.types[&base].base, Some(OBJECT));
    // A base in a program not read stays the home it was stated as, so the class does not read as an interface.
    assert_eq!(project.types[&orphan].base, Some(home(C, 0)));
    assert_eq!(project.types[&face].base, None);
}

#[test]
fn two_programs_that_define_one_name_otherwise_leave_it_without_facts() {
    let shared = name(7);
    let others = [
        TypeRow {
            byte_size: 24,
            ..class(shared)
        },
        // One more flag, and this one says the type is a struct.
        TypeRow {
            flags: 0x26,
            ..class(shared)
        },
        TypeRow {
            base: Some(0x8000_0001),
            ..class(shared)
        },
        TypeRow {
            interfaces: vec![0x8000_0050],
            ..class(shared)
        },
        // This home says the name is a generic type's.
        TypeRow {
            parameters: 1,
            ..class(shared)
        },
    ];
    for other in others {
        // A third home that agrees with the first does not bring the name back.
        let homes = [(A, class(shared)), (B, other), (C, class(shared))];
        let parts = homes.map(|(hash, row)| table(&program(hash, &[], vec![row])));
        let project = merged(parts.into());
        assert!(!project.types.contains_key(&shared));
        assert_eq!(project.type_key(B, 0), Some(shared));
    }
}

#[test]
fn two_listings_that_state_a_type_otherwise_leave_it_without_facts() {
    let theirs = name(2);
    let through = |first| {
        [ImportInfo {
            program: B,
            first,
            end: first + 4,
        }]
    };
    // Type 1 of program B is 16 bytes to program A's code and 24 to program C's, and B's own code is silent.
    let a = code(A, &through(4), &[vm(theirs, 5, 16, 0x22)]);
    let c = code(C, &through(2), &[vm(theirs, 3, 24, 0x22)]);
    let project = merged(vec![a, code(B, &[], &[]), c]);

    assert_eq!(project.type_key(A, 5), Some(theirs));
    assert_eq!(project.type_key(C, 3), Some(theirs));
    assert!(!project.types.contains_key(&theirs));
}

#[test]
fn an_id_two_importers_name_differently_names_no_type() {
    let (theirs, other) = (name(2), name(3));
    let through = |first| {
        [ImportInfo {
            program: B,
            first,
            end: first + 4,
        }]
    };
    let a = code(A, &through(4), &[vm(theirs, 5, 16, 0x22)]);
    let c = code(C, &through(2), &[vm(other, 3, 16, 0x22)]);
    let project = merged(vec![a, code(B, &[], &[]), c]);

    assert_eq!(project.type_key(A, 5), None);
    assert_eq!(project.type_key(C, 3), None);
    assert!(project.types.is_empty());
}

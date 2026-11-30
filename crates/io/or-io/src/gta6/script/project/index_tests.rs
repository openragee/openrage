use super::*;
use crate::gta6::script::cfg::{Block, Cfg, Function, Terminator};
use crate::gta6::script::ir::{Const, Head, Kind, Returns};
use crate::gta6::script::project::FieldFacts;

/// A listing of one function that does nothing, of a program whose hash is no game's.
fn listing(program: u32) -> String {
    format!(
        "// import 1: program_0x0A0B0C0D, types [2, 100)
[VmProgram(0x{program:08X}U)]
public static class Program_{program:08X}
{{
    [VmFunction(0x000400)]
    public static void main() // 0x000400
    {{
        VmValue[] parameters = new VmValue[] {{  }};
        VmValue[] locals = new VmValue[0];
        return;
        throw new global::System.InvalidOperationException(\"Unexpected bytecode fallthrough.\");
    }}
}}
"
    )
}

/// What a part states of `program`: these strings of its heap.
fn row(program: u32, strings: &[(u32, &str)]) -> ProgramInfo {
    let strings = strings.iter().map(|(at, text)| (*at, (*text).to_owned()));
    ProgramInfo {
        program,
        strings: strings.collect(),
        ..ProgramInfo::default()
    }
}

fn part(rows: Vec<ProgramInfo>) -> Project {
    Project {
        programs: rows.into_iter().map(|row| (row.program, row)).collect(),
        ..Project::default()
    }
}

#[test]
fn a_listing_gives_the_part_of_its_program() {
    let part = of_listing(&listing(0x1122_3344)).expect("the listing reads");
    let info = part.programs.get(&0x1122_3344);
    let info = info.expect("the part holds its program");
    assert_eq!(info.program, 0x1122_3344);
    let import = ImportInfo {
        program: 0x0A0B_0C0D,
        first: 2,
        end: 100,
    };
    assert_eq!(info.imports, [import]);

    let unread = of_listing("not a listing\n");
    assert!(
        matches!(&unread, Err(ProjectError::Listing(_))),
        "{unread:?}"
    );
    let refused = of_program(&[]);
    assert!(
        matches!(
            &refused,
            Err(ProjectError::Program(_) | ProjectError::Lift(_))
        ),
        "{refused:?}"
    );
}

#[test]
fn parts_merge_to_the_same_project_in_any_order() {
    let imported = ImportInfo {
        program: 3,
        first: 1,
        end: 2,
    };
    // Programs 7 and 8 each state one string of program 9 their own way, and 7 a global of it,
    // in a row made as `or_default` makes one; two parts are of program 9 itself.
    let parts = || {
        let mut of_seven = part(vec![row(7, &[]), row(9, &[(0, "as 7 has it")])]);
        let stated = of_seven.programs.get_mut(&9).expect("the row was made");
        stated.program = 0;
        stated.globals.insert(8, Kind::I32);
        let mut of_nine = part(vec![row(9, &[(4, "one")])]);
        let own = of_nine.programs.get_mut(&9).expect("the row was made");
        own.imports.push(imported);
        vec![
            of_seven,
            part(vec![row(8, &[]), row(9, &[(0, "as 8 has it")])]),
            of_nine,
            part(vec![row(9, &[(4, "two")])]),
        ]
    };
    let merged = merge(parts());
    let saved = save(&merged).expect("the project saves");
    // Every turn puts another part first, and one of them the second part of program 9 before the first.
    for turn in 1..4 {
        let mut turned = parts();
        turned.rotate_left(turn);
        let again = save(&merge(turned)).expect("the project saves");
        assert!(again == saved, "turned by {turn}, the project differs");
    }

    let programs: Vec<u32> = merged.programs.keys().copied().collect();
    assert_eq!(programs, [7, 8, 9]);
    // What only one part states is kept, whichever part made the row first.
    let nine = &merged.programs[&9];
    assert_eq!(nine.program, 9);
    assert_eq!(nine.imports, [imported]);
    assert_eq!(nine.strings.len(), 2);
    assert_eq!(nine.globals.get(&8), Some(&Kind::I32));
}

#[test]
fn a_file_of_another_version_is_refused_for_its_version() {
    // Its tables are not this version's, and that is not what is said of it.
    let refused = load(br#"{"version":2,"project":7}"#);
    assert!(
        matches!(&refused, Err(ProjectError::Sidecar(why)) if why.contains("version 2")),
        "{refused:?}"
    );
    // A file of this version whose tables do not read is refused for them.
    let unread = load(br#"{"version":1,"project":7}"#);
    assert!(
        matches!(&unread, Err(ProjectError::Sidecar(why)) if !why.contains("version")),
        "{unread:?}"
    );
}

/// A function of `program` whose one block runs `stmts`.
fn function(program: u32, stmts: Vec<Stmt>) -> Function {
    let block = Block {
        at: None,
        stmts,
        term: Terminator::Return(None),
    };
    let head = Head {
        value_types: Default::default(),
        program,
        at: 0x40,
        name: "func_000040".to_owned(),
        returns: Returns::Void,
        params: 0,
        locals: 1,
        vars: BTreeMap::new(),
        incomplete: None,
    };
    Function {
        head,
        cfg: Cfg {
            blocks: vec![block],
        },
    }
}

/// The global of program 7 at byte `offset`.
fn held(offset: u32) -> Var {
    Var::Global {
        program: 7,
        offset,
        statics: false,
    }
}

/// `value` taken into a temporary, as a front end takes what it reads.
fn taken(index: u32, value: Expr) -> Stmt {
    let target = Var::Value { at: 0x40, index };
    Stmt::Assign { target, value }
}

fn cell(offset: u32, bytes: u32, kind: Kind) -> FieldFacts {
    FieldFacts {
        offset,
        bytes,
        kind,
    }
}

#[test]
fn a_global_is_the_cell_every_access_of_it_takes_at_one_width() {
    let read = |to, var| Expr::cast(to, Expr::Var(var));
    let address = |offset, cell| Expr::AddrOf {
        var: held(offset),
        cell,
    };
    let moved = Expr::ByteOffset {
        addr: Box::new(address(0x30, 0)),
        offset: Box::new(Expr::Const(Const::i32(8))),
    };
    let fixed = Var::Global {
        program: 7,
        offset: 0x10,
        statics: true,
    };
    let stmts = vec![
        // A byte read without a sign, and stored as a byte.
        taken(0, read(Scalar::U8, held(0x10))),
        Stmt::Assign {
            target: held(0x10),
            value: Expr::cast(Scalar::U8, Expr::Const(Const::i32(1))),
        },
        // Four bytes by one access and the whole cell by another.
        taken(1, read(Scalar::I32, held(0x20))),
        taken(2, Expr::Var(held(0x20))),
        // Sixteen bytes from the second cell of the value at 0x30, read and then cleared.
        taken(
            3,
            Expr::LoadBytes {
                addr: Box::new(address(0x30, 1)),
                offset: 0,
                bytes: 16,
            },
        ),
        Stmt::ZeroBytes {
            addr: moved,
            bytes: 16,
        },
        // A static at the offset of a global is another cell.
        taken(4, read(Scalar::I32, fixed)),
        // What is stored under no cast is stored whole.
        Stmt::Assign {
            target: held(0x48),
            value: Expr::Var(Var::Local(0)),
        },
    ];
    // Program 8's code reads and writes the cells of program 7.
    let mut part = part(vec![row(7, &[]), row(8, &[])]);
    accessed(&mut part, &function(8, stmts));
    let project = merge(vec![part]);

    let seven = &project.programs[&7];
    let cells = [
        cell(0x10, 1, Kind::U8),
        cell(0x38, 16, Kind::Aggregate(2)),
        cell(0x48, 8, Kind::Unknown),
    ];
    assert_eq!(seven.global_cells, cells);
    assert_eq!(seven.static_cells, [cell(0x10, 4, Kind::Unknown)]);
    assert_eq!(project.cell(7, 0x38, false), Some(&cells[1]));
    assert_eq!(project.cell(7, 0x20, false), None, "read at two widths");
    assert_eq!(project.cell(7, 0x10, true).map(|cell| cell.bytes), Some(4));
    assert_eq!(project.cell(9, 0x10, false), None);
    // A width proves nothing of the values a cell holds, and a settled project holds no access.
    assert!(seven.globals.is_empty() && seven.statics.is_empty());
    assert_eq!(project.cells, Cells::default());
    assert!(project.programs[&8].global_cells.is_empty());
}

#[test]
fn a_file_written_before_cells_were_kept_still_reads() {
    let old = br#"{"version":1,"project":{"programs":{"7":{"program":7,"imports":[],"types":{},"globals":{"16":"Pointer"},"statics":{},"strings":{}}},"types":{"1099511627776":{"byte_size":4,"flags":72,"home":7,"base":null,"interfaces":[],"slots":{},"generic":null,"constants":[1,2],"returns":{}}},"fields":{},"signatures":{},"calls":{},"members":{}}}"#;
    let project = load(old).expect("a file of this version reads");
    let info = &project.programs[&7];
    assert_eq!(info.globals.get(&16), Some(&Kind::Pointer));
    assert!(info.global_cells.is_empty() && info.static_cells.is_empty());
    let facts = &project.types[&TypeKey(1 << 40)];
    assert_eq!((facts.parameters, facts.constants.len()), (0, 2));
    assert!(facts.constant_names.is_empty());
}

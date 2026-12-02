use std::collections::BTreeMap;

use super::super::provisional;
use super::*;
use crate::gta6::script::cfg::{self, Block, Cfg, Terminator};
use crate::gta6::script::class::{Carried, Role};
use crate::gta6::script::ir::{self, Callee, Head, Returns, Scalar, StoreKind, VmType};
use crate::gta6::script::project::{FieldFacts, TypeFacts};

const PROGRAM: u32 = 0x73;
/// A builtin type: the base of a class that derives from no script type.
const OBJECT: TypeKey = TypeKey(0x8000_0000);
/// A class whose slot 4 the function at 0x100 fills; its field at 0x10 holds a reference.
const HOLDER: TypeKey = TypeKey(0x71 << 40);
/// A class of 24 bytes, whose field at 0x10 holds a reference too.
const PART: TypeKey = TypeKey(0x72 << 40);
/// A class of 24 bytes.
const PIECE: TypeKey = TypeKey(0x74 << 40);

fn key(at: u32) -> FunctionKey {
    FunctionKey::new(PROGRAM, at)
}

fn head(at: u32) -> Head {
    Head {
        value_types: Default::default(),
        program: PROGRAM,
        at,
        name: format!("func_{at:06X}"),
        returns: Returns::Void,
        params: 2,
        locals: 1,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

/// A function of two parameters whose one block holds `stmts`.
fn function(at: u32, stmts: Vec<ir::Stmt>) -> cfg::Function {
    let block = Block {
        at: None,
        stmts,
        term: Terminator::Return(None),
    };
    cfg::Function {
        head: head(at),
        cfg: Cfg {
            blocks: vec![block],
        },
    }
}

fn p(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

/// The eight bytes at `offset` of the first parameter.
fn field(offset: u32) -> Expr {
    Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(p(0)),
        offset,
    }
}

/// A call of the program's own function at `at`.
fn call(at: u32, args: Vec<Expr>) -> ir::Stmt {
    let callee = Callee::Local {
        at,
        name: format!("func_{at:06X}"),
    };
    ir::Stmt::Eval(Expr::Call {
        callee,
        args,
        returns: None,
    })
}

/// A store of the second parameter to four bytes at `offset` of the first.
fn writes(offset: u32) -> ir::Stmt {
    ir::Stmt::Store {
        kind: StoreKind::I32,
        addr: p(0),
        offset,
        value: p(1),
    }
}

/// A function that hands the function at `to` its receiver's field at `offset`, and its second parameter.
fn hands_field(at: u32, to: u32, offset: u32) -> cfg::Function {
    function(at, vec![call(to, vec![field(offset), p(1)])])
}

/// A class of `PROGRAM` of 24 bytes under the builtin base.
fn class(slots: &[(u32, u32)]) -> TypeFacts {
    TypeFacts {
        byte_size: 24,
        base: Some(OBJECT),
        home: PROGRAM,
        slots: slots.iter().map(|&(slot, at)| (slot, key(at))).collect(),
        ..TypeFacts::default()
    }
}

/// A project that states the three classes and the reference fields `fields`, of their owner, offset and kind.
fn stated(fields: &[(TypeKey, u32, Kind)]) -> Project {
    let mut project = Project::default();
    project.types.insert(OBJECT, TypeFacts::default());
    project.types.insert(HOLDER, class(&[(4, 0x100)]));
    project.types.insert(PART, class(&[]));
    project.types.insert(PIECE, class(&[]));
    for (owner, offset, kind) in fields {
        let field = FieldFacts {
            offset: *offset,
            bytes: 8,
            kind: kind.clone(),
        };
        project.fields.entry(*owner).or_default().push(field);
    }
    project
}

/// What `project` settles on for each function at `ats` from the code of `functions`.
fn said(mut project: Project, functions: &[cfg::Function], ats: &[u32]) -> Vec<Option<Member>> {
    for f in functions {
        super::super::of_function(&mut project, f);
    }
    super::super::settle(&mut project);
    assert!(project
        .programs
        .values()
        .all(|row| row.carried == Carried::default()));
    ats.iter()
        .map(|at| project.members.get(&key(*at)).cloned())
        .collect()
}

fn method(owner: TypeKey) -> Member {
    provisional(owner, Role::Method)
}

/// The fields the project types, and the functions of a case.
type Case = (Vec<(TypeKey, u32, Kind)>, Vec<cfg::Function>);

#[test]
fn a_function_every_call_hands_a_typed_field_of_a_members_receiver_is_a_method_of_its_type() {
    let holds = |ty: TypeKey| Kind::Object(ty.to_string());
    let typed = [(HOLDER, 0x10, holds(PART))];
    // A method of HOLDER hands the function at 0x200 its field at 0x10, which holds a PART.
    let direct = [
        hands_field(0x100, 0x200, 0x10),
        function(0x200, vec![writes(8)]),
    ];
    let settled = said(stated(&typed), &direct, &[0x200]);
    assert_eq!(settled, [Some(method(PART))]);

    // That function hands its own field on: the function it hands it to waits for it, and is PIECE's.
    let both = [(HOLDER, 0x10, holds(PART)), (PART, 0x10, holds(PIECE))];
    let onward = || call(0x210, vec![field(0x10), p(1)]);
    let on = [
        hands_field(0x100, 0x200, 0x10),
        function(0x200, vec![writes(8), onward()]),
        function(0x210, vec![writes(8)]),
    ];
    let settled = said(stated(&both), &on, &[0x200, 0x210]);
    assert_eq!(settled, [Some(method(PART)), Some(method(PIECE))]);

    let referred = ir::Stmt::Assign {
        target: Var::Local(0),
        value: Expr::FunctionRef {
            program: PROGRAM,
            at: 0x200,
        },
    };
    let fresh = Var::Value { at: 1, index: 0 };
    let part = VmType {
        name: PART.to_string(),
        byte_size: 24,
        id: 1,
        flags: 0,
    };
    let piece = VmType {
        name: PIECE.to_string(),
        byte_size: 24,
        id: 2,
        flags: 0,
    };
    let made_part = ir::Stmt::Assign {
        target: fresh,
        value: Expr::NewObject(part),
    };
    let made_piece = ir::Stmt::Assign {
        target: fresh,
        value: Expr::NewObject(piece),
    };
    let runs = call(0x200, vec![Expr::Var(fresh), p(1)]);
    // Run on a freshly made PART and on a PART field: demotes from constructor to a PART method.
    let demoted = [
        hands_field(0x100, 0x200, 0x10),
        function(0x110, vec![made_part, runs.clone()]),
        function(0x200, vec![writes(8)]),
    ];
    assert_eq!(
        said(stated(&typed), &demoted, &[0x200]),
        [Some(method(PART))]
    );

    // Each of these leaves it a function like any other.
    let left: [Case; 7] = [
        // The project types the field as nothing, or as a builtin type.
        (vec![(HOLDER, 0x10, Kind::Unknown)], direct.to_vec()),
        (vec![(HOLDER, 0x10, holds(OBJECT))], direct.to_vec()),
        // A function no type claims hands it its field too.
        (
            typed.to_vec(),
            vec![
                hands_field(0x100, 0x200, 0x10),
                hands_field(0x300, 0x200, 0x10),
                function(0x200, vec![writes(8)]),
            ],
        ),
        // It is handed something else, or referred to.
        (
            typed.to_vec(),
            vec![
                hands_field(0x100, 0x200, 0x10),
                function(0x110, vec![call(0x200, vec![p(1), p(1)])]),
                function(0x200, vec![writes(8)]),
            ],
        ),
        (
            typed.to_vec(),
            vec![
                hands_field(0x100, 0x200, 0x10),
                function(0x110, vec![referred]),
                function(0x200, vec![writes(8)]),
            ],
        ),
        // It is run on an unrelated freshly made type too: neither constructor nor method.
        (
            typed.to_vec(),
            vec![
                hands_field(0x100, 0x200, 0x10),
                function(0x110, vec![made_piece, runs]),
                function(0x200, vec![writes(8)]),
            ],
        ),
        // Two functions only ever hand each other their fields.
        (
            both.to_vec(),
            vec![
                function(0x200, vec![writes(8), onward()]),
                function(0x210, vec![call(0x200, vec![field(0x10), p(1)])]),
            ],
        ),
    ];
    for (fields, functions) in &left {
        let settled = said(stated(fields), functions, &[0x200]);
        assert_eq!(settled, [None], "{fields:?} {functions:?}");
    }

    // A field whose type another program states holds no function of this one.
    let mut elsewhere = stated(&typed);
    if let Some(facts) = elsewhere.types.get_mut(&PART) {
        facts.home = PROGRAM + 1;
    }
    assert_eq!(said(elsewhere, &direct, &[0x200]), [None]);
}

#[test]
fn delegate_bound_field_and_receiver_mentions_settle_together_and_on_settle_again() {
    use crate::gta6::script::ir::Callee;
    const BUILTIN: u32 = 0x8000_0000;
    const DELEGATE: u32 = 2;
    let holds = |ty: TypeKey| Kind::Object(ty.to_string());
    let bind_delegate = |target: Expr, to: u32| -> [ir::Stmt; 2] {
        let held = Var::Local(0);
        let del_ty = VmType {
            name: TypeKey(u64::from(BUILTIN | DELEGATE)).to_string(),
            byte_size: 48,
            id: BUILTIN | DELEGATE,
            flags: 0,
        };
        let ctor = Callee::Builtin {
            path: format!("type_{:08X}.Method_0", BUILTIN | DELEGATE),
            ty: DELEGATE,
            method: 0,
        };
        [
            ir::Stmt::Assign {
                target: held,
                value: Expr::NewObject(del_ty),
            },
            ir::Stmt::Eval(Expr::Call {
                callee: ctor,
                args: vec![
                    Expr::Var(held),
                    target,
                    Expr::FunctionRef {
                        program: PROGRAM,
                        at: to,
                    },
                ],
                returns: None,
            }),
        ]
    };

    // 0x100 (slot of HOLDER) binds `f_10.func_000200`; 0x200 binds `this.func_000200` (mixed
    // `fields` + `handed`) and 0x210 (called with `f_10`) also binds `p0.func_000200`.
    let f100 = function(0x100, bind_delegate(field(0x10), 0x200).to_vec());
    let mut f200_stmts = vec![writes(8)];
    f200_stmts.extend(bind_delegate(p(0), 0x200));
    let f200 = function(0x200, f200_stmts);
    let f210 = function(0x210, bind_delegate(p(0), 0x200).to_vec());
    let f100_both = function(
        0x100,
        vec![
            bind_delegate(field(0x10), 0x200)[0].clone(),
            bind_delegate(field(0x10), 0x200)[1].clone(),
            call(0x210, vec![field(0x10), p(1)]),
        ],
    );

    // First settle with f_10 untyped: 0x200 stays free.
    let mut project = stated(&[(HOLDER, 0x10, Kind::Unknown)]);
    for f in [&f100_both, &f200, &f210] {
        super::super::of_function(&mut project, f);
    }
    super::super::settle(&mut project);
    assert_eq!(project.members.get(&key(0x200)), None);

    // Once layouts refine f_10 to PART, `settle_again` attaches both 0x210 and 0x200 to PART.
    project.fields.insert(
        HOLDER,
        vec![FieldFacts {
            offset: 0x10,
            bytes: 8,
            kind: holds(PART),
        }],
    );
    super::super::settle_again(&mut project);
    assert_eq!(project.members.get(&key(0x200)), Some(&method(PART)));
    assert_eq!(project.members.get(&key(0x210)), Some(&method(PART)));

    // Single field-only delegate bind settles directly too.
    let settled = said(
        stated(&[(HOLDER, 0x10, holds(PART))]),
        &[f100, f200],
        &[0x200],
    );
    assert_eq!(settled, [Some(method(PART))]);
}

#[test]
fn a_struct_member_handing_its_reference_field_proves_a_method_on_that_fields_class() {
    const STRUCT_HOLDER: TypeKey = TypeKey(0x75 << 40);
    const STRUCT: u32 = 0x04;
    let holds = |ty: TypeKey| Kind::Object(ty.to_string());
    let mut project = stated(&[(STRUCT_HOLDER, 0x08, holds(PART))]);
    project.types.insert(
        STRUCT_HOLDER,
        TypeFacts {
            byte_size: 24,
            flags: STRUCT,
            home: PROGRAM,
            slots: BTreeMap::from([(8, key(0x150))]),
            ..TypeFacts::default()
        },
    );
    let direct = [
        hands_field(0x150, 0x200, 0x08),
        function(0x200, vec![writes(8)]),
    ];
    let settled = said(project, &direct, &[0x200]);
    assert_eq!(settled, [Some(method(PART))]);
}

#[test]
fn a_byte_offset_to_an_embedded_value_struct_field_proves_a_method_on_that_struct() {
    const EMBEDDED: TypeKey = TypeKey(0x76 << 40);
    const NESTED: TypeKey = TypeKey(0x77 << 40);
    const ENUM_TY: TypeKey = TypeKey(0x78 << 40);
    const STRUCT_FLAG: u32 = 0x04;
    const ENUM_FLAG: u32 = 0x10;

    let field_addr = |offset: u32| Expr::ByteOffset {
        addr: Box::new(p(0)),
        offset: Box::new(Expr::Const(ir::Const::i32(offset as i32))),
    };
    let hands_addr = |at: u32, to: u32, offset: u32| {
        function(at, vec![call(to, vec![field_addr(offset), p(1)])])
    };

    let make_project = || {
        let mut project = stated(&[]);
        project.types.insert(
            EMBEDDED,
            TypeFacts {
                byte_size: 16,
                flags: STRUCT_FLAG,
                home: PROGRAM,
                ..TypeFacts::default()
            },
        );
        project.types.insert(
            NESTED,
            TypeFacts {
                byte_size: 8,
                flags: STRUCT_FLAG,
                home: PROGRAM,
                ..TypeFacts::default()
            },
        );
        project.types.insert(
            ENUM_TY,
            TypeFacts {
                byte_size: 4,
                flags: ENUM_FLAG,
                home: PROGRAM,
                ..TypeFacts::default()
            },
        );
        project.fields.insert(
            HOLDER,
            vec![
                FieldFacts {
                    offset: 0x08,
                    bytes: 8,
                    kind: Kind::Object(PART.to_string()),
                },
                FieldFacts {
                    offset: 0x10,
                    bytes: 16,
                    kind: Kind::Value {
                        ty: EMBEDDED.to_string(),
                        cells: 2,
                    },
                },
                FieldFacts {
                    offset: 0x20,
                    bytes: 4,
                    kind: Kind::Value {
                        ty: ENUM_TY.to_string(),
                        cells: 1,
                    },
                },
            ],
        );
        project.fields.insert(
            EMBEDDED,
            vec![FieldFacts {
                offset: 0x08,
                bytes: 8,
                kind: Kind::Value {
                    ty: NESTED.to_string(),
                    cells: 1,
                },
            }],
        );
        project
    };

    // Method 0x100 on HOLDER passes `&this.f_10` (embedded struct EMBEDDED) to 0x200,
    // which writes offset 4 (within 16 bytes) and passes `&this.f_8` (nested struct NESTED) to 0x210.
    let chained = [
        hands_addr(0x100, 0x200, 0x10),
        function(
            0x200,
            vec![writes(4), call(0x210, vec![field_addr(0x08), p(1)])],
        ),
        function(0x210, vec![writes(0)]),
    ];
    let settled = said(make_project(), &chained, &[0x200, 0x210]);
    assert_eq!(settled, [Some(method(EMBEDDED)), Some(method(NESTED))]);

    // Negative cases:
    // 1. ByteOffset of a reference field (`Kind::Object(PART)`) does NOT prove a method on PART.
    let ref_addr = [
        hands_addr(0x100, 0x200, 0x08),
        function(0x200, vec![writes(8)]),
    ];
    assert_eq!(said(make_project(), &ref_addr, &[0x200]), [None]);

    // 2. Load of an 8-byte embedded value struct does NOT pass `ref this` and does NOT attach.
    let val_load = [
        hands_field(0x100, 0x200, 0x10),
        function(0x200, vec![writes(0)]),
    ];
    assert_eq!(said(make_project(), &val_load, &[0x200]), [None]);

    // 3. ByteOffset of an enum field (is_value() without STRUCT flag) does NOT attach.
    let enum_addr = [
        hands_addr(0x100, 0x200, 0x20),
        function(0x200, vec![writes(0)]),
    ];
    assert_eq!(said(make_project(), &enum_addr, &[0x200]), [None]);

    // 4. Out-of-bounds write past EMBEDDED.byte_size (16) refuses attachment.
    let oob = [
        hands_addr(0x100, 0x200, 0x10),
        function(0x200, vec![writes(16)]),
    ];
    assert_eq!(said(make_project(), &oob, &[0x200]), [None]);
}

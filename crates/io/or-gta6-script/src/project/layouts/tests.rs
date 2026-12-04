use super::*;
use crate::cfg::{Block, Cfg, Function, Terminator};
use crate::ir::{Const, Returns, VmType, Width};

const PROGRAM: u32 = 0x1122_3344;
const MADE: TypeKey = TypeKey(0x0123_4567_89AB_CDEF);
const BASE: TypeKey = TypeKey(0x0FED_CBA9_8765_4321);

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn param(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn int(value: i32) -> Expr {
    Expr::Const(Const::i32(value))
}

fn set(target: Var, value: Expr) -> Stmt {
    Stmt::Assign { target, value }
}

fn load(ty: Scalar, addr: Expr, offset: u32) -> Expr {
    Expr::Load {
        ty,
        addr: Box::new(addr),
        offset,
    }
}

fn store(kind: StoreKind, addr: Expr, offset: u32, value: Expr) -> Stmt {
    Stmt::Store {
        kind,
        addr,
        offset,
        value,
    }
}

/// An object of the type `MADE`, of 32 bytes after its header.
fn made() -> Expr {
    Expr::NewObject(VmType {
        name: MADE.to_string(),
        byte_size: 32,
        id: 7,
        flags: 0x22,
    })
}

/// A function of one block at `at`, of two parameters and four locals.
fn function(at: u32, stmts: Vec<Stmt>) -> Function {
    let head = Head {
        value_types: Default::default(),
        program: PROGRAM,
        at,
        name: format!("func_{at:06X}"),
        returns: Returns::Void,
        params: 2,
        locals: 4,
        vars: BTreeMap::new(),
        incomplete: None,
    };
    let block = Block {
        at: None,
        stmts,
        term: Terminator::Return(None),
    };
    Function {
        head,
        cfg: Cfg {
            blocks: vec![block],
        },
    }
}

fn field(offset: u32, bytes: u32, kind: Kind) -> FieldFacts {
    FieldFacts {
        offset,
        bytes,
        kind,
    }
}

/// The settled fields of what `functions` show, each function read as a part of its own.
fn settled(functions: &[Function]) -> Project {
    let mut project = Project::default();
    for f in functions {
        let mut part = Project::default();
        of_function(&mut part, f);
        absorb(&mut project, &mut part);
    }
    settle(&mut project);
    project
}

#[test]
fn the_accesses_of_an_object_a_function_makes_are_its_types_fields() {
    let receiver = Callee::Virtual {
        class: "type_00000000000000AA".to_owned(),
        method: "Method_4".to_owned(),
        ty: "type_00000000000000AA".to_owned(),
        slot: 4,
    };
    let through = Expr::Call {
        callee: receiver,
        args: vec![load(Scalar::U64, local(0), 0x20)],
        returns: Some(0),
    };
    let body = || {
        vec![
            set(Var::Local(0), made()),
            store(StoreKind::I32, local(0), 8, int(3)),
            store(StoreKind::Ref, local(0), 0x10, param(1)),
            set(Var::Local(1), load(Scalar::F32, local(0), 0x18)),
            Stmt::Eval(through.clone()),
            // The header is no field.
            set(Var::Local(2), load(Scalar::U64, local(0), 0)),
        ]
    };
    let project = settled(&[function(0x40, body())]);
    let fields = vec![
        field(8, 4, Kind::Unknown),
        field(0x10, 8, Kind::Pointer),
        field(0x18, 4, Kind::F32),
        field(0x20, 8, Kind::Pointer),
    ];
    assert_eq!(project.fields, BTreeMap::from([(MADE, fields)]));

    // A variable that is also given something else holds no object of a known type.
    let mut also = body();
    also.push(set(Var::Local(0), param(0)));
    assert!(settled(&[function(0x40, also)]).fields.is_empty());
    // Nor does a local at or after one whose address is taken.
    let mut reached = body();
    let lower = Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    reached.push(set(Var::Local(3), lower));
    assert!(settled(&[function(0x40, reached)]).fields.is_empty());
}

#[test]
fn an_offset_seen_at_two_widths_has_no_field_and_two_kinds_leave_the_width() {
    let one = function(
        0x40,
        vec![
            set(Var::Local(0), made()),
            set(Var::Local(1), load(Scalar::I32, local(0), 0x10)),
            set(Var::Local(1), load(Scalar::U8, local(0), 0x18)),
            set(Var::Local(1), load(Scalar::F32, local(0), 0x1C)),
            store(StoreKind::Ref, local(0), 0x20, param(1)),
        ],
    );
    let other = function(
        0x80,
        vec![
            set(Var::Local(0), made()),
            set(Var::Local(1), load(Scalar::U64, local(0), 0x10)),
            store(StoreKind::U8, local(0), 0x18, int(1)),
            store(StoreKind::I32, local(0), 0x1C, int(7)),
            store(StoreKind::U64, local(0), 0x20, int(7)),
        ],
    );
    let project = settled(&[one, other]);
    let fields = vec![
        field(0x18, 1, Kind::U8),
        field(0x1C, 4, Kind::F32),
        // A reference in one function and a number in the other.
        field(0x20, 8, Kind::Unknown),
    ];
    assert_eq!(project.fields.get(&MADE), Some(&fields));
}

#[test]
fn a_field_that_lies_in_a_base_type_is_the_base_types() {
    let mut project = Project::default();
    let derived = TypeFacts {
        byte_size: 24,
        base: Some(BASE),
        ..TypeFacts::default()
    };
    let base = TypeFacts {
        byte_size: 8,
        ..TypeFacts::default()
    };
    project.types.insert(MADE, derived);
    project.types.insert(BASE, base);
    let seen = vec![
        field(8, 8, Kind::Pointer),
        field(0x10, 4, Kind::Unknown),
        // Past the 24 bytes the type has: no field of it.
        field(0x20, 4, Kind::Unknown),
    ];
    project.fields.insert(MADE, seen);
    // A receiver nothing came to read is no type.
    let waited = waiting(0x40).expect("an offset this low is a key");
    project
        .fields
        .insert(waited, vec![field(0, 0, Kind::Pointer)]);

    settle(&mut project);
    let own = vec![field(0x10, 4, Kind::Unknown)];
    let inherited = vec![field(8, 8, Kind::Pointer)];
    assert_eq!(
        project.fields,
        BTreeMap::from([(MADE, own), (BASE, inherited)])
    );
    assert_eq!(project.field(MADE, 8).map(|field| field.bytes), Some(8));
}

#[test]
fn a_typed_local_no_address_handed_on_reaches_is_a_base_and_a_parameter_only_its_signature_types_is_not(
) {
    use crate::ir::VarInfo;
    use crate::project::reach::Reach;
    use crate::project::{Param, Signature};
    let mut project = Project::default();
    let facts = TypeFacts {
        byte_size: 32,
        ..TypeFacts::default()
    };
    project.types.insert(MADE, facts);
    let seen = Some(vec![field(0x10, 4, Kind::F32)]);
    let read = |project: &Project, f: &Function| {
        let mut part = Project::default();
        of_typed_function(&mut part, f, project);
        part.fields.get(&MADE).cloned()
    };

    // The address of `local_1`, handed to the function at 0x80, then a read through `local_3`.
    let callee = FunctionKey::new(PROGRAM, 0x80);
    let handed = Stmt::Eval(Expr::Call {
        callee: Callee::Local {
            at: 0x80,
            name: "func_000080".to_owned(),
        },
        args: vec![Expr::AddrOf {
            var: Var::Local(1),
            cell: 0,
        }],
        returns: Some(0),
    });
    let read_through = set(Var::Local(2), load(Scalar::F32, local(3), 0x10));
    let mut typed = function(0x20, vec![handed, read_through]);
    let mut info = VarInfo::new(Width::Cell);
    info.kind = Kind::Object(MADE.to_string());
    typed.head.vars.insert(Var::Local(3), info);
    let reaching = |bytes: u32| {
        let mut held = project.clone();
        let cells = BTreeMap::from([(
            0,
            Reach {
                bytes,
                dies: true,
                ..Reach::default()
            },
        )]);
        held.reach.insert(callee, cells);
        held
    };
    // With no reach known, the address may reach every local after it.
    assert_eq!(read(&project, &typed), None);
    // One cell from `local_1`, and two, miss `local_3`; four reach it, and so does an address nothing bounds.
    assert_eq!(read(&reaching(8), &typed), seen);
    assert_eq!(read(&reaching(16), &typed), seen);
    assert_eq!(read(&reaching(32), &typed), None);
    assert_eq!(read(&reaching(reach::UNBOUNDED), &typed), None);

    // ⚠ A parameter only the function's signature gives an object of `MADE` is none: the kinds
    // pass weighs what the calls pass with the function's own code, and its kind is the proof.
    let own = FunctionKey::new(PROGRAM, 0x30);
    let one = |kind: Kind| Param { kind, cells: 1 };
    let signature = Signature {
        params: vec![one(Kind::Object(MADE.to_string())), one(Kind::Unknown)],
        returns: 0,
        result: Kind::Unknown,
    };
    project.signatures.insert(own, signature);
    let through = function(
        0x30,
        vec![set(Var::Local(0), load(Scalar::F32, param(0), 0x10))],
    );
    assert_eq!(read(&project, &through), None);
    let mut kinded = through.clone();
    let mut info = VarInfo::new(Width::Cell);
    info.kind = Kind::Pointer;
    kinded.head.vars.insert(Var::Param(0), info);
    assert_eq!(read(&project, &kinded), None);
}

/// Stores into the fields of an object of `MADE`, one rule of the typing by stores at each offset.
fn stores() -> Vec<Stmt> {
    vec![
        set(Var::Local(0), made()),
        // One type, and null.
        store(StoreKind::Ref, local(0), 8, object(LOWER)),
        store(StoreKind::Ref, local(0), 8, int(0)),
        // Two types under one.
        store(StoreKind::Ref, local(0), 0x10, object(LOWER)),
        store(StoreKind::Ref, local(0), 0x10, object(APART)),
        // An object and what the reading proves nothing of.
        store(StoreKind::Ref, local(0), 0x18, object(LOWER)),
        store(StoreKind::Ref, local(0), 0x18, param(1)),
        // An object, and a store of what is not proved at the offset through a base of no
        // known type.
        store(StoreKind::Ref, local(0), 0x20, object(LOWER)),
        store(StoreKind::Ref, param(0), 0x20, param(1)),
        // Null alone.
        store(StoreKind::Ref, local(0), 0x28, int(0)),
    ]
}

/// The fields of `MADE` settled from `body` read twice in a project of `classes`.
fn made_fields(project: Project, body: Vec<Stmt>) -> Vec<FieldFacts> {
    let project = read_twice(project, &[function(0x40, body)]);
    project.fields.get(&MADE).cloned().unwrap_or_default()
}

/// The fields of `MADE` that [`stores`] writes, none typed.
fn untyped() -> Vec<FieldFacts> {
    [8, 0x10, 0x18, 0x20, 0x28]
        .into_iter()
        .map(|offset| field(offset, 8, Kind::Pointer))
        .collect()
}

#[test]
fn a_reference_field_every_way_into_which_is_seen_is_of_the_nearest_type_its_stores_put() {
    let of = |key: TypeKey| Kind::Object(key.to_string());
    let fields = vec![
        field(8, 8, of(LOWER)),
        field(0x10, 8, of(UPPER)),
        field(0x18, 8, Kind::Pointer),
        field(0x20, 8, Kind::Pointer),
        field(0x28, 8, Kind::Pointer),
    ];
    assert_eq!(made_fields(classes(), stores()), fields);
}

#[test]
fn an_address_of_a_field_of_an_untyped_base_handed_to_a_script_leaves_every_field_past_it_untyped()
{
    let mut lent = stores();
    let address = Expr::ByteOffset {
        addr: Box::new(param(0)),
        offset: Box::new(int(8)),
    };
    lent.push(Stmt::Eval(Expr::Call {
        callee: Callee::Local {
            at: 0x80,
            name: "func_000080".to_owned(),
        },
        args: vec![address],
        returns: Some(0),
    }));
    assert_eq!(made_fields(classes(), lent), untyped());
}

#[test]
fn bytes_copied_whole_over_a_reference_field_put_what_is_not_proved_there() {
    let mut copied = stores();
    copied.push(Stmt::StoreBytes {
        addr: local(0),
        offset: 0x10,
        bytes: 8,
        value: Expr::ZeroSlots(1),
    });
    let rows = made_fields(classes(), copied);
    let at = |offset: u32| {
        rows.iter()
            .find(|row| row.offset == offset)
            .map(|row| row.kind.clone())
    };
    assert_eq!(at(8), Some(Kind::Object(LOWER.to_string())));
    assert_eq!(at(0x10), Some(Kind::Pointer));
}

#[test]
fn a_function_that_does_not_lift_may_store_a_reference_anywhere() {
    let mut project = classes();
    unlifted_stores(&mut project, None);
    assert_eq!(made_fields(project, stores()), untyped());
}

#[test]
fn a_store_through_a_field_its_own_stores_type_is_a_way_into_the_type_that_field_holds() {
    // `MADE` holds a `LOWER` at 8, and `LOWER`'s field at 0x10 is stored through it. `OTHER`, of no
    // line of theirs, is stored a `LOWER` at 0x10 too: were the store through the field one of no
    // known type, what it stores would be one more type `OTHER`'s field may hold.
    const OTHER: TypeKey = TypeKey(0x0A0A_0000_0000_0009);
    let below = |base: TypeKey| TypeFacts {
        base: Some(base),
        byte_size: 24,
        ..TypeFacts::default()
    };
    let mut project = Project::default();
    let sized = TypeFacts {
        byte_size: 48,
        ..TypeFacts::default()
    };
    project.types.insert(MADE, sized);
    project.types.insert(UPPER, below(TypeKey(0x8000_0000)));
    project.types.insert(LOWER, below(UPPER));
    project.types.insert(APART, below(UPPER));
    project.types.insert(OTHER, below(TypeKey(0x8000_0000)));
    // A reference at 0x10 of `LOWER`, as a typed access elsewhere shows it.
    project
        .fields
        .insert(LOWER, vec![field(0x10, 8, Kind::Pointer)]);
    let through = |value: Expr| {
        vec![
            set(Var::Local(0), made()),
            store(StoreKind::Ref, local(0), 8, object(LOWER)),
            set(Var::Local(2), object(OTHER)),
            store(StoreKind::Ref, local(2), 0x10, object(LOWER)),
            // Read back into a local, and a field of what it holds stored through it.
            set(Var::Local(1), load(Scalar::U64, local(0), 8)),
            store(StoreKind::Ref, local(1), 0x10, value),
        ]
    };
    let refined = |body: Vec<Stmt>| {
        let mut project = project.clone();
        let f = function(0x40, body);
        let mut part = Project::default();
        of_function(&mut part, &f);
        absorb(&mut project, &mut part);
        settle(&mut project);
        let mut part = Project::default();
        of_typed_function(&mut part, &f, &project);
        refine(&mut project, vec![part]);
        let kind = |ty: TypeKey, offset: u32| project.field(ty, offset).map(|f| f.kind.clone());
        (kind(MADE, 8), kind(LOWER, 0x10), kind(OTHER, 0x10))
    };
    let of = |key: TypeKey| Some(Kind::Object(key.to_string()));
    assert_eq!(
        refined(through(object(APART))),
        (of(LOWER), of(APART), of(LOWER))
    );
    // What is stored there is of no proved type: that field is a reference and no more, and the
    // others are still typed.
    assert_eq!(
        refined(through(param(1))),
        (of(LOWER), Some(Kind::Pointer), of(LOWER))
    );
}

/// A project of `MADE`, an object of 48 bytes, and `LOWER` and `APART` of 24 bytes under `UPPER`, with a reference at 0x10 of `LOWER` and of the value type `VALUE`.
fn classes() -> Project {
    let below = |base: TypeKey| TypeFacts {
        base: Some(base),
        byte_size: 24,
        ..TypeFacts::default()
    };
    let mut project = Project::default();
    let sized = TypeFacts {
        byte_size: 48,
        ..TypeFacts::default()
    };
    project.types.insert(MADE, sized);
    project.types.insert(UPPER, below(TypeKey(0x8000_0000)));
    project.types.insert(LOWER, below(UPPER));
    project.types.insert(APART, below(UPPER));
    let value = TypeFacts {
        byte_size: 24,
        flags: 0x04,
        ..TypeFacts::default()
    };
    project.types.insert(VALUE, value);
    project
        .fields
        .insert(LOWER, vec![field(0x10, 8, Kind::Pointer)]);
    project
}

/// The fields of `project` settled from what `functions` show, read once alone and once with the settled project.
fn read_twice(mut project: Project, functions: &[Function]) -> Project {
    for f in functions {
        let mut part = Project::default();
        of_function(&mut part, f);
        absorb(&mut project, &mut part);
    }
    settle(&mut project);
    let mut part = Project::default();
    for f in functions {
        of_typed_function(&mut part, f, &project);
    }
    refine(&mut project, vec![part]);
    project
}

#[test]
fn a_store_through_an_untyped_base_of_null_or_of_an_object_widens_the_fields_at_its_offset() {
    let with = |stmt: Stmt| {
        let body = vec![
            set(Var::Local(0), made()),
            store(StoreKind::Ref, local(0), 8, object(LOWER)),
            stmt,
        ];
        let project = read_twice(classes(), &[function(0x40, body)]);
        project.field(MADE, 8).map(|field| field.kind.clone())
    };
    let of = |key: TypeKey| Some(Kind::Object(key.to_string()));
    assert_eq!(with(store(StoreKind::Ref, param(0), 8, int(0))), of(LOWER));
    assert_eq!(
        with(store(StoreKind::Ref, param(0), 8, object(APART))),
        of(UPPER)
    );
    assert_eq!(
        with(store(StoreKind::Ref, param(0), 8, param(1))),
        Some(Kind::Pointer)
    );
    // At another offset, a store of what is not proved leaves this field as it is.
    assert_eq!(
        with(store(StoreKind::Ref, param(0), 0x18, param(1))),
        of(LOWER)
    );
}

#[test]
fn a_field_stored_only_arrays_of_a_type_holds_them_and_an_element_read_whole_is_an_object_of_it() {
    let array = Expr::NewArray {
        ty: VmType {
            name: LOWER.to_string(),
            byte_size: 24,
            id: 9,
            flags: 0x22,
        },
        len: Box::new(int(4)),
        wrapper: "NewArray".to_owned(),
    };
    let read = Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_get_u64".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![load(Scalar::U64, local(0), 8), int(0)],
        returns: Some(1),
    };
    let body = vec![
        set(Var::Local(0), made()),
        store(StoreKind::Ref, local(0), 8, array),
        // An element read whole, and a field of it stored through it.
        set(Var::Local(1), read),
        store(StoreKind::Ref, local(1), 0x10, object(APART)),
    ];
    let project = read_twice(classes(), &[function(0x40, body)]);
    let kind = |ty: TypeKey, offset: u32| project.field(ty, offset).map(|f| f.kind.clone());
    let held = Kind::Array(Box::new(Kind::Object(LOWER.to_string())));
    assert_eq!(kind(MADE, 8), Some(held));
    assert_eq!(kind(LOWER, 0x10), Some(Kind::Object(APART.to_string())));
}

/// An object of `MADE` stored a `LOWER` at 8, and the address of that field handed to `callee`.
fn handed_to(callee: Callee) -> Vec<Stmt> {
    vec![
        set(Var::Local(0), made()),
        store(StoreKind::Ref, local(0), 8, object(LOWER)),
        Stmt::Eval(Expr::Call {
            callee,
            args: vec![Expr::ByteOffset {
                addr: Box::new(local(0)),
                offset: Box::new(int(8)),
            }],
            returns: Some(0),
        }),
    ]
}

#[test]
fn an_address_of_a_field_handed_to_a_native_is_no_way_into_it_and_one_handed_to_a_script_is() {
    let native = Callee::Native {
        namespace: None,
        name: "NATIVE".to_owned(),
        hash: 1,
        rva: 0,
    };
    let script = Callee::Local {
        at: 0x90,
        name: "func_000090".to_owned(),
    };
    let kind = |body: Vec<Stmt>| {
        let rows = made_fields(classes(), body);
        rows.first().map(|row| row.kind.clone())
    };
    assert_eq!(
        kind(handed_to(native)),
        Some(Kind::Object(LOWER.to_string()))
    );
    assert_eq!(kind(handed_to(script)), Some(Kind::Pointer));
}

#[test]
fn a_store_through_a_value_types_receiver_is_no_way_into_a_classs_field() {
    use crate::class::Role;
    use crate::project::Member;
    let body = vec![
        set(Var::Local(0), made()),
        store(StoreKind::Ref, local(0), 8, object(LOWER)),
    ];
    // A member of the value type that stores what is not proved at 8 of its value.
    let member = function(0x80, vec![store(StoreKind::Ref, param(0), 8, param(1))]);
    let mut project = classes();
    let owner = Member {
        owner: VALUE,
        role: Role::Method,
        is_static: false,
        slot: None,
    };
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x80), owner);
    let project = read_twice(project, &[function(0x40, body), member]);
    let of = Some(Kind::Object(LOWER.to_string()));
    assert_eq!(project.field(MADE, 8).map(|f| f.kind.clone()), of);
}

/// The kind of `MADE`'s field at 8, stored a `LOWER` through a typed base, where `other` is read the second time with the settled project as `read` does it.
fn lent_by(other: Function, read: fn(&mut Project, &Function, &Project)) -> Option<Kind> {
    let typed = function(
        0x40,
        vec![
            set(Var::Local(0), made()),
            store(StoreKind::Ref, local(0), 8, object(LOWER)),
        ],
    );
    let mut project = classes();
    for f in [&typed, &other] {
        let mut part = Project::default();
        of_function(&mut part, f);
        absorb(&mut project, &mut part);
    }
    settle(&mut project);
    let mut part = Project::default();
    of_typed_function(&mut part, &typed, &project);
    read(&mut part, &other, &project);
    refine(&mut project, vec![part]);
    project.field(MADE, 8).map(|f| f.kind.clone())
}

/// The address of the field at 8 of what `p0` refers to.
fn address_of_p0_f8() -> Expr {
    Expr::ByteOffset {
        addr: Box::new(param(0)),
        offset: Box::new(int(8)),
    }
}

/// A call of a script's function handed the address of the field at 8 of what `p0` refers to.
fn lending_call() -> Expr {
    Expr::Call {
        callee: Callee::Local {
            at: 0x90,
            name: "func_000090".to_owned(),
        },
        args: vec![address_of_p0_f8()],
        returns: Some(1),
    }
}

#[test]
fn an_address_of_a_field_handed_on_in_a_test_or_a_returned_value_is_lent_as_one_in_a_statement_is()
{
    let read: fn(&mut Project, &Function, &Project) = of_typed_function;
    let statement = function(0x50, vec![Stmt::Eval(lending_call())]);
    assert_eq!(lent_by(statement, read), Some(Kind::Pointer));
    let mut returned = function(0x50, Vec::new());
    returned.cfg.blocks[0].term = Terminator::Return(Some(lending_call()));
    assert_eq!(lent_by(returned, read), Some(Kind::Pointer));
    // The address itself handed back to the caller.
    let mut handed_back = function(0x50, Vec::new());
    handed_back.cfg.blocks[0].term = Terminator::Return(Some(address_of_p0_f8()));
    assert_eq!(lent_by(handed_back, read), Some(Kind::Pointer));
    let mut tested = function(0x50, Vec::new());
    tested.cfg.blocks[0].term = Terminator::Branch {
        cond: lending_call(),
        then: 0,
        els: 0,
    };
    assert_eq!(lent_by(tested, read), Some(Kind::Pointer));
    // A return that lends nothing leaves the field typed.
    let mut plain = function(0x50, Vec::new());
    plain.cfg.blocks[0].term = Terminator::Return(Some(load(Scalar::U64, param(0), 8)));
    assert_eq!(lent_by(plain, read), Some(Kind::Object(LOWER.to_string())));
}

#[test]
fn a_function_left_out_for_its_fault_handler_lends_every_address_it_hands_on() {
    let left_out = |part: &mut Project, f: &Function, _: &Project| unread_stores(part, f);
    let lends = function(0x50, vec![Stmt::Eval(lending_call())]);
    assert_eq!(lent_by(lends, left_out), Some(Kind::Pointer));
    let mut returns = function(0x50, Vec::new());
    returns.cfg.blocks[0].term = Terminator::Return(Some(lending_call()));
    assert_eq!(lent_by(returns, left_out), Some(Kind::Pointer));
    // One that loads through the field and hands on nothing leaves it typed.
    let reads = function(
        0x50,
        vec![set(Var::Local(1), load(Scalar::U64, param(0), 8))],
    );
    assert_eq!(
        lent_by(reads, left_out),
        Some(Kind::Object(LOWER.to_string()))
    );
}

#[test]
fn code_that_does_not_lift_stores_at_its_offsets_and_anywhere_once_it_moves_an_address() {
    use crate::opcode::Op;
    let body = || {
        vec![
            set(Var::Local(0), made()),
            store(StoreKind::Ref, local(0), 8, object(LOWER)),
        ]
    };
    let kind = |ops: &[Op]| {
        let mut project = classes();
        unlifted_stores(&mut project, Some(ops));
        let rows = made_fields(project, body());
        rows.iter()
            .find(|row| row.offset == 8)
            .map(|row| row.kind.clone())
    };
    let at = |offset: u32| Op::Store {
        kind: StoreKind::Ref,
        offset,
    };
    assert_eq!(kind(&[at(0x18)]), Some(Kind::Object(LOWER.to_string())));
    assert_eq!(kind(&[at(8)]), Some(Kind::Pointer));
    // ⚠ An address moved may be handed on whatever the code stores.
    assert_eq!(kind(&[Op::ByteOffset]), Some(Kind::Pointer));
}

#[test]
fn a_typed_store_through_an_untyped_base_at_an_offset_no_constant_gives_widens_every_field() {
    let body = vec![
        set(Var::Local(0), made()),
        store(StoreKind::Ref, local(0), 8, object(LOWER)),
        store(
            StoreKind::Ref,
            Expr::ByteOffset {
                addr: Box::new(param(0)),
                offset: Box::new(local(1)),
            },
            0,
            object(APART),
        ),
    ];
    let rows = made_fields(classes(), body);
    let kind = rows.iter().find(|r| r.offset == 8).map(|r| r.kind.clone());
    assert_eq!(kind, Some(Kind::Object(UPPER.to_string())));
}

#[test]
fn the_join_of_an_interface_and_a_class_that_implements_it_is_the_interface_in_either_order() {
    // ⚠ The class's key is the lower: what a field is put is joined in the order of the keys.
    const IFACE: TypeKey = TypeKey(0x0A0A_0000_0000_0012);
    const CLASS: TypeKey = TypeKey(0x0A0A_0000_0000_0011);
    let mut project = classes();
    project.types.insert(IFACE, TypeFacts::default());
    let class = TypeFacts {
        byte_size: 24,
        base: Some(TypeKey(0x8000_0000)),
        interfaces: vec![IFACE],
        ..TypeFacts::default()
    };
    project.types.insert(CLASS, class);
    let kind = |a: TypeKey, b: TypeKey| {
        let body = vec![
            set(Var::Local(0), made()),
            store(StoreKind::Ref, local(0), 8, object(a)),
            store(StoreKind::Ref, local(0), 8, object(b)),
        ];
        let rows = made_fields(project.clone(), body);
        rows.iter().find(|r| r.offset == 8).map(|r| r.kind.clone())
    };
    let interface = Some(Kind::Object(IFACE.to_string()));
    assert_eq!(kind(IFACE, CLASS), interface);
    assert_eq!(kind(CLASS, IFACE), interface);
}

#[test]
fn a_parameter_typed_after_the_fields_are_settled_is_a_base_the_next_settling_reads() {
    use crate::project::{Param, Signature};
    let typed = function(
        0x40,
        vec![
            set(Var::Local(0), made()),
            store(StoreKind::Ref, local(0), 8, object(LOWER)),
        ],
    );
    // What is not proved stored at 8 of what `p0` refers to.
    let other = function(0x50, vec![store(StoreKind::Ref, param(0), 8, param(1))]);
    let mut project = read_twice(classes(), &[typed, other]);
    assert_eq!(
        project.field(MADE, 8).map(|f| f.kind.clone()),
        Some(Kind::Pointer)
    );
    // `p0` is proved an `APART` as the calls would type it: the store is into `APART`'s field.
    let signature = Signature {
        params: vec![
            Param {
                kind: Kind::Object(APART.to_string()),
                cells: 1,
            },
            Param {
                kind: Kind::Unknown,
                cells: 1,
            },
        ],
        ..Signature::default()
    };
    (project.signatures).insert(FunctionKey::new(PROGRAM, 0x50), signature);
    settle_again(&mut project);
    assert_eq!(
        project.field(MADE, 8).map(|f| f.kind.clone()),
        Some(Kind::Object(LOWER.to_string()))
    );
}

#[test]
fn a_program_left_unread_undoes_what_the_stores_typed() {
    use crate::project::index;
    let body = vec![
        set(Var::Local(0), made()),
        store(StoreKind::Ref, local(0), 8, object(LOWER)),
    ];
    let kind = |project: &Project| project.field(MADE, 8).map(|f| f.kind.clone());
    let project = read_twice(classes(), &[function(0x40, body.clone())]);
    assert_eq!(kind(&project), Some(Kind::Object(LOWER.to_string())));
    // An entry that did not read may store anything into any field, from the start.
    let mut unread = classes();
    absorb(&mut unread, &mut index::unread_entry(&[1]));
    let mut project = read_twice(unread, &[function(0x40, body)]);
    assert_eq!(kind(&project), Some(Kind::Pointer));
    index::left_unread(&mut project);
    assert_eq!(kind(&project), Some(Kind::Pointer));
}

/// A generic instance `HOLDER` of `GENERIC` over `arguments`, with a reference at 8 calls name `UPPER`, and the field at 0x20 of what that reference holds read through it, with `also` after.
fn reached_through_instance(arguments: Vec<TypeKey>, also: Vec<Stmt>) -> Project {
    const GENERIC: TypeKey = TypeKey(0x0A0A_0000_0000_0021);
    let mut project = classes();
    let holder = TypeFacts {
        byte_size: 8,
        base: Some(TypeKey(0x8000_0000)),
        generic: Some((GENERIC, arguments)),
        ..TypeFacts::default()
    };
    project.types.insert(HOLDER, holder);
    // `LOWER` holds 24 bytes past its header and `BIGGER`, under `UPPER` too, 48.
    let bigger = TypeFacts {
        base: Some(UPPER),
        byte_size: 48,
        ..TypeFacts::default()
    };
    project.types.insert(BIGGER, bigger.clone());
    project.types.insert(BIGGER_TOO, bigger);
    let below = TypeFacts {
        base: Some(BIGGER),
        byte_size: 56,
        ..TypeFacts::default()
    };
    project.types.insert(BELOW_BIGGER, below);
    project.types.insert(LARGEST, bigger_still());
    let called = field(8, 8, Kind::Object(UPPER.to_string()));
    project.fields.insert(HOLDER, vec![called]);
    let made = Expr::NewObject(VmType {
        name: HOLDER.to_string(),
        byte_size: 8,
        id: 11,
        flags: 0x22,
    });
    let mut body = vec![
        set(Var::Local(0), made),
        set(
            Var::Local(1),
            load(Scalar::I32, load(Scalar::U64, local(0), 8), 0x30),
        ),
    ];
    body.extend(also);
    read_thrice(project, &[function(0x40, body)])
}

/// [`read_twice`], and read once more with the project so settled, as the export reads every program again.
fn read_thrice(project: Project, functions: &[Function]) -> Project {
    let mut project = read_twice(project, functions);
    let mut part = Project::default();
    for f in functions {
        of_typed_function(&mut part, f, &project);
    }
    refine(&mut project, vec![part]);
    project
}

const HOLDER: TypeKey = TypeKey(0x0A0A_0000_0000_0022);
const BIGGER: TypeKey = TypeKey(0x0A0A_0000_0000_0023);
const LARGEST: TypeKey = TypeKey(0x0A0A_0000_0000_0024);

/// A type of 64 bytes past its header that derives from nothing a test's calls name.
fn bigger_still() -> TypeFacts {
    TypeFacts {
        base: Some(TypeKey(0x8000_0000)),
        byte_size: 64,
        ..TypeFacts::default()
    }
}

#[test]
fn a_field_of_a_generic_instance_reached_past_the_type_its_calls_name_holds_the_argument_that_holds_the_bytes(
) {
    let kind = |project: &Project, ty: TypeKey, offset: u32| {
        project.field(ty, offset).map(|f| (f.bytes, f.kind.clone()))
    };
    // `LOWER` is too small for 0x30, and `LARGEST` is no `UPPER`: `BIGGER` alone holds it.
    let project = reached_through_instance(vec![LOWER, BIGGER, LARGEST], Vec::new());
    assert_eq!(
        kind(&project, HOLDER, 8),
        Some((8, Kind::Object(BIGGER.to_string())))
    );
    assert_eq!(kind(&project, BIGGER, 0x30), Some((4, Kind::Unknown)));
    // A type between the argument and `UPPER` that holds the bytes too may be what the generic
    // declares the field: the field is of the least derived such type.
    let middle = reached_through_instance(vec![BELOW_BIGGER], Vec::new());
    assert_eq!(
        kind(&middle, HOLDER, 8),
        Some((8, Kind::Object(BIGGER.to_string())))
    );
    // Two arguments that each would do say nothing of which.
    let project = reached_through_instance(vec![BIGGER, BIGGER_TOO], Vec::new());
    assert_eq!(
        kind(&project, HOLDER, 8),
        Some((8, Kind::Object(UPPER.to_string())))
    );
    // An object stored there that is no `BIGGER`.
    let stored = store(StoreKind::Ref, local(0), 8, object(LOWER));
    let project = reached_through_instance(vec![BIGGER], vec![stored]);
    assert_eq!(
        kind(&project, HOLDER, 8),
        Some((8, Kind::Object(UPPER.to_string())))
    );
    assert_eq!(kind(&project, BIGGER, 0x30), None);
}

const BIGGER_TOO: TypeKey = TypeKey(0x0A0A_0000_0000_0025);
const BELOW_BIGGER: TypeKey = TypeKey(0x0A0A_0000_0000_0026);

#[test]
fn a_field_of_a_generic_instance_every_access_through_which_fits_the_type_its_calls_name_keeps_it()
{
    let mut project = classes();
    let holder = TypeFacts {
        byte_size: 8,
        base: Some(TypeKey(0x8000_0000)),
        generic: Some((TypeKey(0x0A0A_0000_0000_0021), vec![LOWER])),
        ..TypeFacts::default()
    };
    project.types.insert(HOLDER, holder);
    project
        .fields
        .insert(HOLDER, vec![field(8, 8, Kind::Object(UPPER.to_string()))]);
    let made = Expr::NewObject(VmType {
        name: HOLDER.to_string(),
        byte_size: 8,
        id: 11,
        flags: 0x22,
    });
    let body = vec![
        set(Var::Local(0), made),
        set(
            Var::Local(1),
            load(Scalar::I32, load(Scalar::U64, local(0), 8), 0x10),
        ),
    ];
    let project = read_twice(project, &[function(0x40, body)]);
    assert_eq!(
        project.field(HOLDER, 8).map(|f| f.kind.clone()),
        Some(Kind::Object(UPPER.to_string()))
    );
}

/// `MADE`'s field at 8 stored `objects` through a typed base and what is not proved through an untyped one, and `reached` read through it: its kind, and the row of what is reached, as the type the field holds declares it.
fn reached_through_untyped(
    objects: &[TypeKey],
    reached: Option<u32>,
) -> (Option<Kind>, Option<FieldFacts>) {
    let mut body = vec![set(Var::Local(0), made())];
    for object_of in objects {
        body.push(store(StoreKind::Ref, local(0), 8, object(*object_of)));
    }
    body.push(store(StoreKind::Ref, param(0), 8, param(1)));
    if let Some(at) = reached {
        let read = load(Scalar::I32, load(Scalar::U64, local(0), 8), at);
        body.push(set(Var::Local(1), read));
    }
    let project = read_thrice(classes(), &[function(0x40, body)]);
    let kind = project.field(MADE, 8).map(|f| f.kind.clone());
    let held = match &kind {
        Some(Kind::Object(name)) => TypeKey::of_name(name),
        _ => None,
    };
    let row = held
        .zip(reached)
        .and_then(|(ty, at)| project.field(ty, at).cloned());
    (kind, row)
}

#[test]
fn a_reference_field_no_call_or_way_in_types_holds_the_least_type_above_what_is_stored_that_holds_what_is_reached(
) {
    let upper = Some(Kind::Object(UPPER.to_string()));
    // `LOWER` holds 0x18 and so does `UPPER` above it, and nothing above that.
    let (kind, row) = reached_through_untyped(&[LOWER], Some(0x18));
    assert_eq!(kind, upper);
    assert_eq!(row, Some(field(0x18, 4, Kind::Unknown)));
    let (kind, _) = reached_through_untyped(&[LOWER, APART], Some(0x18));
    assert_eq!(kind, upper);
    // Bytes `LOWER` does not hold, nothing reached, nothing stored.
    assert_eq!(
        reached_through_untyped(&[LOWER], Some(0x30)),
        (Some(Kind::Pointer), None)
    );
    assert_eq!(
        reached_through_untyped(&[LOWER], None),
        (Some(Kind::Pointer), None)
    );
    assert_eq!(
        reached_through_untyped(&[], Some(0x18)).0,
        Some(Kind::Pointer)
    );
}

#[test]
fn a_call_whose_result_the_project_types_stores_an_object_of_that_type_for_what_is_reached_through_the_field(
) {
    use crate::project::Signature;
    // `func_000090` hands back a `LOWER`, as its signature proves, and that is what `MADE`'s
    // field at 8 is stored; what is not proved is stored there too, through no known type.
    let call = Expr::Call {
        callee: Callee::Local {
            at: 0x90,
            name: "func_000090".to_owned(),
        },
        args: Vec::new(),
        returns: Some(1),
    };
    let body = |value: Expr| {
        vec![
            set(Var::Local(0), made()),
            store(StoreKind::Ref, local(0), 8, value),
            store(StoreKind::Ref, param(0), 8, param(1)),
            set(
                Var::Local(1),
                load(Scalar::I32, load(Scalar::U64, local(0), 8), 0x18),
            ),
        ]
    };
    let kind = |result: Kind| {
        let mut project = classes();
        let signature = Signature {
            params: Vec::new(),
            returns: 1,
            result,
        };
        (project.signatures).insert(FunctionKey::new(PROGRAM, 0x90), signature);
        let project = read_thrice(project, &[function(0x40, body(call.clone()))]);
        project.field(MADE, 8).map(|f| f.kind.clone())
    };
    assert_eq!(
        kind(Kind::Object(LOWER.to_string())),
        Some(Kind::Object(UPPER.to_string()))
    );
    // A result of no proved type says nothing of what the field holds.
    assert_eq!(kind(Kind::Pointer), Some(Kind::Pointer));
}

/// A call of the function at `at` handed `args`.
fn call_of(at: u32, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Local {
            at,
            name: format!("func_{at:06X}"),
        },
        args,
        returns: Some(0),
    }
}

/// `MADE`'s field at 8 stored a `LOWER` through a typed base and what is not proved through an untyped one, then `after` in the same function, and `others` beside: the field's kind.
fn reached_elsewhere(after: Vec<Stmt>, others: Vec<Function>) -> Option<Kind> {
    let mut body = vec![
        set(Var::Local(0), made()),
        store(StoreKind::Ref, local(0), 8, object(LOWER)),
        store(StoreKind::Ref, param(0), 8, param(1)),
    ];
    body.extend(after);
    let mut functions = vec![function(0x40, body)];
    functions.extend(others);
    let project = read_thrice(classes(), &functions);
    project.field(MADE, 8).map(|f| f.kind.clone())
}

#[test]
fn what_a_function_reaches_through_a_parameter_a_field_is_handed_to_is_reached_through_the_field() {
    let upper = Some(Kind::Object(UPPER.to_string()));
    let handed = || Stmt::Eval(call_of(0x90, vec![load(Scalar::U64, local(0), 8)]));
    let reads = |at: u32| {
        function(
            0x90,
            vec![set(Var::Local(1), load(Scalar::I32, param(0), at))],
        )
    };
    assert_eq!(reached_elsewhere(vec![handed()], vec![reads(0x18)]), upper);
    // Bytes `LOWER` does not hold.
    assert_eq!(
        reached_elsewhere(vec![handed()], vec![reads(0x30)]),
        Some(Kind::Pointer)
    );
    // Handed on whole to another function, which reaches through it.
    let on = function(0x50, vec![Stmt::Eval(call_of(0x90, vec![param(0)]))]);
    let first = Stmt::Eval(call_of(0x50, vec![load(Scalar::U64, local(0), 8)]));
    assert_eq!(reached_elsewhere(vec![first], vec![on, reads(0x18)]), upper);
    // A parameter the function changes before it reaches through it says nothing of the field.
    let changed = function(
        0x90,
        vec![
            set(Var::Param(0), param(1)),
            set(Var::Local(1), load(Scalar::I32, param(0), 0x18)),
        ],
    );
    assert_eq!(
        reached_elsewhere(vec![handed()], vec![changed]),
        Some(Kind::Pointer)
    );
}

#[test]
fn what_is_reached_through_a_variable_assigned_a_field_once_is_reached_through_the_field() {
    let copy = || set(Var::Local(2), load(Scalar::U64, local(0), 8));
    let read = || set(Var::Local(1), load(Scalar::I32, local(2), 0x18));
    let call = || Stmt::Eval(call_of(0x90, vec![local(2)]));
    assert_eq!(
        reached_elsewhere(vec![copy(), read(), call()], Vec::new()),
        Some(Kind::Object(UPPER.to_string()))
    );
    // Assigned twice, it may hold something else when it is read through.
    let again = set(Var::Local(2), param(1));
    assert_eq!(
        reached_elsewhere(vec![copy(), again, read(), call()], Vec::new()),
        Some(Kind::Pointer)
    );
}

#[test]
fn bool_property_getter_and_setter_unstick_truths_on_refine() {
    use crate::class::Role;
    use crate::ir::VarInfo;
    use crate::project::{Member, Signature};

    let mut getter = function(0x40, Vec::new());
    getter.head.params = 1;
    getter.head.returns = Returns::Cell;
    getter.cfg.blocks[0].term = Terminator::Return(Some(load(Scalar::U8, param(0), 0x10)));

    let setter = function(0x50, vec![store(StoreKind::U8, param(0), 0x10, param(1))]);

    let mut project = classes();
    // Reading 0 (no Pass::Kinds, no settled signatures): both getter and setter poison `truths`.
    let receiver = field(0, 0, Kind::Object(MADE.to_string()));
    for f in [&getter, &setter] {
        let mut part = Project::default();
        if let Some(key) = waiting(f.head.at) {
            part.fields.insert(key, vec![receiver.clone()]);
        }
        of_function(&mut part, f);
        absorb(&mut project, &mut part);
    }
    settle(&mut project);
    assert_eq!(
        project.field(MADE, 0x10).map(|f| f.kind.clone()),
        Some(Kind::U8)
    );
    assert_eq!(project.rows.truths.get(&(MADE, 0x10)), Some(&false));

    // Reading 1: members, getter's `bool` return signature, and setter's `bool` parameter are known.
    let member = Member {
        owner: MADE,
        role: Role::Method,
        is_static: false,
        slot: None,
    };
    let getter_key = FunctionKey::new(PROGRAM, 0x40);
    let setter_key = FunctionKey::new(PROGRAM, 0x50);
    project.members.insert(getter_key, member.clone());
    project.members.insert(setter_key, member);
    project.signatures.insert(
        getter_key,
        Signature {
            params: vec![Param {
                kind: Kind::Object(MADE.to_string()),
                cells: 1,
            }],
            returns: 1,
            result: Kind::Bool,
        },
    );
    let mut setter_typed = setter;
    let mut bool_param = VarInfo::new(Width::Cell);
    bool_param.kind = Kind::Bool;
    setter_typed.head.vars.insert(Var::Param(1), bool_param);

    let mut part = Project::default();
    of_typed_function(&mut part, &getter, &project);
    of_typed_function(&mut part, &setter_typed, &project);
    refine(&mut project, vec![part]);
    assert_eq!(
        project.field(MADE, 0x10).map(|f| f.kind.clone()),
        Some(Kind::Bool)
    );

    // Re-settling with no new parts preserves the unstuck truths.
    refine(&mut project, Vec::new());
    assert_eq!(
        project.field(MADE, 0x10).map(|f| f.kind.clone()),
        Some(Kind::Bool)
    );
}

#[test]
fn bool_call_result_eq_one_and_bool_copy_do_not_poison_bool_field() {
    use crate::project::Signature;

    let is_ready = Expr::Call {
        callee: Callee::Local {
            at: 0x90,
            name: "IsReady".to_owned(),
        },
        args: Vec::new(),
        returns: Some(1),
    };
    let mut first = function(
        0x40,
        vec![
            set(Var::Local(0), made()),
            store(StoreKind::U8, local(0), 0x10, is_ready.clone()),
            Stmt::Eval(Expr::binary(
                BinOp::Eq,
                load(Scalar::U8, local(0), 0x10),
                int(1),
            )),
            Stmt::Eval(call_of(0xA0, vec![load(Scalar::U8, local(0), 0x10)])),
            store(StoreKind::U8, local(0), 0x12, is_ready),
            Stmt::Eval(Expr::binary(
                BinOp::Eq,
                load(Scalar::U8, local(0), 0x12),
                int(2),
            )),
        ],
    );
    first.cfg.blocks[0].term = Terminator::Branch {
        cond: load(Scalar::U8, local(0), 0x10),
        then: 0,
        els: 0,
    };

    let mut project = classes();
    project.signatures.insert(
        FunctionKey::new(PROGRAM, 0x90),
        Signature {
            params: Vec::new(),
            returns: 1,
            result: Kind::Bool,
        },
    );
    project.signatures.insert(
        FunctionKey::new(PROGRAM, 0xA0),
        Signature {
            params: vec![Param {
                kind: Kind::Bool,
                cells: 1,
            }],
            returns: 0,
            result: Kind::Unknown,
        },
    );
    let mut project = read_twice(project, &[first.clone()]);
    assert_eq!(
        project.field(MADE, 0x10).map(|f| f.kind.clone()),
        Some(Kind::Bool)
    );
    assert_eq!(
        project.field(MADE, 0x12).map(|f| f.kind.clone()),
        Some(Kind::U8)
    );

    // Copying a settled `bool` field (`f_11 = f_10`) and selecting on `f_11` keeps both `bool`.
    let copy = function(
        0x50,
        vec![
            set(Var::Local(0), made()),
            store(
                StoreKind::U8,
                local(0),
                0x11,
                load(Scalar::U8, local(0), 0x10),
            ),
            Stmt::Eval(Expr::Select {
                cond: Box::new(load(Scalar::U8, local(0), 0x11)),
                then: Box::new(int(1)),
                els: Box::new(int(0)),
            }),
        ],
    );
    let mut part = Project::default();
    of_typed_function(&mut part, &first, &project);
    of_typed_function(&mut part, &copy, &project);
    refine(&mut project, vec![part]);
    assert_eq!(
        project.field(MADE, 0x10).map(|f| f.kind.clone()),
        Some(Kind::Bool)
    );
    assert_eq!(
        project.field(MADE, 0x11).map(|f| f.kind.clone()),
        Some(Kind::Bool)
    );
}

#[test]
fn apply_stated_fields_upgrades_u8_byte_field_to_bool_unless_non_bool_numeric() {
    let body = vec![
        set(Var::Local(0), made()),
        // Plain U8 load (not tested) with no non-bool numeric evidence.
        set(Var::Local(1), load(Scalar::U8, local(0), 0x10)),
        // U8 field stored constant > 1.
        set(Var::Local(1), load(Scalar::U8, local(0), 0x11)),
        store(StoreKind::U8, local(0), 0x11, int(5)),
        // U8 field used in arithmetic.
        set(
            Var::Local(1),
            Expr::binary(BinOp::Add, load(Scalar::U8, local(0), 0x12), int(1)),
        ),
        // Signed I8 load.
        set(Var::Local(1), load(Scalar::I8, local(0), 0x13)),
    ];
    let mut project = read_twice(classes(), &[function(0x40, body)]);
    assert_eq!(
        project.field(MADE, 0x10).map(|f| f.kind.clone()),
        Some(Kind::U8)
    );
    for offset in [0x10, 0x11, 0x12, 0x13] {
        project
            .rows
            .stated_signs
            .insert((MADE, offset), Some(Kind::Bool));
    }
    apply_stated_fields(&mut project);
    assert_eq!(
        project.field(MADE, 0x10).map(|f| f.kind.clone()),
        Some(Kind::Bool)
    );
    assert!(project
        .stated
        .fields
        .get(&MADE)
        .is_some_and(|offs| offs.contains(&0x10)));
    for (offset, expected) in [(0x11, Kind::U8), (0x12, Kind::U8), (0x13, Kind::I8)] {
        assert_eq!(
            project.field(MADE, offset).map(|f| f.kind.clone()),
            Some(expected)
        );
        assert!(!project
            .stated
            .fields
            .get(&MADE)
            .is_some_and(|offs| offs.contains(&offset)));
    }
}

const UPPER: TypeKey = TypeKey(0x0A0A_0000_0000_0001);

const LOWER: TypeKey = TypeKey(0x0A0A_0000_0000_0002);

const APART: TypeKey = TypeKey(0x0A0A_0000_0000_0003);

const VALUE: TypeKey = TypeKey(0x0A0A_0000_0000_0005);

/// An object of the type `key`.
fn object(key: TypeKey) -> Expr {
    Expr::NewObject(VmType {
        name: key.to_string(),
        byte_size: 24,
        id: 9,
        flags: 0x22,
    })
}

#[test]
fn delegate_fields_settle_to_system_delegate_and_degrade_on_script_class_conflict() {
    let named_delegate = Expr::NewObject(VmType {
        name: "System.Delegate".to_owned(),
        byte_size: 48,
        id: 0x8000_000B,
        flags: 0x000C_2000,
    });
    let builtin_delegate = Expr::NewObject(VmType {
        name: "type_8000000B".to_owned(),
        byte_size: 48,
        id: 0x8000_000B,
        flags: 0x000C_2000,
    });
    let ctor_call = Expr::Call {
        callee: Callee::Builtin {
            path: "type_8000000B.Method_0".to_owned(),
            ty: 0x0B,
            method: 0,
        },
        args: vec![
            local(1),
            param(0),
            Expr::FunctionRef {
                program: PROGRAM,
                at: 0x200,
            },
        ],
        returns: Some(0),
    };
    let combine = Expr::Call {
        callee: Callee::Builtin {
            path: "System.Delegate.Combine".to_owned(),
            ty: 0x0B,
            method: 1,
        },
        args: vec![load(Scalar::U64, local(0), 0x18), local(1)],
        returns: Some(1),
    };
    let compare_exchange = Expr::Call {
        callee: Callee::Builtin {
            path: "System.Threading.Interlocked.CompareExchange".to_owned(),
            ty: 0x0C,
            method: 2,
        },
        args: vec![
            Expr::ByteOffset {
                addr: Box::new(local(0)),
                offset: Box::new(int(0x20)),
            },
            combine,
            load(Scalar::U64, local(0), 0x20),
        ],
        returns: Some(1),
    };
    let invoke = Expr::Call {
        callee: Callee::Intrinsic {
            name: "invoke_delegate".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![load(Scalar::U64, local(0), 0x28)],
        returns: Some(0),
    };
    let body = vec![
        set(Var::Local(0), made()),
        // f_8: named `System.Delegate` store.
        store(StoreKind::Ref, local(0), 8, named_delegate.clone()),
        // f_10: unnamed builtin delegate proved structurally via Ctor + FunctionRef.
        set(Var::Local(1), builtin_delegate),
        Stmt::Eval(ctor_call),
        store(StoreKind::Ref, local(0), 0x10, local(1)),
        // f_18: passed to `Delegate.Combine`; f_20: updated via `CompareExchange` with a delegate.
        Stmt::Eval(compare_exchange),
        // f_28: invoked via `invoke_delegate`.
        Stmt::Eval(invoke),
        // f_30: conflict between delegate and script class -> stays `Kind::Pointer`.
        store(StoreKind::Ref, local(0), 0x30, named_delegate),
        store(StoreKind::Ref, local(0), 0x30, object(LOWER)),
    ];
    let project = read_twice(classes(), &[function(0x40, body)]);
    let del = Some(Kind::Object("System.Delegate".to_owned()));
    let kind = |offset: u32| project.field(MADE, offset).map(|f| f.kind.clone());
    assert_eq!(kind(8), del);
    assert_eq!(kind(0x10), del);
    assert_eq!(kind(0x18), del);
    assert_eq!(kind(0x20), del);
    assert_eq!(kind(0x28), del);
    assert_eq!(kind(0x30), Some(Kind::Pointer));
}

#[test]
fn managed_reference_fields_promote_to_system_object_only_when_never_raw_dereferenced() {
    use crate::project::Signature;

    const OTHER: TypeKey = TypeKey(0x0A0A_0000_0000_0099);
    let mut base_project = classes();
    base_project.types.insert(
        OTHER,
        TypeFacts {
            byte_size: 24,
            base: Some(TypeKey(0x8000_0000)),
            ..TypeFacts::default()
        },
    );
    // `func_000090(void* p0)` expects a raw pointer.
    base_project.signatures.insert(
        FunctionKey::new(PROGRAM, 0x90),
        Signature {
            params: vec![Param {
                kind: Kind::Pointer,
                cells: 1,
            }],
            returns: 0,
            result: Kind::Unknown,
        },
    );

    let body = vec![
        set(Var::Local(0), made()),
        // f_8: conflicting unrelated script classes, never raw-dereferenced -> `System.Object`.
        store(StoreKind::Ref, local(0), 8, object(LOWER)),
        store(StoreKind::Ref, local(0), 8, object(OTHER)),
        // f_10: `StoreKind::Ref` of unknown param, never raw-dereferenced -> `System.Object`.
        store(StoreKind::Ref, local(0), 0x10, param(1)),
        // f_18: directly raw-dereferenced via Load -> must stay `Kind::Pointer`.
        store(StoreKind::Ref, local(0), 0x18, param(1)),
        set(
            Var::Local(1),
            load(Scalar::I32, load(Scalar::U64, local(0), 0x18), 0x10),
        ),
        // f_20: raw-dereferenced through a local copy -> must stay `Kind::Pointer`.
        store(StoreKind::Ref, local(0), 0x20, param(1)),
        set(Var::Local(2), load(Scalar::U64, local(0), 0x20)),
        store(StoreKind::I32, local(2), 8, int(1)),
        // f_28: stored a raw stack address -> must stay `Kind::Pointer`.
        store(
            StoreKind::Ref,
            local(0),
            0x28,
            Expr::AddrOf {
                var: Var::Local(3),
                cell: 0,
            },
        ),
        // f_30: passed to a callee taking `void*` (`Kind::Pointer`) -> must stay `Kind::Pointer`.
        store(StoreKind::Ref, local(0), 0x30, param(1)),
        Stmt::Eval(call_of(0x90, vec![load(Scalar::U64, local(0), 0x30)])),
    ];
    let mut project = read_twice(base_project, &[function(0x40, body)]);
    apply_stated_fields(&mut project);
    let obj = Some(Kind::Object("System.Object".to_owned()));
    let kind = |offset: u32| project.field(MADE, offset).map(|f| f.kind.clone());
    assert_eq!(kind(8), obj);
    assert_eq!(kind(0x10), obj);
    assert_eq!(kind(0x18), Some(Kind::Pointer));
    assert_eq!(kind(0x20), Some(Kind::Pointer));
    assert_eq!(kind(0x28), Some(Kind::Pointer));
    assert_eq!(kind(0x30), Some(Kind::Pointer));
}

#[test]
fn concrete_array_fields_settle_from_new_array_and_array_intrinsics_despite_blind_stores() {
    let entry_array = Expr::NewArray {
        ty: VmType {
            name: VALUE.to_string(),
            byte_size: 24,
            id: 12,
            flags: 0x04,
        },
        len: Box::new(int(8)),
        wrapper: "NewArray".to_owned(),
    };
    let int_array = Expr::NewArray {
        ty: VmType {
            name: "type_80000005".to_owned(),
            byte_size: 4,
            id: 0x8000_0005,
            flags: 0x04,
        },
        len: Box::new(int(8)),
        wrapper: "NewArray".to_owned(),
    };
    let float_read = Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_get_f32".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![load(Scalar::U64, local(0), 0x18), int(0)],
        returns: Some(1),
    };
    let body = vec![
        set(Var::Local(0), made()),
        // f_8: struct array `VALUE[]`, with an untyped store at offset 8 shutting down `flows`.
        store(StoreKind::Ref, local(0), 8, entry_array.clone()),
        store(StoreKind::Ref, param(0), 8, param(1)),
        // f_10: builtin primitive array `int[]` stored via a local.
        set(Var::Local(1), int_array),
        store(StoreKind::Ref, local(0), 0x10, local(1)),
        // f_18: primitive `float[]` proved from `array_get_f32` with no `NewArray` store.
        set(Var::Local(2), float_read),
        // f_20: conflict between `NewArray` and `NewObject(LOWER)` -> stays `Kind::Pointer`.
        store(StoreKind::Ref, local(0), 0x20, entry_array),
        store(StoreKind::Ref, local(0), 0x20, object(LOWER)),
    ];
    let project = read_twice(classes(), &[function(0x40, body)]);
    let kind = |offset: u32| project.field(MADE, offset).map(|f| f.kind.clone());
    assert_eq!(
        kind(8),
        Some(Kind::Array(Box::new(Kind::Value {
            ty: VALUE.to_string(),
            cells: 3,
        })))
    );
    assert_eq!(
        kind(0x10),
        Some(Kind::Array(Box::new(Kind::Value {
            ty: "type_80000005".to_owned(),
            cells: 1,
        })))
    );
    assert_eq!(kind(0x18), Some(Kind::Array(Box::new(Kind::F32))));
    assert_eq!(kind(0x20), Some(Kind::Pointer));
}

#[test]
fn stack_value_local_enumerator_stores_record_held_type_and_resolve_f0() {
    use crate::class::Role;
    use crate::ir::VarInfo;
    use crate::project::Member;

    const DICT: TypeKey = TypeKey(0x0A0A_0000_0000_0050);
    const ENUM: TypeKey = TypeKey(0x0A0A_0000_0000_0051);

    let mut project = classes();
    project.types.insert(
        DICT,
        TypeFacts {
            byte_size: 48,
            base: Some(TypeKey(0x8000_0000)),
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        ENUM,
        TypeFacts {
            byte_size: 32,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.members.insert(
        FunctionKey::new(PROGRAM, 0x40),
        Member {
            owner: DICT,
            role: Role::Method,
            is_static: false,
            slot: None,
        },
    );
    project.members.insert(
        FunctionKey::new(PROGRAM, 0x50),
        Member {
            owner: ENUM,
            role: Role::Method,
            is_static: false,
            slot: None,
        },
    );

    // `Dictionary.GetEnumerator`: allocates stack `Enumerator` local `local_0`, zeroes it,
    // initializes `e.f_0 = this`, and returns the 32-byte struct value.
    let addr_e = Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    let mut get_enum = function(
        0x40,
        vec![
            Stmt::ZeroBytes {
                addr: addr_e.clone(),
                bytes: 32,
            },
            store(StoreKind::Ref, addr_e.clone(), 0, param(0)),
            store(StoreKind::I32, addr_e.clone(), 8, int(1)),
        ],
    );
    get_enum.head.returns = Returns::Cells;
    let mut e_info = VarInfo::new(Width::Cells);
    e_info.kind = Kind::Value {
        ty: ENUM.to_string(),
        cells: 4,
    };
    get_enum.head.vars.insert(Var::Local(0), e_info);
    get_enum.cfg.blocks[0].term = Terminator::Return(Some(Expr::LoadBytes {
        addr: Box::new(addr_e),
        offset: 0,
        bytes: 32,
    }));

    // `Enumerator.MoveNext`: dereferences `(*this.f_0).f_18`.
    let move_next = function(
        0x50,
        vec![set(
            Var::Local(0),
            load(Scalar::I32, load(Scalar::U64, param(0), 0), 0x18),
        )],
    );

    let project = read_thrice(project, &[get_enum, move_next]);
    assert_eq!(
        project.field(ENUM, 0).map(|f| f.kind.clone()),
        Some(Kind::Object(DICT.to_string()))
    );
    assert_eq!(project.field(ENUM, 8).map(|f| f.bytes), Some(4));
}

#[test]
fn value_type_constructor_flow_resolves_f0_after_param_is_typed_and_avoids_false_positives() {
    use crate::class::Role;
    use crate::project::{Member, Signature};

    const DICT: TypeKey = TypeKey(0x0A0A_0000_0000_0060);
    const OTHER: TypeKey = TypeKey(0x0A0A_0000_0000_0061);
    const ENUM: TypeKey = TypeKey(0x0A0A_0000_0000_0062);
    const UNREACHED: TypeKey = TypeKey(0x0A0A_0000_0000_0063);
    const CONFLICT: TypeKey = TypeKey(0x0A0A_0000_0000_0064);

    let mut project = classes();
    for ty in [DICT, OTHER] {
        project.types.insert(
            ty,
            TypeFacts {
                byte_size: 48,
                base: Some(TypeKey(0x8000_0000)),
                ..TypeFacts::default()
            },
        );
    }
    for ty in [ENUM, UNREACHED, CONFLICT] {
        project.types.insert(
            ty,
            TypeFacts {
                byte_size: 32,
                flags: 0x04,
                ..TypeFacts::default()
            },
        );
    }
    let member = |owner: TypeKey| Member {
        owner,
        role: Role::Method,
        is_static: false,
        slot: None,
    };
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x40), member(ENUM));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x50), member(ENUM));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x60), member(UNREACHED));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x70), member(CONFLICT));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x80), member(CONFLICT));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x90), member(CONFLICT));

    // `ENUM.Ctor(this, dict)`: stores `param(1)` before `param(1)`'s signature is typed.
    let enum_ctor = function(0x40, vec![store(StoreKind::Ref, param(0), 0, param(1))]);
    // `ENUM.MoveNext(this)`: reads `(*this.f_0).f_18`.
    let enum_move = function(
        0x50,
        vec![set(
            Var::Local(0),
            load(Scalar::I32, load(Scalar::U64, param(0), 0), 0x18),
        )],
    );
    // `UNREACHED.Ctor(this, dict)`: stores `param(1)`, but `f_0` is never dereferenced.
    let unreached_ctor = function(0x60, vec![store(StoreKind::Ref, param(0), 0, param(1))]);
    // `CONFLICT`: stores two unrelated classes into `f_0`, dereferenced at `0x18`.
    let conflict_a = function(0x70, vec![store(StoreKind::Ref, param(0), 0, param(1))]);
    let conflict_b = function(0x80, vec![store(StoreKind::Ref, param(0), 0, param(1))]);
    let conflict_move = function(
        0x90,
        vec![set(
            Var::Local(0),
            load(Scalar::I32, load(Scalar::U64, param(0), 0), 0x18),
        )],
    );

    let mut project = read_thrice(
        project,
        &[
            enum_ctor,
            enum_move,
            unreached_ctor,
            conflict_a,
            conflict_b,
            conflict_move,
        ],
    );
    assert_eq!(
        project.field(ENUM, 0).map(|f| f.kind.clone()),
        Some(Kind::Pointer)
    );

    let ctor_sig = |ty: TypeKey| Signature {
        params: vec![
            Param {
                kind: Kind::Pointer,
                cells: 1,
            },
            Param {
                kind: Kind::Object(ty.to_string()),
                cells: 1,
            },
        ],
        ..Signature::default()
    };
    project
        .signatures
        .insert(FunctionKey::new(PROGRAM, 0x40), ctor_sig(DICT));
    project
        .signatures
        .insert(FunctionKey::new(PROGRAM, 0x60), ctor_sig(DICT));
    project
        .signatures
        .insert(FunctionKey::new(PROGRAM, 0x70), ctor_sig(DICT));
    project
        .signatures
        .insert(FunctionKey::new(PROGRAM, 0x80), ctor_sig(OTHER));

    settle_again(&mut project);

    assert_eq!(
        project.field(ENUM, 0).map(|f| f.kind.clone()),
        Some(Kind::Object(DICT.to_string()))
    );
    // Value-struct field never dereferenced stays `Kind::Pointer`.
    assert_eq!(
        project.field(UNREACHED, 0).map(|f| f.kind.clone()),
        Some(Kind::Pointer)
    );
    // Conflicting unrelated classes stored into `f_0` stay `Kind::Pointer`.
    assert_eq!(
        project.field(CONFLICT, 0).map(|f| f.kind.clone()),
        Some(Kind::Pointer)
    );
}

#[test]
fn invoke_delegate_does_not_mark_field_raw_dereferenced() {
    let invoke = |arg: Expr| Expr::Call {
        callee: Callee::Intrinsic {
            name: "invoke_delegate".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![arg],
        returns: Some(0),
    };
    let body = vec![
        set(Var::Local(0), made()),
        // f_8: directly invoked via `invoke_delegate` -> `System.Delegate`, not `raw_derefed`.
        store(StoreKind::Ref, local(0), 8, param(1)),
        Stmt::Eval(invoke(load(Scalar::U64, local(0), 8))),
        // f_10 and f_18: merged through a multi-assigned local `local_1`, then invoked via
        // `invoke_delegate` -> neither is `raw_derefed`, so both promote to `System.Object`.
        store(StoreKind::Ref, local(0), 0x10, param(1)),
        store(StoreKind::Ref, local(0), 0x18, param(1)),
        set(Var::Local(1), load(Scalar::U64, local(0), 0x10)),
        set(Var::Local(1), load(Scalar::U64, local(0), 0x18)),
        Stmt::Eval(invoke(local(1))),
    ];
    let mut project = read_twice(classes(), &[function(0x40, body)]);
    assert!(!project.rows.raw_derefed.contains(&(MADE, 8)));
    assert!(!project.rows.raw_derefed.contains(&(MADE, 0x10)));
    assert!(!project.rows.raw_derefed.contains(&(MADE, 0x18)));
    apply_stated_fields(&mut project);
    let kind = |offset: u32| project.field(MADE, offset).map(|f| f.kind.clone());
    assert_eq!(kind(8), Some(Kind::Object("System.Delegate".to_owned())));
    assert_eq!(kind(0x10), Some(Kind::Object("System.Object".to_owned())));
    assert_eq!(kind(0x18), Some(Kind::Object("System.Object".to_owned())));
}

#[test]
fn class_field_resolves_via_flow_held_when_unread_contains_max() {
    use crate::class::Role;
    use crate::project::{Member, Signature};

    const DICT: TypeKey = TypeKey(0x0A0A_0000_0000_0070);
    const OWNER: TypeKey = TypeKey(0x0A0A_0000_0000_0071);
    const UNREACHED: TypeKey = TypeKey(0x0A0A_0000_0000_0072);

    let mut project = classes();
    project.types.insert(
        DICT,
        TypeFacts {
            byte_size: 48,
            base: Some(TypeKey(0x8000_0000)),
            ..TypeFacts::default()
        },
    );
    for ty in [OWNER, UNREACHED] {
        project.types.insert(
            ty,
            TypeFacts {
                byte_size: 16,
                base: Some(TypeKey(0x8000_0000)),
                ..TypeFacts::default()
            },
        );
    }
    let member = |owner: TypeKey| Member {
        owner,
        role: Role::Method,
        is_static: false,
        slot: None,
    };
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x40), member(OWNER));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x50), member(OWNER));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x60), member(UNREACHED));

    // `OWNER.Ctor(this, dict)`: stores `param(1)` into class field `this.f_8` before `param(1)` is typed.
    let owner_ctor = function(0x40, vec![store(StoreKind::Ref, param(0), 8, param(1))]);
    // `OWNER.Read(this)`: dereferences `(*this.f_8).f_18` through an `I64` load.
    let owner_read = function(
        0x50,
        vec![set(
            Var::Local(0),
            load(Scalar::I32, load(Scalar::I64, param(0), 8), 0x18),
        )],
    );
    // `UNREACHED.Ctor(this, dict)`: stores `param(1)` into `this.f_8`, never dereferenced.
    let unreached_ctor = function(0x60, vec![store(StoreKind::Ref, param(0), 8, param(1))]);

    project.rows.unread.insert(u32::MAX);
    let mut project = read_thrice(project, &[owner_ctor, owner_read, unreached_ctor]);
    project.rows.unread.insert(u32::MAX);
    assert_eq!(
        project.field(OWNER, 8).map(|f| f.kind.clone()),
        Some(Kind::Pointer)
    );

    let ctor_sig = Signature {
        params: vec![
            Param {
                kind: Kind::Pointer,
                cells: 1,
            },
            Param {
                kind: Kind::Object(DICT.to_string()),
                cells: 1,
            },
        ],
        ..Signature::default()
    };
    project
        .signatures
        .insert(FunctionKey::new(PROGRAM, 0x40), ctor_sig.clone());
    project
        .signatures
        .insert(FunctionKey::new(PROGRAM, 0x60), ctor_sig);

    settle_again(&mut project);

    assert_eq!(
        project.field(OWNER, 8).map(|f| f.kind.clone()),
        Some(Kind::Object(DICT.to_string()))
    );
    assert_eq!(
        project.field(UNREACHED, 8).map(|f| f.kind.clone()),
        Some(Kind::Pointer)
    );
}

#[test]
fn transitive_class_to_value_field_chain_resolves_inside_flows_solve_with_unread_max() {
    use crate::class::Role;
    use crate::ir::{Returns, VarInfo, Width};
    use crate::project::{Member, Signature};

    const DICT: TypeKey = TypeKey(0x0A0A_0000_0000_0073);
    const KEYS: TypeKey = TypeKey(0x0A0A_0000_0000_0074);
    const KEY_ENUM: TypeKey = TypeKey(0x0A0A_0000_0000_0075);

    let mut project = classes();
    project.types.insert(
        DICT,
        TypeFacts {
            byte_size: 48,
            base: Some(TypeKey(0x8000_0000)),
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        KEYS,
        TypeFacts {
            byte_size: 16,
            base: Some(TypeKey(0x8000_0000)),
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        KEY_ENUM,
        TypeFacts {
            byte_size: 32,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    let member = |owner: TypeKey| Member {
        owner,
        role: Role::Method,
        is_static: false,
        slot: None,
    };
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x40), member(KEYS));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x50), member(KEYS));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x60), member(KEYS));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x70), member(KEY_ENUM));

    // `KEYS.Ctor(this, dict)`: stores `param(1)` into `this.f_8`.
    let keys_ctor = function(0x40, vec![store(StoreKind::Ref, param(0), 8, param(1))]);
    // `KEYS.Count(this)`: dereferences `(*this.f_8).f_18`, placing `(KEYS, 8)` in `reached`.
    let keys_count = function(
        0x50,
        vec![set(
            Var::Local(0),
            load(Scalar::I32, load(Scalar::U64, param(0), 8), 0x18),
        )],
    );
    // `KEYS.GetEnumerator(this)`: copies `this.f_8` into stack value local `e.f_0` via `StoreKind::U64`.
    let addr_e = Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    let mut keys_get_enum = function(
        0x60,
        vec![
            Stmt::ZeroBytes {
                addr: addr_e.clone(),
                bytes: 32,
            },
            store(
                StoreKind::U64,
                addr_e.clone(),
                0,
                load(Scalar::U64, param(0), 8),
            ),
        ],
    );
    keys_get_enum.head.returns = Returns::Cells;
    let mut e_info = VarInfo::new(Width::Cells);
    e_info.kind = Kind::Value {
        ty: KEY_ENUM.to_string(),
        cells: 4,
    };
    keys_get_enum.head.vars.insert(Var::Local(0), e_info);
    keys_get_enum.cfg.blocks[0].term = Terminator::Return(Some(Expr::LoadBytes {
        addr: Box::new(addr_e),
        offset: 0,
        bytes: 32,
    }));
    // `KEY_ENUM.MoveNext(this)`: dereferences `(*this.f_0).f_18`, placing `(KEY_ENUM, 0)` in `reached`.
    let enum_move = function(
        0x70,
        vec![set(
            Var::Local(0),
            load(Scalar::I32, load(Scalar::U64, param(0), 0), 0x18),
        )],
    );

    project.rows.unread.insert(u32::MAX);
    let mut project = read_thrice(project, &[keys_ctor, keys_count, keys_get_enum, enum_move]);
    project.rows.unread.insert(u32::MAX);
    assert_eq!(
        project.field(KEYS, 8).map(|f| f.kind.clone()),
        Some(Kind::Pointer)
    );
    assert_eq!(
        project.field(KEY_ENUM, 0).map(|f| f.kind.clone()),
        Some(Kind::Pointer)
    );

    // Once `KEYS.Ctor` param(1) is typed as `DICT`, one `settle_again` resolves `KEYS.f_8` on
    // pass 1 and transitively resolves `KEY_ENUM.f_0` on pass 2 inside `flows::solve`.
    project.signatures.insert(
        FunctionKey::new(PROGRAM, 0x40),
        Signature {
            params: vec![
                Param {
                    kind: Kind::Pointer,
                    cells: 1,
                },
                Param {
                    kind: Kind::Object(DICT.to_string()),
                    cells: 1,
                },
            ],
            ..Signature::default()
        },
    );

    settle_again(&mut project);

    assert_eq!(
        project.field(KEYS, 8).map(|f| f.kind.clone()),
        Some(Kind::Object(DICT.to_string()))
    );
    assert_eq!(
        project.field(KEY_ENUM, 0).map(|f| f.kind.clone()),
        Some(Kind::Object(DICT.to_string()))
    );
}

#[test]
fn stack_value_local_u64_store_resolves_enumerator_f0_to_this() {
    use crate::class::Role;
    use crate::ir::{Returns, VarInfo, Width};
    use crate::project::Member;

    const DICT: TypeKey = TypeKey(0x0A0A_0000_0000_0076);
    const ENUM: TypeKey = TypeKey(0x0A0A_0000_0000_0077);

    let mut project = classes();
    project.types.insert(
        DICT,
        TypeFacts {
            byte_size: 48,
            base: Some(TypeKey(0x8000_0000)),
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        ENUM,
        TypeFacts {
            byte_size: 32,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.members.insert(
        FunctionKey::new(PROGRAM, 0x40),
        Member {
            owner: DICT,
            role: Role::Method,
            is_static: false,
            slot: None,
        },
    );
    project.members.insert(
        FunctionKey::new(PROGRAM, 0x50),
        Member {
            owner: ENUM,
            role: Role::Method,
            is_static: false,
            slot: None,
        },
    );

    // `Dictionary.GetEnumerator`: stores `this` into stack value local `e.f_0` via `StoreKind::U64`
    // (no GC write barrier on stack structs) and a constant `u64` into `e.f_8`.
    let addr_e = Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    let mut get_enum = function(
        0x40,
        vec![
            Stmt::ZeroBytes {
                addr: addr_e.clone(),
                bytes: 32,
            },
            store(StoreKind::U64, addr_e.clone(), 0, param(0)),
            store(StoreKind::U64, addr_e.clone(), 8, int(7)),
        ],
    );
    get_enum.head.returns = Returns::Cells;
    let mut e_info = VarInfo::new(Width::Cells);
    e_info.kind = Kind::Value {
        ty: ENUM.to_string(),
        cells: 4,
    };
    get_enum.head.vars.insert(Var::Local(0), e_info);
    get_enum.cfg.blocks[0].term = Terminator::Return(Some(Expr::LoadBytes {
        addr: Box::new(addr_e),
        offset: 0,
        bytes: 32,
    }));

    // `Enumerator.MoveNext`: dereferences `(*this.f_0).f_18` through an `I64` load, and writes a
    // plain `u64` constant to `this.f_8` (which must remain `Kind::U64`, not a reference).
    let move_next = function(
        0x50,
        vec![
            set(
                Var::Local(0),
                load(Scalar::I32, load(Scalar::I64, param(0), 0), 0x18),
            ),
            store(StoreKind::U64, param(0), 8, int(7)),
        ],
    );

    let project = read_thrice(project, &[get_enum, move_next]);
    assert_eq!(
        project.field(ENUM, 0).map(|f| f.kind.clone()),
        Some(Kind::Object(DICT.to_string()))
    );
    assert_eq!(
        project.field(ENUM, 8).map(|f| f.kind.clone()),
        Some(Kind::U64)
    );
}

#[test]
fn a_store_through_a_static_functions_parameter_handed_a_value_locals_address_is_held_by_the_values_field(
) {
    use crate::class::Role;
    use crate::ir::VarInfo;
    use crate::project::{Member, Signature};

    const DICT: TypeKey = TypeKey(0x0A0A_0000_0000_0086);
    const ENUM: TypeKey = TypeKey(0x0A0A_0000_0000_0087);
    const ALONE: TypeKey = TypeKey(0x0A0A_0000_0000_0088);

    let mut project = classes();
    project.types.insert(
        DICT,
        TypeFacts {
            byte_size: 48,
            base: Some(TypeKey(0x8000_0000)),
            ..TypeFacts::default()
        },
    );
    for ty in [ENUM, ALONE] {
        project.types.insert(
            ty,
            TypeFacts {
                byte_size: 32,
                flags: 0x04,
                ..TypeFacts::default()
            },
        );
    }
    let member = |owner: TypeKey| Member {
        owner,
        role: Role::Method,
        is_static: false,
        slot: None,
    };
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x40), member(DICT));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x50), member(ENUM));
    project
        .members
        .insert(FunctionKey::new(PROGRAM, 0x70), member(ALONE));
    // The constructors are functions of no type: a pointer and the dictionary every call hands.
    for at in [0x60, 0x80] {
        let signature = Signature {
            params: vec![
                Param {
                    kind: Kind::Pointer,
                    cells: 1,
                },
                Param {
                    kind: Kind::Object(DICT.to_string()),
                    cells: 1,
                },
            ],
            ..Signature::default()
        };
        project
            .signatures
            .insert(FunctionKey::new(PROGRAM, at), signature);
    }

    // `Dictionary.GetEnumerator`: a zeroed `Enumerator` on the stack, filled by the call handed its address.
    let addr_e = Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    let mut get_enum = function(
        0x40,
        vec![
            Stmt::ZeroBytes {
                addr: addr_e.clone(),
                bytes: 32,
            },
            Stmt::Eval(call_of(0x60, vec![addr_e, param(0)])),
        ],
    );
    let mut e_info = VarInfo::new(Width::Cells);
    e_info.kind = Kind::Value {
        ty: ENUM.to_string(),
        cells: 4,
    };
    get_enum.head.vars.insert(Var::Local(0), e_info);
    let filled = |at: u32| function(at, vec![store(StoreKind::Ref, param(0), 0, param(1))]);
    let reads = |at: u32| {
        let through = load(Scalar::U64, param(0), 0);
        function(
            at,
            vec![set(Var::Local(0), load(Scalar::I32, through, 0x18))],
        )
    };

    // `ALONE` is read through alike, and no call hands its address to the function that stores.
    let functions = [
        get_enum,
        reads(0x50),
        filled(0x60),
        reads(0x70),
        filled(0x80),
    ];
    let project = read_thrice(project, &functions);
    assert_eq!(
        project.field(ENUM, 0).map(|f| f.kind.clone()),
        Some(Kind::Object(DICT.to_string()))
    );
    assert_eq!(
        project.field(ALONE, 0).map(|f| f.kind.clone()),
        Some(Kind::Pointer)
    );
}

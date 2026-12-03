use super::super::write_unit;
use super::*;
use crate::gta6::script::cfg;
use crate::gta6::script::class::{ClassKind, Role};
use crate::gta6::script::exec::{agree, Limits};
use crate::gta6::script::ir::FunctionKey;
use crate::gta6::script::ir::{Kind, TypeKey};
use crate::gta6::script::listing::Listing;
use crate::gta6::script::project::{Member, ProgramInfo, Signature, TypeFacts};
use crate::gta6::script::{Names, Options, Pass, Project, Stats};

/// A program of an enumerator's methods and the function that makes it, written by hand.
const PROGRAM: &str = r#"[VmProgram(0x00000001U)]
public static class Program_00000001
{
    [VmFunction(0x000100)]
    public static VmValue func_000100(VmValue arg0) // 0x000100
    {
        VmValue[] parameters = new VmValue[] { arg0 };
        VmValue[] locals = new VmValue[8];
        STEP
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    [VmFunction(0x000200)]
    public static VmValue func_000200(VmValue arg0) // 0x000200
    {
        VmValue[] parameters = new VmValue[] { arg0 };
        VmValue[] locals = new VmValue[1];
        return load_u64(p0, 0x10);
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    [VmFunction(0x000300)]
    public static void func_000300(VmValue arg0) // 0x000300
    {
        VmValue[] parameters = new VmValue[] { arg0 };
        VmValue[] locals = new VmValue[1];
        store_i32(p0, 0x8, (-2));
        return;
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    [VmFunction(0x000400)]
    public static VmValue func_000400(VmValue arg0, VmValue arg1) // 0x000400
    {
        VmValue[] parameters = new VmValue[] { arg0, arg1 };
        VmValue[] locals = new VmValue[2];
        MAKE
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    [VmFunction(0x000500)]
    public static VmValue func_000500(VmValue arg0, VmValue arg1) // 0x000500
    {
        VmValue[] parameters = new VmValue[] { arg0, arg1 };
        VmValue[] locals = new VmValue[2];
        MAKE
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    [VmFunction(0x000600)]
    public static void func_000600(VmValue arg0, VmValue arg1) // 0x000600
    {
        VmValue[] parameters = new VmValue[] { arg0, arg1 };
        VmValue[] locals = new VmValue[1];
        store_i32(p0, 0x8, p1);
        return;
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    public static class Native
    {
        public static class DEMO
        {
            public static VmValue GET(VmValue p0) => Vm.Native(0x0000000000000001UL, 0x00000001U, 1, p0)[0];
        }
    }
}
"#;

/// `MoveNext`: the receiver of the iterator at 0x18, its count at 0x20, the index at 0x28, the value at 0x10.
const STEP: &str = "
        local_0 = load_i32(p0, 0x8);
        local_1 = load_u64(p0, 0x18);
        if (((as_i32(local_0) != 0))) { goto label_000110; } else { goto label_000140; }
        label_000110: ;
        if (((as_i32(local_0) != as_i32(1)))) { goto label_000120; } else { goto label_000130; }
        label_000120: ;
        return 0;
        label_000130: ;
        store_i32(p0, 0x8, (-1));
        increment_i32(p0, 0x28);
        goto label_000150;
        label_000140: ;
        store_i32(p0, 0x8, (-1));
        store_i32(p0, 0x28, 0);
        goto label_000150;
        label_000150: ;
        if (((as_i32(load_i32(p0, 0x28)) < as_i32(load_i32(p0, 0x20))))) { goto label_000160; } else { goto label_000170; }
        label_000160: ;
        store_ref(p0, 0x10, Native.DEMO.GET(local_1));
        store_i32(p0, 0x8, 1);
        return 1;
        label_000170: ;
        return 0;";

/// The iterator method: the enumerator made, its first state, the receiver and the count stored.
const MAKE: &str = "
        local_0 = Vm.NewObject(new VmType(\"type_0123456789ABCDEF\", 48, 77U, 0x00000000U));
        store_i32(local_0, 0x8, 0);
        store_ref(local_0, 0x18, p0);
        store_i32(local_0, 0x20, p1);
        return local_0;";

const ITERATOR: TypeKey = TypeKey(0x0123_4567_89AB_CDEF);
const OWNER: TypeKey = TypeKey(0x0FED_CBA9_8765_4321);

fn member(function: tree::Function, is_static: bool) -> Method {
    Method {
        function,
        role: Role::Method,
        is_static,
        is_async: false,
        slot: Some(1),
        overrides: false,
    }
}

fn class(key: TypeKey, fields: Vec<Field>, methods: Vec<Method>) -> Class {
    Class {
        key,
        kind: ClassKind::Class,
        base: None,
        interfaces: Vec::new(),
        fields,
        methods,
        nested: Vec::new(),
    }
}

/// The functions of `PROGRAM` with `make` for the iterator method, through the passes `options` asks.
fn program(make: &str, options: Options) -> Vec<tree::Function> {
    let text = PROGRAM.replace("STEP", STEP).replace("MAKE", make);
    let listing = Listing::open(&text).expect("the listing opens");
    let names = names();
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let mut done = Vec::new();
    for read in listing.functions() {
        let read = read.expect("the function reads");
        let finished = crate::gta6::script::function_in(read, &cx, &mut Stats::default());
        done.push(finished.expect("the passes run"));
    }
    done
}

/// The unit: the enumerator's class, and the iterator method a method of another class.
fn unit_of(make: &str, options: Options) -> Unit {
    let done = program(make, options);
    let field = |offset: u32, bytes: u32| Field {
        offset,
        bytes,
        kind: Kind::Unknown,
        is_static: false,
    };
    let iterator = class(
        ITERATOR,
        vec![
            field(0x8, 4),
            field(0x10, 8),
            field(0x18, 8),
            field(0x20, 4),
            field(0x28, 4),
        ],
        vec![
            member(done[0].clone(), false),
            member(done[1].clone(), false),
            member(done[2].clone(), false),
        ],
    );
    // The interface's method compiled as the other: a second method that makes the object alike.
    let owner = class(
        OWNER,
        Vec::new(),
        vec![
            member(done[3].clone(), false),
            member(done[4].clone(), false),
        ],
    );
    let mut unit = Unit::flat(1, Vec::new(), Vec::new());
    unit.classes = vec![iterator, owner];
    unit
}

/// The interface the enumerator implements.
const INTERFACE: TypeKey = TypeKey(0x54);

/// Names that call [`INTERFACE`] the runtime's enumerator.
fn names() -> Names {
    let mut names = Names::default();
    names
        .types
        .insert(INTERFACE.0, "System.Collections.IEnumerator".to_owned());
    names
}

/// A project that holds the program and nothing else: nothing outside it names any of it. `MoveNext` is a method of the enumerator, which implements [`INTERFACE`], and both makers are proved to hand one back.
fn alone() -> Project {
    let mut project = Project::default();
    let info = ProgramInfo {
        program: 1,
        ..ProgramInfo::default()
    };
    project.programs.insert(1, info);
    let member = Member {
        owner: ITERATOR,
        role: Role::Method,
        is_static: false,
        slot: Some(1),
    };
    project.members.insert(FunctionKey::new(1, 0x100), member);
    let facts = TypeFacts {
        home: 1,
        interfaces: vec![INTERFACE],
        ..TypeFacts::default()
    };
    project.types.insert(ITERATOR, facts);
    for at in [0x400, 0x500] {
        let made = Signature {
            returns: 1,
            result: Kind::Object(ITERATOR.to_string()),
            ..Signature::default()
        };
        project.signatures.insert(FunctionKey::new(1, at), made);
    }
    project
}

fn runs_as(a: &tree::Function, b: &tree::Function) -> bool {
    let a = cfg::lower(a.clone()).expect("the function lowers");
    let b = cfg::lower(b.clone()).expect("the function lowers");
    agree(&a, &b, Limits::CORPUS, Project::empty()).is_ok_and(|agreed| !agreed.skipped)
}

/// What `write_unit` writes of the unit with `make` for the iterator method, and the unit after.
fn written_of(make: &str, options: Options) -> (Vec<Written>, Unit) {
    let mut unit = unit_of(make, options);
    let names = names();
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let written = write_unit(&mut unit, &BTreeSet::new(), &cx);
    (written, unit)
}

#[test]
fn an_iterator_method_holds_its_enumerators_body_and_the_class_goes() {
    let options = Options::default();
    let (written, unit) = written_of(MAKE, options);
    // Each method that makes the object holds the body.
    assert_eq!(written.len(), 2);
    let w = &written[0];
    // Given back, the method is the enumerator's `MoveNext`.
    let back = w.back().expect("the method goes back");
    assert!(runs_as(&back, &w.original));
    assert!(unit.classes.iter().all(|class| class.key != ITERATOR));
    let owner = unit
        .classes
        .iter()
        .find(|class| class.key == OWNER)
        .expect("the owner");
    let method = &owner.methods[0].function;
    assert_eq!(method.head.at, 0x400);
    assert_eq!(method.head.params, 2);
    let names = names();
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let mut text = String::new();
    print::function_in(&mut text, method, &cx);
    // The receiver read where `MoveNext` starts is `this`; the count, the parameter; the index, a local stepped.
    assert!(
        (text.contains("= p0;") || text.contains("= (Cell)p0;"))
            && text.contains("yield return DEMO.GET("),
        "{text}"
    );
    assert!(
        text.contains("< (int)p1") || text.contains("< p1"),
        "{text}"
    );
    assert!(!text.contains("f_"), "{text}");
    // The index, a field of four bytes stepped as an int, is an int stepped: `++`, not a sum.
    assert!(text.contains("++)"), "{text}");
    // As a member, the head hands back the interface the enumerator implements, not its class, which is written nowhere.
    let mut text = String::new();
    print::method(&mut text, &owner.methods[0], Some((OWNER, "Owner")), 1, &cx);
    assert!(
        text.contains("IEnumerator Method_1(Cell p1) // func_000400"),
        "{text}"
    );
    assert!(!text.contains("type_0123456789ABCDEF"), "{text}");
}

#[test]
fn an_iterator_made_by_more_than_one_function_keeps_its_class() {
    // The object made twice: no one function is the method.
    let twice = format!("{MAKE}\n        local_1 = Vm.NewObject(new VmType(\"type_0123456789ABCDEF\", 48, 77U, 0x00000000U));");
    let make = twice.replacen("return local_0;", "", 1) + "\n        return local_0;";
    let (written, unit) = written_of(&make, Options::default());
    assert!(written.is_empty());
    assert!(unit.classes.iter().any(|class| class.key == ITERATOR));
}

#[test]
fn a_field_the_maker_sets_to_another_constant_keeps_the_class() {
    // The index starts at 5, which no variable of the method holds where it starts.
    let make = MAKE.replacen(
        "return local_0;",
        "store_i32(local_0, 0x28, 5);\n        return local_0;",
        1,
    );
    let (written, unit) = written_of(&make, Options::default());
    assert!(written.is_empty());
    assert!(unit.classes.iter().any(|class| class.key == ITERATOR));
}

#[test]
fn without_iterators_the_class_is_written() {
    let options = Options::default().without(Pass::Iterators);
    let (written, unit) = written_of(MAKE, options);
    assert!(written.is_empty());
    assert!(unit.classes.iter().any(|class| class.key == ITERATOR));
}

/// The iterator method making the enumerator by its constructor, which stores the first state it is handed.
const MAKE_BUILT: &str = "
        local_0 = Vm.NewObject(new VmType(\"type_0123456789ABCDEF\", 48, 77U, 0x00000000U));
        func_000600(local_0, 0);
        store_ref(local_0, 0x18, p0);
        store_i32(local_0, 0x20, p1);
        return local_0;";

#[test]
fn an_enumerator_made_by_its_constructor_is_written_as_its_method_too() {
    let options = Options::default();
    let mut unit = unit_of(MAKE_BUILT, options);
    let ctor = program(MAKE_BUILT, options)[5].clone();
    let mut built = member(ctor, false);
    built.role = Role::Constructor;
    unit.classes[0].methods.push(built);
    let names = names();
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let written = write_unit(&mut unit, &BTreeSet::new(), &cx);
    assert_eq!(written.len(), 2);
    assert!(runs_as(
        &written[0].back().expect("back"),
        &written[0].original
    ));
    assert!(unit.classes.iter().all(|class| class.key != ITERATOR));
    // A constructor that stores what is no argument nor constant is none of the compiler's.
    let mut unit = unit_of(MAKE_BUILT, options);
    let mut odd = program(MAKE_BUILT, options)[5].clone();
    odd.body
        .insert(0, tree::Stmt::Simple(Stmt::Eval(Expr::Var(Var::Param(1)))));
    let mut built = member(odd, false);
    built.role = Role::Constructor;
    unit.classes[0].methods.push(built);
    assert!(write_unit(&mut unit, &BTreeSet::new(), &cx).is_empty());
}

#[test]
fn a_parameter_of_several_cells_stored_whole_is_held_by_its_field() {
    // `return new T { f_8 = -2, f_20 = p1 }`, `p1` two cells stored by sixteen bytes.
    let object = Var::Local(0);
    let ty = crate::gta6::script::ir::VmType {
        name: ITERATOR.to_string(),
        byte_size: 48,
        id: 77,
        flags: 0,
    };
    let int = |bits: u64| {
        Expr::Const(crate::gta6::script::ir::Const {
            bits,
            kind: Kind::Unknown,
        })
    };
    let head = program(MAKE, Options::default())[3].head.clone();
    let body = vec![
        tree::Stmt::Simple(Stmt::Assign {
            target: object,
            value: Expr::NewObject(ty),
        }),
        tree::Stmt::Simple(Stmt::Store {
            kind: crate::gta6::script::ir::StoreKind::I32,
            addr: Expr::Var(object),
            offset: 0x8,
            value: int((-2i64) as u64),
        }),
        tree::Stmt::Simple(Stmt::StoreBytes {
            addr: Expr::Var(object),
            offset: 0x20,
            value: Expr::Var(Var::Param(1)),
            bytes: 16,
        }),
        tree::Stmt::Return(Some(Expr::Var(object))),
    ];
    let maker = tree::Function { head, body };
    let (key, held) = made(&maker, &Ctors::new()).expect("the function only makes the object");
    assert_eq!(key, ITERATOR);
    assert_eq!(held.get(&0x20), Some(&(Held::Param(1, 16), 16)));
    // `GetEnumerator` copying the field by its sixteen bytes hands on what the maker stored.
    let own = tree::Stmt::Simple(Stmt::Assign {
        target: object,
        value: Expr::Var(Var::Param(0)),
    });
    let copied = |bytes: u32| {
        tree::Stmt::Simple(Stmt::StoreBytes {
            addr: Expr::Var(object),
            offset: 0x30,
            value: Expr::LoadBytes {
                addr: Box::new(Expr::Var(Var::Param(0))),
                offset: 0x20,
                bytes,
            },
            bytes,
        })
    };
    let back = tree::Stmt::Return(Some(Expr::Var(object)));
    let whole = copied(16);
    let handed = handed_along(&[&own, &whole, &back], &held, ITERATOR, &Ctors::new());
    let fields = handed.expect("the receiver is handed on");
    assert_eq!(fields.get(&0x30), Some(&(Held::Param(1, 16), 16)));
    // A copy of fewer bytes than the field keeps holds less than the parameter.
    let short = copied(8);
    assert!(handed_along(&[&own, &short, &back], &held, ITERATOR, &Ctors::new()).is_none());
}

#[test]
fn an_iterator_whose_dispose_has_control_flow_matching_movenext_cleanup_is_written_as_its_method() {
    let options = Options::default();
    // `Dispose` (func_000300) tests state at 0x8 and conditionally calls `Native.DEMO.GET(load_u64(p0, 0x18))`, which `MoveNext` also calls.
    let dispose = "
        local_0 = load_i32(p0, 0x8);
        if (((as_i32(local_0) == as_i32((-3))))) { goto label_000310; } else { goto label_000320; }
        label_000310: ;
        Native.DEMO.GET(load_u64(p0, 0x18));
        store_ref(p0, 0x18, 0);
        goto label_000320;
        label_000320: ;
        store_i32(p0, 0x8, (-2));
        return;";
    let text = PROGRAM
        .replace("STEP", STEP)
        .replace("MAKE", MAKE)
        .replace("store_i32(p0, 0x8, (-2));\n        return;", dispose);
    let listing = Listing::open(&text).expect("the listing opens");
    let names = names();
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let mut done = Vec::new();
    for read in listing.functions() {
        let finished =
            crate::gta6::script::function_in(read.expect("reads"), &cx, &mut Stats::default());
        done.push(finished.expect("passes"));
    }
    let mut unit = unit_of(MAKE, options);
    unit.classes[0].methods[2] = member(done[2].clone(), false);
    let written = write_unit(&mut unit, &BTreeSet::new(), &cx);
    assert_eq!(written.len(), 2);
    assert!(runs_as(
        &written[0].back().expect("back"),
        &written[0].original
    ));
    assert!(unit.classes.iter().all(|class| class.key != ITERATOR));

    // A `Dispose` calling something `MoveNext` never calls keeps the class.
    let extra_dispose = dispose.replace(
        "Native.DEMO.GET(load_u64(p0, 0x18));",
        "func_000400(load_u64(p0, 0x18), 0);",
    );
    let text = PROGRAM
        .replace("STEP", STEP)
        .replace("MAKE", MAKE)
        .replace("store_i32(p0, 0x8, (-2));\n        return;", &extra_dispose);
    let listing = Listing::open(&text).expect("the listing opens");
    let mut done = Vec::new();
    for read in listing.functions() {
        let finished =
            crate::gta6::script::function_in(read.expect("reads"), &cx, &mut Stats::default());
        done.push(finished.expect("passes"));
    }
    let mut unit = unit_of(MAKE, options);
    unit.classes[0].methods[2] = member(done[2].clone(), false);
    let written = write_unit(&mut unit, &BTreeSet::new(), &cx);
    assert!(written.is_empty());
    assert!(unit.classes.iter().any(|class| class.key == ITERATOR));
}

#[test]
fn an_iterator_with_an_unset_local_field_is_zero_initialized_and_goes_back() {
    let options = Options::default();
    // Remove `store_i32(p0, 0x28, 0);` so field 0x28 relies on `NewObject`'s default zero initialization.
    let step_unset = STEP.replace("store_i32(p0, 0x28, 0);\n        ", "");
    assert_ne!(step_unset, STEP);
    let text = PROGRAM.replace("STEP", &step_unset).replace("MAKE", MAKE);
    let listing = Listing::open(&text).expect("the listing opens");
    let names = names();
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let mut done = Vec::new();
    for read in listing.functions() {
        let finished =
            crate::gta6::script::function_in(read.expect("reads"), &cx, &mut Stats::default());
        done.push(finished.expect("passes"));
    }
    let mut unit = unit_of(MAKE, options);
    unit.classes[0].methods[0] = member(done[0].clone(), false);
    let written = write_unit(&mut unit, &BTreeSet::new(), &cx);
    assert_eq!(written.len(), 2);
    assert!(runs_as(
        &written[0].back().expect("back"),
        &written[0].original
    ));
    assert!(unit.classes.iter().all(|class| class.key != ITERATOR));
}

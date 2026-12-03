use super::*;
use crate::gta6::script::class::Field;
use crate::gta6::script::ir::{Callee, Const, FunctionKey, Head, Returns, VmType};
use crate::gta6::script::project::{ImportInfo, ProgramInfo};
use crate::gta6::script::tree::{Arm, Catch};
use crate::gta6::script::{Context, Names, Options, Project};

const PROGRAM: u32 = 0x1122_3344;
/// Another program, which no list names.
const ELSEWHERE: u32 = 0x5566_7788;

fn head(at: u32, params: u32) -> Head {
    Head {
        value_types: Default::default(),
        program: PROGRAM,
        at,
        name: format!("func_{at:06X}"),
        returns: Returns::Void,
        params,
        locals: 4,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn param(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn zero() -> Expr {
    Expr::Const(Const::i32(0))
}

/// A class of the program's own, `type_00000000000000AB`.
fn object() -> VmType {
    VmType {
        name: "type_00000000000000AB".to_owned(),
        byte_size: 32,
        id: 7,
        flags: 0,
    }
}

fn delegate_type() -> VmType {
    VmType {
        name: "System.Delegate".to_owned(),
        byte_size: 32,
        id: 9,
        flags: 0,
    }
}

fn local_call(at: u32, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Local {
            at,
            name: format!("func_{at:06X}"),
        },
        args,
        returns: Some(1),
    }
}

/// What a method whose receiver is `p0` writes as the method group of a delegate of `function` bound to `bound`.
fn group_of(names: &Names, options: Options, bound: &Expr, function: &Expr) -> Option<String> {
    let cx = Context::new(names, Project::empty(), options);
    let head = head(0x40, 2);
    let mut out = String::new();
    let mut writer = Writer::in_context(&mut out, &cx, &head);
    writer.this = Some(Var::Param(0));
    writer.method_group(bound, function)
}

#[test]
fn a_reference_whose_top_byte_holds_flags_names_the_function_at_its_offset() {
    let flagged = Expr::FunctionRef {
        program: ELSEWHERE,
        at: 0x4000_0200,
    };
    let names = Names::default();
    let alone = group_of(&names, Options::default(), &zero(), &flagged);
    assert_eq!(alone.as_deref(), Some("program_55667788.func_000200"));
    // The user's name for the function is found under its offset.
    let mut named = Names::default();
    named
        .functions
        .insert(FunctionKey::new(ELSEWHERE, 0x200), "zq_Wake".to_owned());
    let alone = group_of(&named, Options::default(), &zero(), &flagged);
    assert_eq!(alone.as_deref(), Some("program_55667788.zq_Wake"));
}

/// `local_1 = new System.Delegate(); System.Delegate.Ctor(local_1, local_0, <the function at 0x200>)`, read as one group.
fn bound_here() -> tree::Stmt {
    let lambda = Expr::sugar(
        ExprSugar::Lambda,
        Expr::FunctionRef {
            program: PROGRAM,
            at: 0x200,
        },
    );
    let ctor = Expr::Call {
        callee: Callee::Builtin {
            path: "System.Delegate.Ctor".to_owned(),
            ty: 9,
            method: 0,
        },
        args: vec![local(1), local(0), lambda],
        returns: Some(0),
    };
    let parts = vec![
        Stmt::Assign {
            target: Var::Local(1),
            value: Expr::NewObject(delegate_type()),
        },
        Stmt::Eval(ctor),
    ];
    construct(tree::Sugar::Group {
        kind: tree::Group::Delegate,
        parts,
    })
}

fn construct(sugar: tree::Sugar) -> tree::Stmt {
    tree::Stmt::Sugar(Box::new(sugar))
}

/// A function that makes its closure object in `local_0`, then runs `then`.
fn binder(then: Vec<tree::Stmt>) -> tree::Function {
    let made = Stmt::Assign {
        target: Var::Local(0),
        value: Expr::NewObject(object()),
    };
    let mut body = vec![tree::Stmt::Simple(made)];
    body.extend(then);
    tree::Function {
        head: head(0x40, 2),
        body,
    }
}

/// The function at 0x200: it hands a field of its closure object and its parameter on.
fn lambda_body() -> tree::Function {
    let field = Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(param(0)),
        offset: 8,
    };
    let call = local_call(0x80, vec![field, param(1)]);
    tree::Function {
        head: head(0x200, 2),
        body: vec![tree::Stmt::Simple(Stmt::Eval(call))],
    }
}

/// The offsets of the lambdas `binder` writes in place, with the one at 0x200 at hand.
fn sited(binder: &tree::Function) -> Vec<u32> {
    let body = lambda_body();
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    let mut lambdas = Lambdas::new();
    lambdas.insert(0x200, &body);
    bound_in_place(binder, &lambdas, &cx).into_iter().collect()
}

#[test]
fn a_lambda_bound_in_a_body_every_form_of_its_construct_writes_is_written_in_place() {
    assert_eq!(sited(&binder(vec![bound_here()])), [0x200]);
    let tried = construct(tree::Sugar::Try {
        body: vec![bound_here()],
        catches: Vec::new(),
        finally: Vec::new(),
    });
    assert_eq!(sited(&binder(vec![tried])), [0x200]);
    let finally = construct(tree::Sugar::Try {
        body: Vec::new(),
        catches: Vec::new(),
        finally: vec![bound_here()],
    });
    assert_eq!(sited(&binder(vec![finally])), [0x200]);
    let arm = construct(tree::Sugar::SwitchOn {
        arms: vec![Arm {
            test: param(1),
            body: vec![bound_here()],
        }],
        default: Vec::new(),
    });
    assert_eq!(sited(&binder(vec![arm])), [0x200]);
    let default = construct(tree::Sugar::SwitchOn {
        arms: Vec::new(),
        default: vec![bound_here()],
    });
    assert_eq!(sited(&binder(vec![default])), [0x200]);

    // ⚠ Not where a form leaves the statement unwritten: a handler, which the statements a
    // `try` stands for drop, and what is hidden.
    let caught = construct(tree::Sugar::Try {
        body: Vec::new(),
        catches: vec![Catch {
            ty: None,
            var: None,
            body: vec![bound_here()],
        }],
        finally: Vec::new(),
    });
    assert!(sited(&binder(vec![caught])).is_empty());
    let hidden = construct(tree::Sugar::Hidden(vec![bound_here()]));
    assert!(sited(&binder(vec![hidden])).is_empty());
}

/// A closure class the compiler made, `type_00000000000000CD`.
const CLOSURE: TypeKey = TypeKey(0xCD);

fn closure_type() -> VmType {
    VmType {
        name: "type_00000000000000CD".to_owned(),
        byte_size: 24,
        id: 8,
        flags: 0x0010_0000,
    }
}

fn simple(s: Stmt) -> tree::Stmt {
    tree::Stmt::Simple(s)
}

fn eval(e: Expr) -> tree::Stmt {
    simple(Stmt::Eval(e))
}

/// The whole cell at `offset` of what `object` points at.
fn field(object: Expr, offset: u32) -> Expr {
    Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(object),
        offset,
    }
}

/// `object.f_<offset> = value;`, a whole cell.
fn given(object: Var, offset: u32, value: Expr) -> tree::Stmt {
    simple(Stmt::Store {
        kind: StoreKind::U64,
        addr: Expr::Var(object),
        offset,
        value,
    })
}

/// The function at 0x40 of three parameters: a closure object made in `local_0` and given `p2` at byte 8, `between`, the lambda at 0x200 bound to it in `local_1`, the delegate handed on, then `after`.
fn maker(between: Vec<tree::Stmt>, after: Vec<tree::Stmt>) -> tree::Function {
    let made = Stmt::Assign {
        target: Var::Local(0),
        value: Expr::NewObject(closure_type()),
    };
    let mut body = vec![simple(made), given(Var::Local(0), 8, param(2))];
    body.extend(between);
    body.push(bound_here());
    body.push(eval(local_call(0x90, vec![local(1)])));
    body.extend(after);
    tree::Function {
        head: head(0x40, 3),
        body,
    }
}

/// The closure class whose one member is the lambda `body`.
fn closure_class(body: tree::Function) -> Class {
    Class {
        key: CLOSURE,
        kind: ClassKind::Closure,
        base: None,
        interfaces: Vec::new(),
        fields: Vec::new(),
        methods: vec![Method {
            role: Role::Lambda,
            is_static: false,
            ..Method::free(body)
        }],
        nested: Vec::new(),
    }
}

/// The program of the free functions `functions` and the closure class of the lambda `body`.
fn unit_of(functions: Vec<tree::Function>, body: tree::Function) -> Unit {
    let mut unit = Unit::flat(PROGRAM, Vec::new(), functions);
    unit.classes.push(closure_class(body));
    unit
}

/// An install that holds the program, and the programs `importers`, each of which imports it.
fn installed(importers: &[u32]) -> Project {
    let mut project = Project::default();
    let own = ProgramInfo {
        program: PROGRAM,
        ..ProgramInfo::default()
    };
    project.programs.insert(PROGRAM, own);
    for at in importers {
        let import = ImportInfo {
            program: PROGRAM,
            first: 0,
            end: 1,
        };
        let info = ProgramInfo {
            program: *at,
            imports: vec![import],
            ..ProgramInfo::default()
        };
        project.programs.insert(*at, info);
    }
    project
}

/// Every lambda of the closure classes of `unit`, as if each were written where it is bound.
fn every_lambda(unit: &Unit) -> Lambdas<'_> {
    let mut lambdas = Lambdas::new();
    for class in &unit.classes {
        for method in class.methods.iter().filter(|m| m.role == Role::Lambda) {
            lambdas.insert(method.function.head.at, &method.function);
        }
    }
    lambdas
}

fn hidden_in(unit: &Unit, project: &Project, options: Options) -> Hidden {
    let names = Names::default();
    let cx = Context::new(&names, project, options);
    Hidden::of(unit, &every_lambda(unit), &cx)
}

#[test]
fn a_closure_class_stays_where_a_field_may_hold_other_than_its_variable() {
    let project = installed(&[]);
    let on = Options::default();
    let hides = |unit: &Unit| hidden_in(unit, &project, on).hides(CLOSURE);
    let lambda = lambda_body;
    assert!(hides(&unit_of(
        vec![maker(Vec::new(), Vec::new())],
        lambda()
    )));

    // ⚠ The variable given assigned again, or its address handed on: the field the lambda reads
    // keeps what it was given.
    let again = simple(Stmt::Assign {
        target: Var::Param(2),
        value: zero(),
    });
    assert!(!hides(&unit_of(
        vec![maker(Vec::new(), vec![again])],
        lambda()
    )));
    let below = Expr::AddrOf {
        var: Var::Param(1),
        cell: 0,
    };
    let handed = eval(local_call(0x91, vec![below]));
    assert!(!hides(&unit_of(
        vec![maker(Vec::new(), vec![handed])],
        lambda()
    )));
    // ⚠ The field given again after the lambda is bound.
    let stored = given(Var::Local(0), 8, param(1));
    assert!(!hides(&unit_of(
        vec![maker(Vec::new(), vec![stored])],
        lambda()
    )));
    // ⚠ The field read before it is given anything.
    let mut early = maker(Vec::new(), Vec::new());
    early
        .body
        .insert(1, eval(local_call(0x91, vec![field(local(0), 8)])));
    assert!(!hides(&unit_of(vec![early], lambda())));
    // ⚠ A field given what no variable holds.
    let mut computed = maker(Vec::new(), Vec::new());
    computed.body[1] = given(Var::Local(0), 8, local_call(0x92, Vec::new()));
    assert!(!hides(&unit_of(vec![computed], lambda())));

    // ⚠ A lambda that writes its object, or reads a field it was never given.
    let mut writes = lambda();
    writes.body.insert(0, given(Var::Param(0), 8, param(1)));
    assert!(!hides(&unit_of(
        vec![maker(Vec::new(), Vec::new())],
        writes
    )));
    let mut unknown = lambda();
    unknown.body = vec![eval(local_call(
        0x80,
        vec![field(param(0), 0x10), param(1)],
    ))];
    assert!(!hides(&unit_of(
        vec![maker(Vec::new(), Vec::new())],
        unknown
    )));
    // A variable of the lambda's own that goes by the name of the one given is renamed.
    let mut named = maker(Vec::new(), Vec::new());
    named.body[1] = given(Var::Local(0), 8, param(1));
    assert!(hides(&unit_of(vec![named], lambda())));

    // ⚠ Another function that names the class.
    let mut typed = tree::Function {
        head: head(0x60, 1),
        body: vec![simple(Stmt::Assign {
            target: Var::Local(2),
            value: param(0),
        })],
    };
    let info = VarInfo {
        kind: Kind::Object("type_00000000000000CD".to_owned()),
        ..VarInfo::new(Width::Cell)
    };
    typed.head.vars.insert(Var::Local(2), info);
    let unit = unit_of(vec![maker(Vec::new(), Vec::new()), typed], lambda());
    assert!(!hides(&unit));

    // ⚠ A program the project does not hold may name it; and `lambdas` off writes the class.
    // In a program another imports, it goes only where the project proves nothing outside names
    // the class or reaches its lambda.
    let unit = unit_of(vec![maker(Vec::new(), Vec::new())], lambda());
    let imported = installed(&[ELSEWHERE]);
    assert!(!hidden_in(&unit, &imported, on).hides(CLOSURE));
    let mut proved = imported.clone();
    proved.outside.closed = vec![PROGRAM];
    proved.outside.unnamed = vec![(CLOSURE, PROGRAM)];
    assert!(hidden_in(&unit, &proved, on).hides(CLOSURE));
    let mut named = proved.clone();
    named.outside.unnamed.clear();
    assert!(!hidden_in(&unit, &named, on).hides(CLOSURE));
    let mut reached = proved.clone();
    reached.outside.reached.insert(PROGRAM, vec![0x200]);
    assert!(!hidden_in(&unit, &reached, on).hides(CLOSURE));
    assert!(!hidden_in(&unit, Project::empty(), on).hides(CLOSURE));
    let off = on.without(Pass::Lambdas);
    assert!(!hidden_in(&unit, &project, off).hides(CLOSURE));
}

/// The field of one cell at byte 8 of the closure class.
fn cell_at_8() -> Field {
    Field {
        offset: 8,
        bytes: 8,
        kind: Kind::Unknown,
        is_static: false,
    }
}

/// The closure class whose one member is the lambda `body`, of the fields `fields`.
fn closure_with(body: tree::Function, fields: Vec<Field>) -> Class {
    Class {
        fields,
        ..closure_class(body)
    }
}

/// [`unit_of`], with the closure class stating its field of one cell at byte 8.
fn unit_with_field(functions: Vec<tree::Function>, body: tree::Function) -> Unit {
    let mut unit = Unit::flat(PROGRAM, Vec::new(), functions);
    unit.classes.push(closure_with(body, vec![cell_at_8()]));
    unit
}

/// [`maker`], the field given what a call returns.
fn computed() -> tree::Function {
    let mut binder = maker(Vec::new(), Vec::new());
    binder.body[1] = given(Var::Local(0), 8, local_call(0x92, Vec::new()));
    binder
}

#[test]
fn a_field_given_a_variable_whose_name_the_lambda_has_reads_as_it_with_the_lambdas_own_renamed() {
    let project = installed(&[]);
    let mut named = maker(Vec::new(), Vec::new());
    named.body[1] = given(Var::Local(0), 8, param(1));
    let unit = unit_with_field(vec![named], lambda_body());
    assert!(hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
    let text = written(&unit, &project, 0x40, None, true);
    assert!(!text.contains("f_8"), "{text}");
    let lambda = "func_000090((Cell p1_000200) => func_000080(p1, p1_000200));";
    assert!(text.contains(lambda), "{text}");
}

#[test]
fn a_closure_class_stays_where_its_object_or_a_field_reaches_further_than_its_variables() {
    let project = installed(&[]);
    let hides = |unit: &Unit| hidden_in(unit, &project, Options::default()).hides(CLOSURE);
    assert!(hides(&unit_with_field(vec![computed()], lambda_body())));
    // ⚠ The object handed on.
    let mut handed = computed();
    handed.body.push(eval(local_call(0x93, vec![local(0)])));
    assert!(!hides(&unit_with_field(vec![handed], lambda_body())));
    // ⚠ The address of its field handed on.
    let mut addressed = computed();
    let place = Expr::ByteOffset {
        addr: Box::new(local(0)),
        offset: Box::new(Expr::Const(Const::i32(8))),
    };
    addressed.body.push(eval(local_call(0x93, vec![place])));
    assert!(!hides(&unit_with_field(vec![addressed], lambda_body())));
    // ⚠ Less than its whole cell stored.
    let mut narrow = computed();
    narrow.body.push(simple(Stmt::Store {
        kind: StoreKind::I32,
        addr: local(0),
        offset: 8,
        value: zero(),
    }));
    assert!(!hides(&unit_with_field(vec![narrow], lambda_body())));
    // ⚠ A field of four bytes, which a whole cell does not stand for.
    let four = Field {
        offset: 8,
        bytes: 4,
        kind: Kind::I32,
        is_static: false,
    };
    let mut unit = Unit::flat(PROGRAM, Vec::new(), vec![computed()]);
    unit.classes.push(closure_with(lambda_body(), vec![four]));
    assert!(!hides(&unit));
}

/// `local_2 = &local_0.f_8;`, the address of the closure object's field at byte 8.
fn pointed() -> tree::Stmt {
    simple(Stmt::Assign {
        target: Var::Local(2),
        value: Expr::ByteOffset {
            addr: Box::new(local(0)),
            offset: Box::new(Expr::Const(Const::i32(8))),
        },
    })
}

/// The whole cell `local_2` points at.
fn through_pointer() -> Expr {
    field(local(2), 0)
}

#[test]
fn a_field_whose_address_reaches_further_than_its_cell_keeps_its_class() {
    let project = installed(&[]);
    let hides = |after: Vec<tree::Stmt>| {
        let unit = unit_with_field(vec![maker(Vec::new(), after)], lambda_body());
        hidden_in(&unit, &project, Options::default()).hides(CLOSURE)
    };
    let read = eval(local_call(0x93, vec![through_pointer()]));
    assert!(hides(vec![pointed(), read.clone()]));
    // ⚠ The address handed on, which the callee may read past the cell or keep.
    assert!(!hides(vec![
        pointed(),
        eval(local_call(0x93, vec![local(2)]))
    ]));
    // ⚠ The cell after it read through the address.
    let past = eval(local_call(0x93, vec![field(local(2), 8)]));
    assert!(!hides(vec![pointed(), past]));
    // ⚠ The variable read before it is given the address.
    assert!(!hides(vec![read.clone(), pointed()]));
    // ⚠ Given the address twice.
    assert!(!hides(vec![pointed(), read.clone(), pointed()]));
    // ⚠ The address of a parameter, which reaches every cell of the frame from it on.
    let below = eval(local_call(
        0x71,
        vec![Expr::AddrOf {
            var: Var::Param(1),
            cell: 0,
        }],
    ));
    assert!(!hides(vec![pointed(), read, below]));
}

/// `local_<into> = new System.Delegate(); System.Delegate.Ctor(local_<into>, local_<object>, <the function at `at`>)`, read as one group.
fn bound_to(object: u32, into: u32, at: u32) -> tree::Stmt {
    let lambda = Expr::sugar(
        ExprSugar::Lambda,
        Expr::FunctionRef {
            program: PROGRAM,
            at,
        },
    );
    let ctor = Expr::Call {
        callee: Callee::Builtin {
            path: "System.Delegate.Ctor".to_owned(),
            ty: 9,
            method: 0,
        },
        args: vec![local(into), local(object), lambda],
        returns: Some(0),
    };
    let parts = vec![
        Stmt::Assign {
            target: Var::Local(into),
            value: Expr::NewObject(delegate_type()),
        },
        Stmt::Eval(ctor),
    ];
    construct(tree::Sugar::Group {
        kind: tree::Group::Delegate,
        parts,
    })
}

/// The closure object made in `local_<object>` and given `value` at byte 8.
fn made_with(object: u32, value: Expr) -> Vec<tree::Stmt> {
    let made = Stmt::Assign {
        target: Var::Local(object),
        value: Expr::NewObject(closure_type()),
    };
    vec![simple(made), given(Var::Local(object), 8, value)]
}

/// A function at 0x40 binds the lambda at 0x200 to its closure object; that lambda binds the one at 0x300 to a closure object of its own.
fn nested() -> (tree::Function, tree::Function, tree::Function) {
    let mut outer = made_with(0, param(0));
    outer.push(bound_to(0, 1, 0x200));
    outer.push(eval(local_call(0x90, vec![local(1)])));
    let mut inner = made_with(2, param(1));
    inner.push(bound_to(2, 3, 0x300));
    inner.push(eval(local_call(0x90, vec![local(3), field(param(0), 8)])));
    let innermost = vec![eval(local_call(0x80, vec![field(param(0), 8), param(1)]))];
    let function = |at: u32, body: Vec<tree::Stmt>| tree::Function {
        head: head(at, 2),
        body,
    };
    (
        function(0x40, outer),
        function(0x200, inner),
        function(0x300, innermost),
    )
}

#[test]
fn a_lambda_bound_inside_a_lambda_written_in_place_is_written_in_place_in_it_and_reads_back() {
    let (binder, outer, inner) = nested();
    let mut lambdas = Lambdas::new();
    lambdas.insert(0x200, &outer);
    lambdas.insert(0x300, &inner);
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    let sited = bound_in_place(&binder, &lambdas, &cx);
    assert_eq!(sited.iter().copied().collect::<Vec<u32>>(), [0x200]);
    let method = Method::free(binder.clone());
    let mut text = String::new();
    method_in(&mut text, &method, None, 0, &cx, &lambdas);
    let shown = "func_000090((Cell p1) => func_000080(local_2.f_8, p1), local_0.f_8);";
    assert!(text.contains(shown), "{text}");
    let read = |text: &str| {
        crate::gta6::script::reparse::agrees_source_binding(
            &binder, text, cx.options, cx.project, &lambdas, &sited, &names,
        )
    };
    assert_eq!(read(&text), Ok(()), "{text}");
    let changed = text.replace(
        shown,
        "func_000090((Cell p1) => func_000080(local_2.f_10, p1), local_0.f_8);",
    );
    assert_ne!(read(&changed), Ok(()), "{changed}");
    // The lambda written as a member of its class writes what it binds in place too.
    let member = Method {
        role: Role::Lambda,
        ..Method::free(outer.clone())
    };
    let mut text = String::new();
    method_in(&mut text, &member, None, 0, &cx, &lambdas);
    assert!(
        text.contains("func_000090((Cell p1) => func_000080(local_2.f_8, p1), p0.f_8);"),
        "{text}"
    );

    // The export puts both bodies in place: the inner one is bound by a lambda.
    let mut unit = Unit::flat(PROGRAM, Vec::new(), vec![binder.clone()]);
    unit.classes.push(closure_class(outer.clone()));
    unit.classes.push(Class {
        key: TypeKey(0xCE),
        ..closure_class(inner.clone())
    });
    let placed = crate::gta6::script::emit::in_place(&unit, &cx);
    assert_eq!(placed.keys().copied().collect::<Vec<u32>>(), [0x200, 0x300]);
}

/// The closure class `type_00000000000000CE`, which the compiler made for the scope of a lambda.
const INNER: TypeKey = TypeKey(0xCE);

fn inner_type() -> VmType {
    VmType {
        name: "type_00000000000000CE".to_owned(),
        ..closure_type()
    }
}

/// A function at 0x40 binds the lambda at 0x200 to a closure object given `p2`; that lambda gives its own object and its `p1` to an object of a class nested in the first and binds the lambda at 0x300 to it, which reads `p2` through the one and `p1` through the other; `after` follows in the lambda at 0x300.
fn chained(after: Vec<tree::Stmt>) -> Unit {
    chained_from(param(2), after)
}

/// [`chained`], the binder's closure object given `first`.
fn chained_from(first: Expr, after: Vec<tree::Stmt>) -> Unit {
    let mut outer = made_with(0, first);
    outer.push(bound_to(0, 1, 0x200));
    outer.push(eval(local_call(0x90, vec![local(1)])));
    let made = Stmt::Assign {
        target: Var::Local(2),
        value: Expr::NewObject(inner_type()),
    };
    let inner = vec![
        simple(made),
        given(Var::Local(2), 8, param(0)),
        given(Var::Local(2), 0x10, param(1)),
        bound_to(2, 3, 0x300),
        eval(local_call(0x90, vec![local(3)])),
    ];
    let read = local_call(
        0x80,
        vec![
            field(field(param(0), 8), 8),
            field(param(0), 0x10),
            param(1),
        ],
    );
    let mut innermost = vec![eval(read)];
    innermost.extend(after);
    let function = |at: u32, params: u32, body: Vec<tree::Stmt>| tree::Function {
        head: head(at, params),
        body,
    };
    let mut unit = Unit::flat(PROGRAM, Vec::new(), vec![function(0x40, 3, outer)]);
    let mut class = closure_class(function(0x200, 2, inner));
    class.nested.push(Class {
        key: INNER,
        ..closure_class(function(0x300, 2, innermost))
    });
    unit.classes.push(class);
    unit
}

/// What `unit` hides, and its function at 0x40 as the source level writes it.
fn hidden_and_written(unit: &Unit) -> (Hidden, String) {
    let names = Names::default();
    let project = installed(&[]);
    let cx = Context::new(&names, &project, Options::default());
    let lambdas = crate::gta6::script::emit::in_place(unit, &cx);
    let hidden = Hidden::of(unit, &lambdas, &cx);
    let mut out = String::new();
    method_hiding(
        &mut out,
        method_at(unit, 0x40),
        None,
        0,
        &cx,
        &lambdas,
        &hidden,
    );
    (hidden, out)
}

#[test]
fn a_closure_class_nested_in_another_is_written_nowhere_with_it_reading_through_the_outer_object() {
    let (hidden, text) = hidden_and_written(&chained(Vec::new()));
    assert!(hidden.hides(CLOSURE) && hidden.hides(INNER), "{text}");
    // The inner lambda reads the outer object's field as the variable the binder gave it, and
    // its own parameter goes by another name than the outer lambda's it reads.
    let inner = "func_000090((Cell p1_000300) => func_000080(p2, p1, p1_000300));";
    assert!(text.contains(inner), "{text}");
    assert!(!text.contains("type_00000000000000C"), "{text}");
    assert!(
        !text.contains("local_0") && !text.contains("local_2"),
        "{text}"
    );

    // ⚠ The inner lambda stores through the outer object: that field is the binder's variable,
    // which keeps its value, so neither class goes.
    let store = simple(Stmt::Store {
        kind: StoreKind::U64,
        addr: field(param(0), 8),
        offset: 8,
        value: param(1),
    });
    let (hidden, text) = hidden_and_written(&chained(vec![store]));
    assert!(!hidden.hides(CLOSURE) && !hidden.hides(INNER), "{text}");
    // ⚠ It reads the outer object whole: it reaches more than its fields.
    let whole = eval(local_call(0x91, vec![field(param(0), 8)]));
    let (hidden, text) = hidden_and_written(&chained(vec![whole]));
    assert!(!hidden.hides(CLOSURE) && !hidden.hides(INNER), "{text}");
}

/// A function at 0x40 that makes its closure object in `local_0`, stores `given` in it, binds the lambda at 0x200 to it in `local_1` and hands the delegate on, then runs `after`.
fn shaped_maker(given: Stmt, after: Vec<tree::Stmt>) -> tree::Function {
    let made = Stmt::Assign {
        target: Var::Local(0),
        value: Expr::NewObject(closure_type()),
    };
    let mut body = vec![simple(made), simple(given)];
    body.push(bound_here());
    body.push(eval(local_call(0x90, vec![local(1)])));
    body.extend(after);
    tree::Function {
        head: head(0x40, 3),
        body,
    }
}

/// The lambda at 0x200 that hands `read` of its object and its parameter on.
fn shaped_lambda(read: Expr) -> tree::Function {
    tree::Function {
        head: head(0x200, 2),
        body: vec![eval(local_call(0x80, vec![read, param(1)]))],
    }
}

/// Whether the class of the lambda `body`, of the field `field`, is hidden, with the binder as the source level writes it.
fn shaped_hidden(binder: tree::Function, body: tree::Function, field: Field) -> (bool, String) {
    let project = installed(&[]);
    let mut unit = Unit::flat(PROGRAM, Vec::new(), vec![binder]);
    unit.classes.push(closure_with(body, vec![field]));
    let hides = hidden_in(&unit, &project, Options::default()).hides(CLOSURE);
    (hides, written(&unit, &project, 0x40, None, true))
}

#[test]
fn a_field_of_four_bytes_stored_and_read_within_them_reads_as_a_variable_of_its_own() {
    let int = Field {
        offset: 8,
        bytes: 4,
        kind: Kind::I32,
        is_static: false,
    };
    let narrow = |ty: Scalar| Expr::Load {
        ty,
        addr: Box::new(param(0)),
        offset: 8,
    };
    let store = |kind: StoreKind| Stmt::Store {
        kind,
        addr: local(0),
        offset: 8,
        value: param(2),
    };
    let unsigned = Expr::Load {
        ty: Scalar::U32,
        addr: Box::new(local(0)),
        offset: 8,
    };
    let after = vec![eval(local_call(0x91, vec![unsigned]))];
    let binder = shaped_maker(store(StoreKind::I32), after);
    let (hides, text) = shaped_hidden(binder, shaped_lambda(narrow(Scalar::I32)), int.clone());
    assert!(hides, "{text}");
    // The variable is declared of the field's kind, so the cell given it is its low bytes unasked.
    assert!(text.contains("int local_4 = p2;"), "{text}");
    assert!(text.contains("=> func_000080(local_4, p1));"), "{text}");
    assert!(text.contains("func_000091((uint)local_4);"), "{text}");
    assert!(
        !text.contains("local_0")
            && !text.contains("f_8")
            && !text.contains("type_00000000000000CD"),
        "{text}"
    );

    // ⚠ A store of fewer bytes than the field leaves the others as they were, and a load of the
    // whole cell reads past the field: the class stays.
    let binder = shaped_maker(store(StoreKind::U8), Vec::new());
    let (hides, text) = shaped_hidden(binder, shaped_lambda(narrow(Scalar::I32)), int.clone());
    assert!(!hides, "{text}");
    let binder = shaped_maker(store(StoreKind::I32), Vec::new());
    let (hides, text) = shaped_hidden(binder, shaped_lambda(narrow(Scalar::U64)), int);
    assert!(!hides, "{text}");
}

#[test]
fn a_field_of_two_cells_stored_and_read_whole_or_by_its_cells_reads_as_a_variable_of_its_own() {
    let pair = Field {
        offset: 8,
        bytes: 16,
        kind: Kind::Unknown,
        is_static: false,
    };
    let made = Expr::Call {
        callee: Callee::Local {
            at: 0x70,
            name: "func_000070".to_owned(),
        },
        args: Vec::new(),
        returns: Some(2),
    };
    let store = Stmt::StoreBytes {
        addr: local(0),
        offset: 8,
        bytes: 16,
        value: made,
    };
    let whole = Expr::LoadBytes {
        addr: Box::new(param(0)),
        offset: 8,
        bytes: 16,
    };
    let second = Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(local(0)),
        offset: 0x10,
    };
    let after = vec![eval(local_call(0x91, vec![second]))];
    let binder = shaped_maker(store.clone(), after);
    let (hides, text) = shaped_hidden(binder, shaped_lambda(whole), pair.clone());
    assert!(hides, "{text}");
    assert!(text.contains("local_4 = func_000070();"), "{text}");
    assert!(text.contains("=> func_000080(local_4, p1));"), "{text}");
    assert!(text.contains("func_000091(local_4[1]);"), "{text}");
    assert!(!text.contains("type_00000000000000CD"), "{text}");

    // ⚠ Eight bytes of it read from its fourth byte on: the class stays.
    let across = Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(param(0)),
        offset: 0xC,
    };
    let (hides, text) = shaped_hidden(shaped_maker(store, Vec::new()), shaped_lambda(across), pair);
    assert!(!hides, "{text}");
}

#[test]
fn a_lambda_bound_at_two_places_each_writing_it_in_place_is_written_in_place_at_both() {
    let names = Names::default();
    let in_place = |unit: &Unit, project: &Project| {
        let cx = Context::new(&names, project, Options::default());
        let placed = crate::gta6::script::emit::in_place(unit, &cx);
        let hides = Hidden::of(unit, &placed, &cx).hides(CLOSURE);
        (placed.keys().copied().collect::<Vec<u32>>(), hides)
    };
    let project = installed(&[]);
    let at = |at: u32, mut f: tree::Function| {
        f.head = head(at, 3);
        f
    };
    let twice = unit_of(
        vec![
            maker(Vec::new(), Vec::new()),
            at(0x50, maker(Vec::new(), Vec::new())),
        ],
        lambda_body(),
    );
    assert_eq!(in_place(&twice, &project), (vec![0x200], true));
    // Read otherwise at the second place, each place writes the body as its binder reads it.
    let mut other = at(0x50, maker(Vec::new(), Vec::new()));
    other.body[1] = given(Var::Local(0), 8, param(1));
    let unlike = unit_of(vec![maker(Vec::new(), Vec::new()), other], lambda_body());
    assert_eq!(in_place(&unlike, &project), (vec![0x200], true));

    // ⚠ Called besides: the function is named where no body is written in place.
    // A block of sixteen statements is written at both; one of seventeen stays one member.
    let both = || {
        vec![
            maker(Vec::new(), Vec::new()),
            at(0x50, maker(Vec::new(), Vec::new())),
        ]
    };
    let mut block = lambda_body();
    for n in 0..15 {
        block.body.push(eval(local_call(0x81 + n, Vec::new())));
    }
    let short = unit_of(both(), block.clone());
    assert_eq!(in_place(&short, &project).0, [0x200]);
    block.body.push(eval(local_call(0xA0, Vec::new())));
    let blocks = unit_of(both(), block);
    assert_eq!(in_place(&blocks, &project), (Vec::new(), false));
    // ⚠ A branch is a statement, and so is each statement it holds.
    let mut branched = lambda_body();
    let then = (0..15)
        .map(|n| eval(local_call(0x81 + n, Vec::new())))
        .collect();
    branched.body.insert(
        0,
        tree::Stmt::If {
            cond: param(1),
            then,
            els: Vec::new(),
        },
    );
    let branched = unit_of(both(), branched);
    assert_eq!(in_place(&branched, &project), (Vec::new(), false));
    let call = eval(local_call(0x200, vec![param(0), param(1)]));
    let called = unit_of(
        vec![
            maker(Vec::new(), vec![call]),
            at(0x50, maker(Vec::new(), Vec::new())),
        ],
        lambda_body(),
    );
    assert_eq!(in_place(&called, &project), (Vec::new(), false));
    // ⚠ In a program another imports, a body the project does not prove unreached from there.
    let imported = installed(&[ELSEWHERE]);
    assert_eq!(in_place(&twice, &imported).0, Vec::<u32>::new());
    let mut proved = imported.clone();
    proved.outside.closed = vec![PROGRAM];
    assert_eq!(in_place(&twice, &proved).0, [0x200]);
}

/// [`installed`], where the function at 0x95 takes one cell, an address through which it touches `bytes` bytes and which it keeps where `kept`.
fn reaching(bytes: u32, kept: bool) -> Project {
    use crate::gta6::script::project::{reach::Reach, Param, Signature};
    let mut project = installed(&[]);
    let key = FunctionKey::new(PROGRAM, 0x95);
    let param = Param {
        kind: Kind::Pointer,
        cells: 1,
    };
    let signature = Signature {
        params: vec![param],
        returns: 0,
        result: Kind::Unknown,
    };
    project.signatures.insert(key, signature);
    let reach = Reach {
        bytes,
        dies: !kept,
        ..Reach::default()
    };
    project.reach.insert(key, BTreeMap::from([(0, reach)]));
    project
}

#[test]
fn a_field_whose_address_a_call_bounded_to_its_cell_is_handed_reads_as_a_variable_of_its_own() {
    let address = Expr::ByteOffset {
        addr: Box::new(local(0)),
        offset: Box::new(Expr::Const(Const::i32(8))),
    };
    let handed = eval(local_call(0x95, vec![address]));
    let unit = unit_with_field(vec![maker(Vec::new(), vec![handed])], lambda_body());
    let hidden = |project: &Project| hidden_in(&unit, project, Options::default()).hides(CLOSURE);
    let bounded = reaching(8, false);
    assert!(hidden(&bounded));
    let text = written(&unit, &bounded, 0x40, None, true);
    assert!(text.contains("local_4 = p2;"), "{text}");
    // A local captured by a lambda cannot have its address taken with `&` in C# (CS1686).
    assert!(text.contains("func_000095(addr(ref local_4));"), "{text}");
    assert!(text.contains("=> func_000080(local_4, p1));"), "{text}");
    assert!(!text.contains("type_00000000000000CD"), "{text}");
    // ⚠ A callee that may touch past the cell, one that keeps the address, and one no table bounds.
    assert!(!hidden(&reaching(16, false)));
    assert!(!hidden(&reaching(8, true)));
    assert!(!hidden(&installed(&[])));
}

#[test]
fn a_member_of_another_program_bound_to_an_object_is_its_method_group_where_no_other_goes_by_its_name(
) {
    let names = Names::default();
    let on = Options::default();
    let elsewhere = Expr::FunctionRef {
        program: ELSEWHERE,
        at: 0x200,
    };
    let group = |project: &Project, names: &Names| {
        let cx = Context::new(names, project, on);
        let head = head(0x40, 2);
        let mut out = String::new();
        let mut writer = Writer::in_context(&mut out, &cx, &head);
        writer.method_group(&local(1), &elsewhere)
    };
    let mut project = Project::default();
    let import = ImportInfo {
        program: ELSEWHERE,
        first: 0,
        end: 1,
    };
    let own = ProgramInfo {
        program: PROGRAM,
        imports: vec![import],
        ..ProgramInfo::default()
    };
    project.programs.insert(PROGRAM, own);
    // ⚠ A function its program writes free is no member of what it is bound to.
    assert_eq!(group(&project, &names), None);
    let member = crate::gta6::script::project::Member {
        owner: TypeKey(0xAB),
        role: Role::Lambda,
        is_static: false,
        slot: None,
    };
    let elsewhere_key = FunctionKey::new(ELSEWHERE, 0x200);
    project.members.insert(elsewhere_key, member.clone());
    assert_eq!(
        group(&project, &names).as_deref(),
        Some("local_1.func_000200")
    );
    let mut free = project.clone();
    let alone = crate::gta6::script::project::Member {
        is_static: true,
        ..member
    };
    free.members.insert(elsewhere_key, alone);
    assert_eq!(group(&free, &names), None);
    // ⚠ A function of this program at that offset, one of another program it imports, a list's
    // name for the function, and a program this one does not import: the name would not say which.
    let mut clash = project.clone();
    let key = FunctionKey::new(PROGRAM, 0x200);
    clash.signatures.insert(key, Default::default());
    assert_eq!(group(&clash, &names), None);
    const THIRD: u32 = 0x99AA_BBCC;
    let mut third = project.clone();
    if let Some(own) = third.programs.get_mut(&PROGRAM) {
        own.imports.push(ImportInfo {
            program: THIRD,
            first: 1,
            end: 2,
        });
    }
    assert_eq!(
        group(&third, &names).as_deref(),
        Some("local_1.func_000200")
    );
    third
        .signatures
        .insert(FunctionKey::new(THIRD, 0x200), Default::default());
    assert_eq!(group(&third, &names), None);
    let mut named = Names::default();
    named
        .functions
        .insert(FunctionKey::new(ELSEWHERE, 0x200), "zq_Wake".to_owned());
    assert_eq!(group(&project, &named), None);
    assert_eq!(group(&installed(&[]), &names), None);

    // The way back: the delegate made and bound reads as that group, and as no other.
    let delegate = |function: Expr| {
        let ctor = Expr::Call {
            callee: Callee::Builtin {
                path: "System.Delegate.Ctor".to_owned(),
                ty: 9,
                method: 0,
            },
            args: vec![local(1), param(1), function],
            returns: Some(0),
        };
        let parts = vec![
            Stmt::Assign {
                target: Var::Local(1),
                value: Expr::NewObject(delegate_type()),
            },
            Stmt::Eval(ctor),
        ];
        tree::Function {
            head: head(0x40, 2),
            body: vec![
                construct(tree::Sugar::Group {
                    kind: tree::Group::Delegate,
                    parts,
                }),
                eval(local_call(0x90, vec![local(1)])),
            ],
        }
    };
    let f = delegate(elsewhere.clone());
    let cx = Context::new(&names, &project, on);
    let mut text = String::new();
    method_in(
        &mut text,
        &Method::free(f.clone()),
        None,
        0,
        &cx,
        &Lambdas::new(),
    );
    assert!(text.contains("func_000090(p1.func_000200);"), "{text}");
    let read = |f: &tree::Function, text: &str| {
        let none = (Lambdas::new(), BTreeSet::new());
        crate::gta6::script::reparse::agrees_source_binding(
            f, text, on, &project, &none.0, &none.1, &names,
        )
    };
    assert_eq!(read(&f, &text), Ok(()), "{text}");
    let other = delegate(Expr::FunctionRef {
        program: ELSEWHERE,
        at: 0x210,
    });
    assert_ne!(read(&other, &text), Ok(()), "{text}");
}

#[test]
fn a_closure_object_made_anew_each_round_of_a_loop_in_its_own_variable_has_its_lambda_in_place() {
    // A loop whose body makes the object, gives it `p2` or `local_5` and binds the lambda at 0x200.
    let looped = |given: Expr, after: Vec<tree::Stmt>| {
        let mut round = vec![simple(Stmt::Assign {
            target: Var::Local(5),
            value: local_call(0x94, Vec::new()),
        })];
        round.extend(made_with(0, given));
        round.push(bound_here());
        round.push(eval(local_call(0x90, vec![local(1)])));
        let mut body = vec![tree::Stmt::While {
            cond: param(1),
            body: round,
        }];
        body.extend(after);
        let mut f = tree::Function {
            head: head(0x40, 3),
            body,
        };
        f.head.locals = 6;
        f
    };
    let body = lambda_body();
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    let mut lambdas = Lambdas::new();
    lambdas.insert(0x200, &body);
    let sited = |f: &tree::Function| bound_in_place(f, &lambdas, &cx).len();
    assert_eq!(sited(&looped(param(2), Vec::new())), 1);
    // ⚠ The object read after the loop: its variable is one over the rounds.
    let after = vec![eval(local_call(0x91, vec![local(0)]))];
    assert_eq!(sited(&looped(param(2), after)), 0);

    // Hidden, a field reads as the parameter it was given; one given a variable of the round is
    // a variable of its own, made each round.
    let project = installed(&[]);
    let hidden = |given: Expr| {
        let unit = unit_with_field(vec![looped(given, Vec::new())], lambda_body());
        let hides = hidden_in(&unit, &project, Options::default()).hides(CLOSURE);
        (hides, written(&unit, &project, 0x40, None, true))
    };
    let (hides, text) = hidden(param(2));
    assert!(hides && text.contains("=> func_000080(p2, p1));"), "{text}");
    let (hides, text) = hidden(local(5));
    assert!(hides, "{text}");
    assert!(
        text.contains("local_6 = local_5;") && text.contains("=> func_000080(local_6, p1));"),
        "{text}"
    );
    // ⚠ Declared in the loop's body: each round's lambda holds a variable of its own.
    let (before, within) = text.split_once("while (p1)").unwrap_or_default();
    assert!(!before.contains("local_6"), "{text}");
    assert!(within.trim_start().starts_with('{'), "{text}");
    assert!(within.contains("Cell local_6 = local_5;"), "{text}");
}

#[test]
fn a_narrow_field_of_the_outer_object_read_through_the_inner_one_reads_as_its_variable() {
    let narrow = Expr::Load {
        ty: Scalar::I32,
        addr: Box::new(field(param(0), 8)),
        offset: 0x10,
    };
    let mut unit = chained(vec![eval(local_call(0x82, vec![narrow]))]);
    unit.classes[0].fields = vec![Field {
        offset: 0x10,
        bytes: 4,
        kind: Kind::I32,
        is_static: false,
    }];
    let store = simple(Stmt::Store {
        kind: StoreKind::I32,
        addr: local(0),
        offset: 0x10,
        value: param(1),
    });
    unit.functions[0].function.body.insert(2, store);
    let (hidden, text) = hidden_and_written(&unit);
    assert!(hidden.hides(CLOSURE) && hidden.hides(INNER), "{text}");
    assert!(text.contains("int local_4 = p1;"), "{text}");
    assert!(text.contains("func_000082(local_4);"), "{text}");
}

#[test]
fn a_making_that_builds_what_a_field_is_given_reads_as_the_field_given_what_it_builds() {
    // `local_0 = new CD { f_8 = new AB { f_8 = <given> } }`, as the constructors pass groups it.
    let making = |given: Expr| {
        let parts = vec![
            Stmt::Assign {
                target: Var::Local(0),
                value: Expr::NewObject(closure_type()),
            },
            Stmt::Assign {
                target: Var::Local(3),
                value: Expr::NewObject(object()),
            },
            Stmt::Store {
                kind: StoreKind::U64,
                addr: local(3),
                offset: 8,
                value: given,
            },
            Stmt::Store {
                kind: StoreKind::U64,
                addr: local(0),
                offset: 8,
                value: local(3),
            },
        ];
        let mut binder = maker(Vec::new(), Vec::new());
        binder.body.splice(
            0..2,
            [construct(tree::Sugar::Group {
                kind: tree::Group::Construct,
                parts,
            })],
        );
        binder
    };
    let project = installed(&[]);
    let unit = unit_with_field(vec![making(param(2))], lambda_body());
    assert!(hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
    let text = written(&unit, &project, 0x40, None, true);
    assert!(
        text.contains("local_4 = new type_00000000000000AB { f_8 = p2 };"),
        "{text}"
    );
    assert!(text.contains("=> func_000080(local_4, p1));"), "{text}");
    assert!(!text.contains("type_00000000000000CD"), "{text}");
    // ⚠ What it builds holds the object itself.
    let unit = unit_with_field(vec![making(local(0))], lambda_body());
    assert!(!hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
}

#[test]
fn a_variable_of_the_outer_lambda_reads_by_the_name_the_outer_lambda_is_written_with() {
    // The binder gives the outer object its `p1`, the outer lambda gives the inner object its own
    // `p1`: written in place, the outer lambda's goes by another name, and the inner lambda reads
    // each by the name it is written with.
    let (hidden, text) = hidden_and_written(&chained_from(param(1), Vec::new()));
    assert!(hidden.hides(CLOSURE) && hidden.hides(INNER), "{text}");
    assert!(text.contains("func_000090((Cell p1_000200) =>"), "{text}");
    let inner = "func_000090((Cell p1_000300) => func_000080(p1, p1_000200, p1_000300));";
    assert!(text.contains(inner), "{text}");
}

/// The binder at 0x40 gives its object `p1` at 8 and binds the lambda at 0x200 to it; that lambda gives an object of a class beside the first its own `p1` at 0x10 and binds the lambda at 0x300, which reads that field; the unit holds the two classes in the order `inner_first` says.
fn siblings(inner_first: bool) -> Unit {
    let mut outer = made_with(0, param(1));
    outer.push(bound_to(0, 1, 0x200));
    outer.push(eval(local_call(0x90, vec![local(1)])));
    let made = Stmt::Assign {
        target: Var::Local(2),
        value: Expr::NewObject(inner_type()),
    };
    let inner = vec![
        simple(made),
        given(Var::Local(2), 0x10, param(1)),
        bound_to(2, 3, 0x300),
        eval(local_call(0x90, vec![local(3), field(param(0), 8)])),
    ];
    let innermost = vec![eval(local_call(
        0x80,
        vec![field(param(0), 0x10), param(1)],
    ))];
    let function = |at: u32, params: u32, body: Vec<tree::Stmt>| tree::Function {
        head: head(at, params),
        body,
    };
    let mut unit = Unit::flat(PROGRAM, Vec::new(), vec![function(0x40, 3, outer)]);
    let class = closure_class(function(0x200, 2, inner));
    let beside = Class {
        key: INNER,
        ..closure_class(function(0x300, 2, innermost))
    };
    match inner_first {
        true => unit.classes.extend([beside, class]),
        false => unit.classes.extend([class, beside]),
    }
    unit
}

#[test]
fn a_lambda_reads_the_variables_of_the_lambda_that_binds_it_by_their_written_names_in_either_order_of_their_classes(
) {
    let (hidden, first) = hidden_and_written(&siblings(false));
    assert!(hidden.hides(CLOSURE) && hidden.hides(INNER), "{first}");
    assert!(first.contains("(Cell p1_000200) =>"), "{first}");
    // The inner lambda's field holds the outer lambda's `p1`, which goes by another name there.
    assert!(first.contains("func_000080(p1_000200, "), "{first}");
    let (hidden, second) = hidden_and_written(&siblings(true));
    assert!(hidden.hides(CLOSURE) && hidden.hides(INNER), "{second}");
    assert_eq!(first, second);
}

/// The binder at 0x40 stores `p2` to the four-byte field at 8 of `kind` and hands on the field read as `ty`; its lambda reads the field as `in_lambda`.
fn narrow_of_kind(kind: Kind, ty: Scalar, in_lambda: Scalar) -> (bool, String) {
    let field = Field {
        offset: 8,
        bytes: 4,
        kind,
        is_static: false,
    };
    let store = Stmt::Store {
        kind: StoreKind::I32,
        addr: local(0),
        offset: 8,
        value: param(2),
    };
    let read = Expr::Load {
        ty,
        addr: Box::new(local(0)),
        offset: 8,
    };
    let binder = shaped_maker(store, vec![eval(local_call(0x91, vec![read]))]);
    let lambda = shaped_lambda(Expr::Load {
        ty: in_lambda,
        addr: Box::new(param(0)),
        offset: 8,
    });
    shaped_hidden(binder, lambda, field)
}

#[test]
fn a_narrow_field_reads_as_a_variable_that_holds_its_bytes_as_its_own_kind_widens_them() {
    // A uint read as a signed int: the variable is the uint, read as an int where the code does.
    let (hides, text) = narrow_of_kind(Kind::U32, Scalar::I32, Scalar::U32);
    assert!(hides, "{text}");
    assert!(text.contains("uint local_4 = p2;"), "{text}");
    assert!(text.contains("func_000091((int)local_4);"), "{text}");
    assert!(text.contains("=> func_000080(local_4, p1));"), "{text}");
    // A float: its bits, read as the float the lambda reads.
    let (hides, text) = narrow_of_kind(Kind::F32, Scalar::F32, Scalar::F32);
    assert!(hides, "{text}");
    assert!(text.contains("local_4 = as_f32(p2);"), "{text}");
    assert!(text.contains("=> func_000080(local_4, p1));"), "{text}");
    // Of no stated kind: the bytes widened by their sign, an int's.
    let (hides, text) = narrow_of_kind(Kind::Unknown, Scalar::U32, Scalar::I32);
    assert!(hides, "{text}");
    assert!(text.contains("int local_4 = p2;"), "{text}");
    assert!(text.contains("func_000091((uint)local_4);"), "{text}");
}

#[test]
fn a_four_byte_int_field_stepped_reads_as_its_variable_stepped() {
    // The binder gives the field nought, steps it while it is under `p2`, and its lambda reads it.
    let stepped = |kind: Kind| {
        let field = Field {
            offset: 8,
            bytes: 4,
            kind,
            is_static: false,
        };
        let read = |object: Expr| Expr::Load {
            ty: Scalar::I32,
            addr: Box::new(object),
            offset: 8,
        };
        let store = Stmt::Store {
            kind: StoreKind::I32,
            addr: local(0),
            offset: 8,
            value: zero(),
        };
        let step = simple(Stmt::StepI32 {
            addr: local(0),
            offset: 8,
            down: false,
        });
        let cond = Expr::Binary {
            op: BinOp::Lt,
            at: Kind::I32,
            l: Box::new(read(local(0))),
            r: Box::new(param(2)),
        };
        let looped = tree::Stmt::While {
            cond,
            body: vec![step],
        };
        let binder = shaped_maker(store, vec![looped]);
        shaped_hidden(binder, shaped_lambda(read(param(0))), field)
    };
    let (hides, text) = stepped(Kind::I32);
    assert!(hides, "{text}");
    assert!(text.contains("local_4++;"), "{text}");
    assert!(text.contains("=> func_000080(local_4, p1));"), "{text}");
    assert!(!text.contains("type_00000000000000CD"), "{text}");
    // ⚠ A step of a float's four bytes works on its bits as an int: the class stays.
    let (hides, text) = stepped(Kind::F32);
    assert!(!hides, "{text}");
}

#[test]
fn a_making_before_labels_only_what_follows_it_jumps_to_reads_its_object_away() {
    // The binder makes its object, binds the lambda at 0x200 and hands it on, then jumps past a
    // call to a label below it; `before` stands ahead of the making.
    let jumping = |before: Vec<tree::Stmt>| {
        let label = tree::Label::Block(7);
        let mut body = before;
        body.extend(made_with(0, param(2)));
        body.push(bound_here());
        body.push(eval(local_call(0x90, vec![local(1)])));
        body.push(tree::Stmt::If {
            cond: param(1),
            then: vec![tree::Stmt::Goto(label)],
            els: Vec::new(),
        });
        body.push(eval(local_call(0x91, Vec::new())));
        body.push(tree::Stmt::Label(label));
        body.push(eval(local_call(0x92, Vec::new())));
        tree::Function {
            head: head(0x40, 3),
            body,
        }
    };
    let project = installed(&[]);
    let unit = unit_with_field(vec![jumping(Vec::new())], lambda_body());
    assert!(hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
    let text = written(&unit, &project, 0x40, None, true);
    assert!(text.contains("=> func_000080(p2, p1));"), "{text}");
    assert!(!text.contains("type_00000000000000CD"), "{text}");
    // ⚠ A jump from ahead of the making to the label below it skips the making.
    let ahead = vec![tree::Stmt::If {
        cond: param(2),
        then: vec![tree::Stmt::Goto(tree::Label::Block(7))],
        els: Vec::new(),
    }];
    let unit = unit_with_field(vec![jumping(ahead)], lambda_body());
    assert!(!hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
}

#[test]
fn a_lambda_two_binders_read_apart_is_written_at_each_as_its_binder_reads_it() {
    let names = Names::default();
    let project = installed(&[]);
    let cx = Context::new(&names, &project, Options::default());
    let at = |at: u32, mut f: tree::Function| {
        f.head = head(at, 3);
        f
    };
    // The binder at 0x50 gives the field `p1`, the one at 0x40 `p2`.
    let mut other = at(0x50, maker(Vec::new(), Vec::new()));
    other.body[1] = given(Var::Local(0), 8, param(1));
    let unit = unit_of(vec![maker(Vec::new(), Vec::new()), other], lambda_body());
    let placed = crate::gta6::script::emit::in_place(&unit, &cx);
    let hidden = Hidden::of(&unit, &placed, &cx);
    assert!(hidden.hides(CLOSURE));
    let text = |at: u32| {
        let mut out = String::new();
        let method = method_at(&unit, at);
        method_hiding(&mut out, method, None, 0, &cx, &placed, &hidden);
        out
    };
    let (first, second) = (text(0x40), text(0x50));
    assert!(first.contains("func_000080(p2, "), "{first}");
    assert!(second.contains("func_000080(p1, "), "{second}");
    assert!(
        !first.contains("f_8") && !second.contains("f_8"),
        "{first}{second}"
    );
}

#[test]
fn property_accessors_and_async_or_yield_methods_dissolve_closure_classes() {
    let project = installed(&[]);
    let owner = TypeKey(0xAB);

    // A property setter captures its `value` parameter (`p1`); dissolved, the lambda reads `value`.
    let mut setter_fn = tree::Function {
        head: head(0x40, 2),
        body: vec![
            simple(Stmt::Assign {
                target: Var::Local(0),
                value: Expr::NewObject(closure_type()),
            }),
            given(Var::Local(0), 8, param(1)),
            bound_here(),
            eval(local_call(0x90, vec![local(1)])),
        ],
    };
    setter_fn.head.name = "set_Prop".to_owned();
    let setter_owner = Class {
        key: owner,
        kind: ClassKind::Class,
        base: None,
        interfaces: Vec::new(),
        fields: Vec::new(),
        methods: vec![Method {
            role: Role::Setter,
            is_static: false,
            ..Method::free(setter_fn)
        }],
        nested: Vec::new(),
    };
    let mut unit = Unit::flat(PROGRAM, Vec::new(), Vec::new());
    unit.classes
        .extend([setter_owner, closure_class(lambda_body())]);
    assert!(hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
    let text = written(&unit, &project, 0x40, Some((owner, "Owner")), true);
    assert!(text.contains("=> func_000080(value, p1));"), "{text}");
    assert!(!text.contains("type_00000000000000CD"), "{text}");

    // A property getter captures `this` (`p0`); dissolved, the lambda reads `this`.
    let mut getter_head = head(0x40, 1);
    getter_head.name = "get_Prop".to_owned();
    getter_head.returns = Returns::Cell;
    let getter_fn = tree::Function {
        head: getter_head,
        body: vec![
            simple(Stmt::Assign {
                target: Var::Local(0),
                value: Expr::NewObject(closure_type()),
            }),
            given(Var::Local(0), 8, param(0)),
            bound_here(),
            tree::Stmt::Return(Some(local(1))),
        ],
    };
    let getter_owner = Class {
        key: owner,
        kind: ClassKind::Class,
        base: None,
        interfaces: Vec::new(),
        fields: Vec::new(),
        methods: vec![Method {
            role: Role::Getter,
            is_static: false,
            ..Method::free(getter_fn)
        }],
        nested: Vec::new(),
    };
    let mut unit = Unit::flat(PROGRAM, Vec::new(), Vec::new());
    unit.classes
        .extend([getter_owner, closure_class(lambda_body())]);
    assert!(hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
    let text = written(&unit, &project, 0x40, Some((owner, "Owner")), true);
    assert!(text.contains("=> func_000080(this, p1);"), "{text}");
    assert!(!text.contains("type_00000000000000CD"), "{text}");

    // An async method with an `await` dissolves its closure class.
    let awaited = construct(tree::Sugar::Await {
        before: Vec::new(),
        ready: param(1),
        suspend: vec![tree::Stmt::Return(None)],
        resumed: tree::Label::Block(3),
        resume: Vec::new(),
        after: Vec::new(),
    });
    let async_fn = maker(Vec::new(), vec![awaited]);
    let mut unit = Unit::flat(PROGRAM, Vec::new(), Vec::new());
    unit.functions.push(Method {
        is_async: true,
        ..Method::free(async_fn)
    });
    unit.classes.push(closure_class(lambda_body()));
    assert!(hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
    let text = written(&unit, &project, 0x40, None, true);
    assert!(text.contains("=> func_000080(p2, p1));"), "{text}");
    assert!(!text.contains("type_00000000000000CD"), "{text}");

    // A method holding a `yield` also dissolves its closure class.
    let yielded = construct(tree::Sugar::Yield {
        value: Vec::new(),
        suspend: vec![tree::Stmt::Return(None)],
        resumed: tree::Label::Block(4),
        resume: Vec::new(),
    });
    let unit = unit_of(vec![maker(Vec::new(), vec![yielded])], lambda_body());
    assert!(hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
}

#[test]
fn a_closure_class_with_a_trivial_empty_constructor_is_hidden_when_nothing_else_calls_it() {
    let project = installed(&[]);
    let ctor_method = |body: Vec<tree::Stmt>| Method {
        role: Role::Constructor,
        is_static: false,
        ..Method::free(tree::Function {
            head: head(0x180, 1),
            body,
        })
    };
    let class_with_ctor = |ctor_body: Vec<tree::Stmt>| {
        let mut class = closure_class(lambda_body());
        class.methods.insert(0, ctor_method(ctor_body));
        class
    };

    // Standalone call to a trivial `return;` constructor right after `new`.
    let mut standalone = maker(Vec::new(), Vec::new());
    standalone
        .body
        .insert(1, eval(local_call(0x180, vec![local(0)])));
    let mut unit = Unit::flat(PROGRAM, Vec::new(), vec![standalone]);
    unit.classes
        .push(class_with_ctor(vec![tree::Stmt::Return(None)]));
    assert!(hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
    let text = written(&unit, &project, 0x40, None, true);
    assert!(text.contains("=> func_000080(p2, p1));"), "{text}");
    assert!(
        !text.contains("func_000180") && !text.contains("type_00000000000000CD"),
        "{text}"
    );

    // Grouped `Group::Construct` holding a trivial empty constructor call.
    let mut grouped = maker(Vec::new(), Vec::new());
    let parts = vec![
        Stmt::Assign {
            target: Var::Local(0),
            value: Expr::NewObject(closure_type()),
        },
        Stmt::Eval(local_call(0x180, vec![local(0)])),
        Stmt::Store {
            kind: StoreKind::U64,
            addr: local(0),
            offset: 8,
            value: param(2),
        },
    ];
    grouped.body.splice(
        0..2,
        [construct(tree::Sugar::Group {
            kind: tree::Group::Construct,
            parts,
        })],
    );
    let mut unit = Unit::flat(PROGRAM, Vec::new(), vec![grouped.clone()]);
    unit.classes.push(class_with_ctor(Vec::new()));
    assert!(hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
    let text = written(&unit, &project, 0x40, None, true);
    assert!(text.contains("=> func_000080(p2, p1));"), "{text}");
    assert!(!text.contains("func_000180"), "{text}");

    // ⚠ A non-empty constructor keeps the closure class.
    let mut unit = Unit::flat(PROGRAM, Vec::new(), vec![grouped.clone()]);
    unit.classes
        .push(class_with_ctor(vec![eval(local_call(0x99, Vec::new()))]));
    assert!(!hidden_in(&unit, &project, Options::default()).hides(CLOSURE));

    // ⚠ Another function calling the trivial constructor keeps the closure class.
    let other = tree::Function {
        head: head(0x60, 1),
        body: vec![eval(local_call(0x180, vec![param(0)]))],
    };
    let mut unit = Unit::flat(PROGRAM, Vec::new(), vec![grouped, other]);
    unit.classes.push(class_with_ctor(Vec::new()));
    assert!(!hidden_in(&unit, &project, Options::default()).hides(CLOSURE));
}

#[test]
fn a_twelve_byte_vector3_field_reads_as_a_vector3_variable_components_and_clear() {
    let vec_field = Field {
        offset: 8,
        bytes: 12,
        kind: Kind::Vector,
        is_static: false,
    };
    let made = Expr::Call {
        callee: Callee::Local {
            at: 0x70,
            name: "func_000070".to_owned(),
        },
        args: Vec::new(),
        returns: Some(2),
    };
    let store = Stmt::StoreBytes {
        addr: local(0),
        offset: 8,
        bytes: 12,
        value: made,
    };
    let read_y = Expr::Load {
        ty: Scalar::F32,
        addr: Box::new(local(0)),
        offset: 12,
    };
    let clear = simple(Stmt::ZeroBytes {
        addr: Expr::ByteOffset {
            addr: Box::new(local(0)),
            offset: Box::new(Expr::Const(Const::i32(8))),
        },
        bytes: 12,
    });
    let after = vec![eval(local_call(0x91, vec![read_y])), clear];
    let binder = shaped_maker(store.clone(), after);
    let whole = Expr::LoadBytes {
        addr: Box::new(param(0)),
        offset: 8,
        bytes: 12,
    };
    let read_x = Expr::Load {
        ty: Scalar::F32,
        addr: Box::new(param(0)),
        offset: 8,
    };
    let read_z = Expr::Load {
        ty: Scalar::F32,
        addr: Box::new(param(0)),
        offset: 16,
    };
    let body = tree::Function {
        head: head(0x200, 2),
        body: vec![
            eval(local_call(0x80, vec![whole, param(1)])),
            eval(local_call(0x81, vec![read_x, read_z])),
        ],
    };
    let (hides, text) = shaped_hidden(binder, body, vec_field.clone());
    assert!(hides, "{text}");
    assert!(text.contains("Vector3 local_4 = func_000070();"), "{text}");
    assert!(text.contains("func_000080(local_4, p1);"), "{text}");
    assert!(
        text.contains("func_000081(local_4.X, local_4.Z);"),
        "{text}"
    );
    assert!(text.contains("func_000091(local_4.Y);"), "{text}");
    assert!(text.contains("local_4 = default;"), "{text}");
    assert!(!text.contains("type_00000000000000CD"), "{text}");
    assert!(
        crate::gta6::script::reparse::parse(&text).is_ok(),
        "vector3 dissolved closure parses cleanly:\n{text}"
    );

    // ⚠ An 8-byte load at +8 reads bytes 8..16, past the 12-byte field: the class stays.
    let past = Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(param(0)),
        offset: 16,
    };
    let (hides, text) = shaped_hidden(
        shaped_maker(store, Vec::new()),
        shaped_lambda(past),
        vec_field,
    );
    assert!(!hides, "{text}");
}

#[test]
fn a_stateless_singleton_closure_class_with_cctor_is_hidden_and_round_trips() {
    let project = installed(&[]);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let singleton = Var::Global {
        program: PROGRAM,
        offset: 0x10,
        statics: true,
    };
    let bind_to_singleton = |into: u32, at: u32| {
        let lambda = Expr::sugar(
            ExprSugar::Lambda,
            Expr::FunctionRef {
                program: PROGRAM,
                at,
            },
        );
        let ctor = Expr::Call {
            callee: Callee::Builtin {
                path: "System.Delegate.Ctor".to_owned(),
                ty: 9,
                method: 0,
            },
            args: vec![local(into), Expr::Var(singleton), lambda],
            returns: Some(0),
        };
        let parts = vec![
            Stmt::Assign {
                target: Var::Local(into),
                value: Expr::NewObject(delegate_type()),
            },
            Stmt::Eval(ctor),
        ];
        construct(tree::Sugar::Group {
            kind: tree::Group::Delegate,
            parts,
        })
    };
    let stateless_lambda = |at: u32, callee: u32| tree::Function {
        head: head(at, 2),
        body: vec![eval(local_call(callee, vec![param(1)]))],
    };
    let ctor_method = Method {
        role: Role::Constructor,
        is_static: false,
        ..Method::free(tree::Function {
            head: head(0x180, 1),
            body: vec![tree::Stmt::Return(None)],
        })
    };
    let cctor_method = Method {
        role: Role::StaticConstructor,
        is_static: true,
        ..Method::free(tree::Function {
            head: head(0x190, 0),
            body: vec![
                simple(Stmt::Assign {
                    target: singleton,
                    value: Expr::NewObject(closure_type()),
                }),
                eval(local_call(0x180, vec![Expr::Var(singleton)])),
                tree::Stmt::Return(None),
            ],
        })
    };
    let display_class = Class {
        key: CLOSURE,
        kind: ClassKind::Closure,
        base: None,
        interfaces: Vec::new(),
        fields: vec![Field {
            offset: 0,
            bytes: 8,
            kind: Kind::Object("type_00000000000000CD".to_owned()),
            is_static: true,
        }],
        methods: vec![
            ctor_method,
            cctor_method,
            Method {
                role: Role::Lambda,
                is_static: false,
                ..Method::free(stateless_lambda(0x200, 0x80))
            },
            Method {
                role: Role::Lambda,
                is_static: false,
                ..Method::free(stateless_lambda(0x210, 0x81))
            },
        ],
        nested: Vec::new(),
    };
    let binder_a = tree::Function {
        head: head(0x40, 1),
        body: vec![
            bind_to_singleton(1, 0x200),
            eval(local_call(0x90, vec![local(1)])),
        ],
    };
    let binder_b = tree::Function {
        head: head(0x50, 1),
        body: vec![
            bind_to_singleton(1, 0x210),
            eval(local_call(0x91, vec![local(1)])),
        ],
    };
    let mut unit = Unit::flat(
        PROGRAM,
        Vec::new(),
        vec![binder_a.clone(), binder_b.clone()],
    );
    unit.classes.push(display_class.clone());
    let placed = crate::gta6::script::emit::in_place(&unit, &cx);
    assert_eq!(
        placed.keys().copied().collect::<Vec<u32>>(),
        vec![0x200, 0x210]
    );
    let hidden = Hidden::of(&unit, &placed, &cx);
    assert!(hidden.hides(CLOSURE));
    let files = crate::gta6::script::emit::unit(&unit, &cx, &crate::gta6::script::Stats::default());
    let file_text = &files[0].text;
    assert!(
        !file_text.contains("class type_00000000000000CD"),
        "{file_text}"
    );
    assert!(
        file_text.contains("(Cell p1) => func_000080(p1)"),
        "{file_text}"
    );
    assert!(
        file_text.contains("(Cell p1) => func_000081(p1)"),
        "{file_text}"
    );
    for binder in [&binder_a, &binder_b] {
        let mut out = String::new();
        method_hiding(
            &mut out,
            &Method::free(binder.clone()),
            None,
            0,
            &cx,
            &placed,
            &hidden,
        );
        let sited = bound_in_place(binder, &placed, &cx);
        assert_eq!(
            crate::gta6::script::reparse::agrees_source_binding(
                binder, &out, cx.options, cx.project, &placed, &sited, &names,
            ),
            Ok(()),
            "{out}"
        );
    }

    // ⚠ If another function reads the singleton global directly, the `<>c` class stays.
    let reader = tree::Function {
        head: head(0x60, 0),
        body: vec![eval(local_call(0x92, vec![Expr::Var(singleton)]))],
    };
    let mut leaked = Unit::flat(
        PROGRAM,
        Vec::new(),
        vec![binder_a.clone(), binder_b.clone(), reader],
    );
    leaked.classes.push(display_class.clone());
    let placed_leaked = crate::gta6::script::emit::in_place(&leaked, &cx);
    assert!(!Hidden::of(&leaked, &placed_leaked, &cx).hides(CLOSURE));

    // Free `initialize` static constructor initializing `Static_10 = new <>c();` also dissolves.
    let mut init_head = head(0x10, 0);
    init_head.name = "initialize".to_owned();
    let init_fn = Method {
        role: Role::StaticConstructor,
        is_static: true,
        ..Method::free(tree::Function {
            head: init_head,
            body: vec![
                simple(Stmt::Assign {
                    target: singleton,
                    value: Expr::NewObject(closure_type()),
                }),
                eval(local_call(0x180, vec![Expr::Var(singleton)])),
                tree::Stmt::Return(None),
            ],
        })
    };
    let mut no_cctor_class = display_class;
    no_cctor_class
        .methods
        .retain(|m| m.role != Role::StaticConstructor);
    let mut unit_init = Unit::flat(PROGRAM, Vec::new(), vec![binder_a, binder_b]);
    unit_init.functions.insert(0, init_fn);
    unit_init.classes.push(no_cctor_class);
    let placed_init = crate::gta6::script::emit::in_place(&unit_init, &cx);
    let hidden_init = Hidden::of(&unit_init, &placed_init, &cx);
    assert!(hidden_init.hides(CLOSURE));
    assert!(hidden_init.rewrites(0x10));
    let mut init_text = String::new();
    method_hiding(
        &mut init_text,
        &unit_init.functions[0],
        None,
        0,
        &cx,
        &placed_init,
        &hidden_init,
    );
    assert!(!init_text.contains("type_00000000000000CD"), "{init_text}");
    assert!(
        crate::gta6::script::reparse::parse(&init_text).is_ok(),
        "{init_text}"
    );
}

#[test]
fn a_three_level_nested_closure_chain_and_narrow_before_steady_capture_dissolve() {
    const THIRD: TypeKey = TypeKey(0xCF);
    let third_type = VmType {
        name: "type_00000000000000CF".to_owned(),
        ..closure_type()
    };
    // Level 0 (0x40): stores narrow i32 counter at 0x10 BEFORE steady p2 at 8, binds 0x200.
    let mut outer = vec![
        simple(Stmt::Assign {
            target: Var::Local(0),
            value: Expr::NewObject(closure_type()),
        }),
        simple(Stmt::Store {
            kind: StoreKind::I32,
            addr: local(0),
            offset: 0x10,
            value: zero(),
        }),
        given(Var::Local(0), 8, param(2)),
    ];
    outer.push(bound_to(0, 1, 0x200));
    outer.push(eval(local_call(0x90, vec![local(1)])));
    // Level 1 (0x200): captures outer object (p0) at 8 and its own p1 at 0x10, binds 0x300.
    let mid = vec![
        simple(Stmt::Assign {
            target: Var::Local(2),
            value: Expr::NewObject(inner_type()),
        }),
        given(Var::Local(2), 8, param(0)),
        given(Var::Local(2), 0x10, param(1)),
        bound_to(2, 3, 0x300),
        eval(local_call(0x90, vec![local(3)])),
    ];
    // Level 2 (0x300): captures mid object (p0) at 8 and its own p1 at 0x10, binds 0x400.
    let inner = vec![
        simple(Stmt::Assign {
            target: Var::Local(2),
            value: Expr::NewObject(third_type),
        }),
        given(Var::Local(2), 8, param(0)),
        given(Var::Local(2), 0x10, param(1)),
        bound_to(2, 3, 0x400),
        eval(local_call(0x90, vec![local(3)])),
    ];
    // Level 3 (0x400): reads binder's p2 via 2 hops, mid's p1 via 1 hop, inner's p1 directly,
    // and increments binder's hoisted i32 counter via 2 hops!
    let outer_obj = field(field(param(0), 8), 8);
    let leaf = vec![
        simple(Stmt::StepI32 {
            addr: outer_obj.clone(),
            offset: 0x10,
            down: false,
        }),
        eval(local_call(
            0x80,
            vec![
                field(outer_obj, 8),
                field(field(param(0), 8), 0x10),
                field(param(0), 0x10),
                param(1),
            ],
        )),
    ];
    let function = |at: u32, params: u32, body: Vec<tree::Stmt>| tree::Function {
        head: head(at, params),
        body,
    };
    let mut unit = Unit::flat(PROGRAM, Vec::new(), vec![function(0x40, 3, outer)]);
    let mut c0 = closure_with(
        function(0x200, 2, mid),
        vec![Field {
            offset: 0x10,
            bytes: 4,
            kind: Kind::I32,
            is_static: false,
        }],
    );
    let mut c1 = Class {
        key: INNER,
        ..closure_class(function(0x300, 2, inner))
    };
    c1.nested.push(Class {
        key: THIRD,
        ..closure_class(function(0x400, 2, leaf))
    });
    c0.nested.push(c1);
    unit.classes.push(c0);
    let (hidden, text) = hidden_and_written(&unit);
    assert!(
        hidden.hides(CLOSURE) && hidden.hides(INNER) && hidden.hides(THIRD),
        "{text}"
    );
    assert!(text.contains("int local_4 = 0;"), "{text}");
    assert!(text.contains("local_4++;"), "{text}");
    assert!(
        text.contains("func_000080(p2, p1, p1_000300, p1_000400);"),
        "{text}"
    );
    assert!(!text.contains("type_00000000000000C"), "{text}");
    assert!(crate::gta6::script::reparse::parse(&text).is_ok(), "{text}");
}

#[test]
fn a_closure_allocated_inside_an_if_captures_an_outer_steady_local() {
    let mut f = tree::Function {
        head: head(0x40, 3),
        body: vec![
            simple(Stmt::Assign {
                target: Var::Local(2),
                value: local_call(0x92, Vec::new()),
            }),
            tree::Stmt::If {
                cond: param(1),
                then: vec![
                    simple(Stmt::Assign {
                        target: Var::Local(0),
                        value: Expr::NewObject(closure_type()),
                    }),
                    given(Var::Local(0), 8, local(2)),
                    bound_here(),
                    eval(local_call(0x90, vec![local(1)])),
                ],
                els: Vec::new(),
            },
        ],
    };
    f.head.locals = 4;
    // Note: `unit_of` has empty `class.fields`, so dissolution succeeds ONLY because `local_2` is
    // recognized as steady from the enclosing block's prefix!
    let unit = unit_of(vec![f], lambda_body());
    let (hidden, text) = hidden_and_written(&unit);
    assert!(hidden.hides(CLOSURE), "{text}");
    assert!(text.contains("=> func_000080(local_2, p1));"), "{text}");
    assert!(!text.contains("type_00000000000000CD"), "{text}");
    assert!(crate::gta6::script::reparse::parse(&text).is_ok(), "{text}");
}

/// The method of `unit` at `at`, free or of a class.
fn method_at(unit: &Unit, at: u32) -> &Method {
    let mut all = unit.functions.iter();
    let free = all.find(|m| m.function.head.at == at);
    let mut members = unit.classes.iter().flat_map(|class| class.methods.iter());
    free.or_else(|| members.find(|m| m.function.head.at == at))
        .expect("a method at that offset")
}

/// The method at `at` as the source level writes it: with the closure classes hidden where `hide`, as of old where not.
fn written(
    unit: &Unit,
    project: &Project,
    at: u32,
    class: Option<(TypeKey, &str)>,
    hide: bool,
) -> String {
    let names = Names::default();
    let cx = Context::new(&names, project, Options::default());
    let lambdas = every_lambda(unit);
    let hidden = match hide {
        true => Hidden::of(unit, &lambdas, &cx),
        false => Hidden::default(),
    };
    let mut out = String::new();
    method_hiding(
        &mut out,
        method_at(unit, at),
        class,
        0,
        &cx,
        &lambdas,
        &hidden,
    );
    out
}

use std::collections::BTreeMap;

use super::*;
use crate::gta6::script::ir::{self, Callee, Const, Head, Returns, VarInfo};
use crate::gta6::script::names::Names;

fn temp(at: u32) -> Var {
    Var::Value { at, index: 0 }
}

fn set(var: Var, value: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Assign { target: var, value })
}

fn used(args: Vec<Expr>) -> Stmt {
    Stmt::Simple(ir::Stmt::Eval(Expr::Call {
        callee: Callee::Local {
            at: 0x200,
            name: "use".to_owned(),
        },
        args,
        returns: Some(0),
    }))
}

fn function(body: Vec<Stmt>, kinds: &[(Var, Kind, Width)]) -> tree::Function {
    let mut vars = BTreeMap::new();
    for (var, kind, width) in kinds {
        let mut info = VarInfo::new(*width);
        info.kind = kind.clone();
        vars.insert(*var, info);
    }
    tree::Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at: 0x10,
            name: "func_000010".to_owned(),
            returns: Returns::Void,
            params: 1,
            locals: 2,
            vars,
            incomplete: None,
        },
        body,
    }
}

fn name_of(f: &tree::Function, var: Var) -> Option<&str> {
    f.head.vars.get(&var).and_then(|info| info.name.as_deref())
}

#[test]
fn a_temporary_c_sharp_needs_a_variable_for_is_named_as_a_local_of_its_kind() {
    let p0 = Expr::Var(Var::Param(0));
    let (next, across, twice, held, wide) = (temp(1), temp(2), temp(3), temp(4), temp(5));
    let ordered = temp(6);
    let made = Expr::NewObject(ir::VmType {
        name: "type_0000000000000001".to_owned(),
        byte_size: 16,
        id: 1,
        flags: 0,
    });
    let body = vec![
        // An object made and read once by the statement after: written where it is read.
        set(next, made),
        used(vec![Expr::Var(next)]),
        // Read once, past a call.
        set(across, p0.clone()),
        used(Vec::new()),
        used(vec![Expr::Var(across)]),
        // Read twice.
        set(twice, p0.clone()),
        used(vec![Expr::Var(twice), Expr::Var(twice)]),
        // Its address taken.
        set(held, p0.clone()),
        used(vec![Expr::AddrOf { var: held, cell: 0 }]),
        // Of several cells, read straight after.
        set(wide, p0),
        used(vec![Expr::Var(wide)]),
        // Read once by the statement after, which the fold did not move it into.
        set(ordered, Expr::Const(Const::i32(5))),
        used(vec![Expr::Var(ordered)]),
    ];
    let mut f = function(
        body,
        &[
            (next, Kind::I32, Width::Cell),
            (across, Kind::Bool, Width::Cell),
            (twice, Kind::I32, Width::Cell),
            (held, Kind::Unknown, Width::Cell),
            (wide, Kind::Unknown, Width::Cells),
            (ordered, Kind::I32, Width::Cell),
        ],
    );
    named(&mut f, &Names::default());
    assert_eq!(name_of(&f, next), None);
    assert_eq!(name_of(&f, ordered), Some("num_2"));
    assert_eq!(name_of(&f, across), Some("flag"));
    assert_eq!(name_of(&f, twice), Some("num"));
    assert_eq!(name_of(&f, held), Some("cell"));
    assert_eq!(name_of(&f, wide), Some("cells"));
}

#[test]
fn a_name_taken_is_not_given_twice() {
    let p0 = Expr::Var(Var::Param(0));
    let (one, two) = (temp(1), temp(2));
    let body = vec![
        set(one, p0.clone()),
        set(two, p0),
        used(vec![Expr::Var(one), Expr::Var(two)]),
    ];
    let mut f = function(
        body,
        &[
            (one, Kind::Bool, Width::Cell),
            (two, Kind::Bool, Width::Cell),
        ],
    );
    let mut taken = VarInfo::new(Width::Cell);
    taken.name = Some("flag".to_owned());
    f.head.vars.insert(Var::Local(0), taken);
    named(&mut f, &Names::default());
    assert_eq!(name_of(&f, one), Some("flag_2"));
    assert_eq!(name_of(&f, two), Some("flag_3"));
}

#[test]
fn a_delegate_the_lists_name_is_a_callback_and_names_follow_the_text() {
    let p0 = Expr::Var(Var::Param(0));
    let (late, early, bound) = (temp(9), temp(1), temp(5));
    // `late` is a variable of a later slot that the text names first.
    let body = vec![
        set(late, p0.clone()),
        set(early, p0.clone()),
        set(bound, p0),
        used(Vec::new()),
        used(vec![Expr::Var(late), Expr::Var(early), Expr::Var(bound)]),
    ];
    let delegate = Kind::Object("type_8000000B".to_owned());
    let mut f = function(
        body,
        &[
            (late, Kind::I32, Width::Cell),
            (early, Kind::I32, Width::Cell),
            (bound, delegate, Width::Cell),
        ],
    );
    let mut names = Names::default();
    let types = "index\tname\tbyte_size\n11\tSystem.Delegate\t8\n";
    assert_eq!(names.read_list("types", types), Ok(1));
    named(&mut f, &names);
    assert_eq!(name_of(&f, late), Some("num"));
    assert_eq!(name_of(&f, early), Some("num_2"));
    assert_eq!(name_of(&f, bound), Some("callback"));
}

#[test]
fn a_lambda_s_temporary_hides_no_name_of_its_binder() {
    use crate::gta6::script::class::{Class, ClassKind, Method, Role, Unit};
    use crate::gta6::script::ir::TypeKey;
    let (outer, inner) = (temp(1), temp(2));
    let mut binder = function(
        vec![set(
            outer,
            Expr::FunctionRef {
                program: 1,
                at: 0x40,
            },
        )],
        &[(outer, Kind::I32, Width::Cell)],
    );
    let mut lambda = function(
        vec![set(inner, Expr::Const(Const::i32(1)))],
        &[(inner, Kind::I32, Width::Cell)],
    );
    lambda.head.at = 0x40;
    lambda.head.name = "func_000040".to_owned();
    for (f, var) in [(&mut binder, outer), (&mut lambda, inner)] {
        if let Some(info) = f.head.vars.get_mut(&var) {
            info.name = Some("num".to_owned());
        }
    }
    let mut method = Method::free(lambda);
    method.role = Role::Lambda;
    let closure = Class {
        key: TypeKey(7),
        kind: ClassKind::Closure,
        base: None,
        interfaces: Vec::new(),
        fields: Vec::new(),
        methods: vec![method],
        nested: Vec::new(),
    };
    let mut unit = Unit {
        program: 1,
        imports: Vec::new(),
        classes: vec![closure],
        functions: vec![Method::free(binder)],
        front: None,
    };
    apart_in_place(&mut unit);
    let lambda = &unit.classes[0].methods[0].function;
    assert_eq!(name_of(lambda, inner), Some("num_2"));
    assert_eq!(name_of(&unit.functions[0].function, outer), Some("num"));
}

#[test]
fn temporaries_not_inlined_by_made_in_place_are_named_by_kind() {
    let ty = || ir::VmType {
        name: "type_0000000000000001".to_owned(),
        byte_size: 16,
        id: 1,
        flags: 0,
    };
    let (ctor_arg, dyn_arr, tested, intrinsic_arg) = (temp(1), temp(2), temp(3), temp(4));
    let obj_kind = Kind::Object("type_0000000000000001".to_owned());
    let arr_kind = Kind::Array(Box::new(Kind::I32));
    // Group::Construct that calls a constructor (not quiet): made_in_place will not inline into a call arg.
    let constructed = Stmt::Sugar(Box::new(tree::Sugar::Group {
        kind: Group::Construct,
        parts: vec![
            ir::Stmt::Assign {
                target: ctor_arg,
                value: Expr::NewObject(ty()),
            },
            ir::Stmt::Eval(Expr::Call {
                callee: Callee::Local {
                    at: 0x300,
                    name: "Ctor".to_owned(),
                },
                args: vec![Expr::Var(ctor_arg)],
                returns: Some(0),
            }),
        ],
    }));
    // NewArray with a non-constant length: made_in_place only inlines constant-length arrays.
    let new_dyn_array = Expr::NewArray {
        ty: ty(),
        len: Box::new(Expr::Var(Var::Param(0))),
        wrapper: String::new(),
    };
    let intrinsic_call = Stmt::Simple(ir::Stmt::Eval(Expr::Call {
        callee: Callee::Intrinsic {
            name: "try_cast<type_0000000000000002>".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![Expr::Var(intrinsic_arg)],
        returns: Some(1),
    }));
    let body = vec![
        constructed,
        used(vec![Expr::Var(ctor_arg)]),
        set(dyn_arr, new_dyn_array),
        used(vec![Expr::Var(dyn_arr)]),
        set(tested, Expr::NewObject(ty())),
        Stmt::If {
            cond: Expr::Var(tested),
            then: Vec::new(),
            els: Vec::new(),
        },
        set(intrinsic_arg, Expr::NewObject(ty())),
        intrinsic_call,
    ];
    let mut f = function(
        body,
        &[
            (ctor_arg, obj_kind.clone(), Width::Cell),
            (dyn_arr, arr_kind, Width::Cell),
            (tested, obj_kind.clone(), Width::Cell),
            (intrinsic_arg, obj_kind, Width::Cell),
        ],
    );
    named(&mut f, &Names::default());
    assert_eq!(name_of(&f, ctor_arg), Some("obj"));
    assert_eq!(name_of(&f, dyn_arr), Some("array"));
    assert_eq!(name_of(&f, tested), Some("obj_2"));
    assert_eq!(name_of(&f, intrinsic_arg), Some("obj_3"));
}

#[test]
fn malformed_groups_refused_by_printer_are_named_by_kind() {
    let ty = || ir::VmType {
        name: "type_0000000000000001".to_owned(),
        byte_size: 16,
        id: 1,
        flags: 0,
    };
    let (bad_arr, bad_del) = (temp(1), temp(2));
    let arr_kind = Kind::Array(Box::new(Kind::I32));
    let obj_kind = Kind::Object("type_0000000000000001".to_owned());

    // `Group::Collection` whose declared array length (3) does not match its 1 element store:
    // the printer refuses to fold it, so `bad_arr` must be named.
    let mismatched_collection = Stmt::Sugar(Box::new(tree::Sugar::Group {
        kind: Group::Collection,
        parts: vec![
            ir::Stmt::Assign {
                target: bad_arr,
                value: Expr::NewArray {
                    ty: ty(),
                    len: Box::new(Expr::Const(Const::i32(3))),
                    wrapper: String::new(),
                },
            },
            ir::Stmt::Eval(Expr::Call {
                callee: Callee::Intrinsic {
                    name: "array_set_u32".to_owned(),
                    ty: None,
                    wrapper: None,
                },
                args: vec![
                    Expr::Var(bad_arr),
                    Expr::Const(Const::i32(0)),
                    Expr::Const(Const::i32(7)),
                ],
                returns: Some(0),
            }),
        ],
    }));
    // `Group::Delegate` whose bind call does not take 3 arguments:
    // the printer refuses to fold it, so `bad_del` must be named.
    let malformed_delegate = Stmt::Sugar(Box::new(tree::Sugar::Group {
        kind: Group::Delegate,
        parts: vec![
            ir::Stmt::Assign {
                target: bad_del,
                value: Expr::NewObject(ty()),
            },
            ir::Stmt::Eval(Expr::Call {
                callee: Callee::Local {
                    at: 0x300,
                    name: "Bind".to_owned(),
                },
                args: vec![Expr::Var(bad_del)],
                returns: Some(0),
            }),
        ],
    }));

    let body = vec![
        mismatched_collection,
        used(vec![Expr::Var(bad_arr)]),
        malformed_delegate,
        used(vec![Expr::Var(bad_del)]),
    ];
    let mut f = function(
        body,
        &[
            (bad_arr, arr_kind, Width::Cell),
            (bad_del, obj_kind, Width::Cell),
        ],
    );
    named(&mut f, &Names::default());
    assert_eq!(name_of(&f, bad_arr), Some("array"));
    assert_eq!(name_of(&f, bad_del), Some("obj"));
}

#[test]
fn apart_in_place_names_temporaries_left_unnamed_after_async_step_inlining() {
    use crate::gta6::script::class::{Class, ClassKind, Method, Unit};
    use crate::gta6::script::ir::TypeKey;

    let step_temp = Var::Value {
        at: 0x000475,
        index: 3,
    };
    let stack_temp = Var::Stack {
        at: 0x02313C,
        index: 1,
    };
    let free_temp = Var::Value {
        at: 0x0584C7,
        index: 1,
    };
    let async_fn = function(
        vec![
            set(step_temp, Expr::Var(Var::Param(0))),
            set(stack_temp, Expr::Const(Const::i32(9))),
            used(vec![Expr::Var(step_temp), Expr::Var(stack_temp)]),
        ],
        &[
            (step_temp, Kind::Unknown, Width::Cell),
            (stack_temp, Kind::I32, Width::Cell),
        ],
    );
    let free_fn = function(
        vec![
            set(free_temp, Expr::Var(Var::Param(0))),
            used(Vec::new()),
            used(vec![Expr::Var(free_temp)]),
        ],
        &[(free_temp, Kind::Bool, Width::Cell)],
    );
    let mut unit = Unit {
        program: 1,
        imports: Vec::new(),
        classes: vec![Class {
            key: TypeKey(9),
            kind: ClassKind::Class,
            base: None,
            interfaces: Vec::new(),
            fields: Vec::new(),
            methods: vec![Method::free(async_fn)],
            nested: Vec::new(),
        }],
        functions: vec![Method::free(free_fn)],
        front: None,
    };
    apart_in_place(&mut unit);
    let f = &unit.classes[0].methods[0].function;
    assert_eq!(name_of(f, step_temp), Some("cell"));
    assert_eq!(name_of(f, stack_temp), Some("num"));
    assert_eq!(
        name_of(&unit.functions[0].function, free_temp),
        Some("flag")
    );
}

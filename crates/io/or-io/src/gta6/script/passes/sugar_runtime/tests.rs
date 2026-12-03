use std::collections::BTreeMap;

use super::table::{reading, Form, Reading, TYPES};
use super::*;
use crate::gta6::script::ir::{Const, Head, Returns, TypeKey, VmType};
use crate::gta6::script::project::{Project, TypeFacts};
use crate::gta6::script::{print, reparse, Names, Options};

/// The index in the runtime's table of the builtin type these tests call.
const INDEX: u32 = 0x3E;

fn head() -> Head {
    Head {
        value_types: BTreeMap::new(),
        program: 7,
        at: 0x100,
        name: "func_000100".to_owned(),
        returns: Returns::Void,
        params: 2,
        locals: 2,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

fn ran(body: &[Stmt], options: Options) -> Vec<Stmt> {
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), options);
    let mut f = tree::Function {
        head: head(),
        body: body.to_vec(),
    };
    run(&mut f, &cx, &mut Stats::default());
    f.body
}

fn builtin(path: &str, args: Vec<Expr>, returns: u32) -> Expr {
    Expr::Call {
        callee: Callee::Builtin {
            path: path.to_owned(),
            ty: INDEX,
            method: 1,
        },
        args,
        returns: Some(returns),
    }
}

fn p(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn address(n: u32) -> Expr {
    Expr::AddrOf {
        var: Var::Local(n),
        cell: 0,
    }
}

fn int(n: i32) -> Expr {
    Expr::Const(Const::i32(n))
}

fn eval(e: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Eval(e))
}

fn assign(target: Var, value: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Assign { target, value })
}

/// Whether some call of `path` in `body` is read as a method of its receiver.
fn on_receiver(body: &[Stmt], path: &str) -> bool {
    let mut found = false;
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::Sugar {
                kind: ExprSugar::Method,
                e: inner,
            } = e
            {
                found |= matches!(
                    &**inner,
                    Expr::Call { callee: Callee::Builtin { path: p, .. }, .. } if p == path
                );
            }
        });
    });
    found
}

#[test]
fn the_table_reads_a_member_by_the_overloads_that_take_its_arguments() {
    let queue = "System.Collections.Generic.Queue_1";
    let enqueue = format!("{queue}.Enqueue");
    assert_eq!(reading(&enqueue, 2), Some(Reading::Method));
    assert_eq!(reading(&enqueue, 1), None);
    assert_eq!(reading(&enqueue, 3), None);
    assert_eq!(
        reading("System.Text.StringBuilder.Ctor", 1),
        Some(Reading::Constructor)
    );
    assert_eq!(reading("System.Text.StringBuilder.Ctor", 4), None);
    assert_eq!(
        reading("System.DateTime.get_UtcNow", 0),
        Some(Reading::StaticGetter)
    );
    assert_eq!(reading("System.DateTime.get_UtcNow", 1), None);
    // An overload on an object and one on the type that take as many arguments.
    assert_eq!(reading("System.Type.GetType", 1), None);
    // A method of the type stays the call it already reads as.
    assert_eq!(reading("System.Type.GetType", 2), None);
    assert_eq!(reading("System.String.Compare", 2), None);
    // A method a script's type may override reads only on an object of exactly its type.
    assert_eq!(
        reading("System.Exception.GetBaseException", 1),
        Some(Reading::Virtual)
    );
    assert_eq!(
        reading("System.Random.NextBytes", 2),
        Some(Reading::Virtual)
    );
    // A value type's own method, an object's accessor.
    assert_eq!(
        reading("System.DateTime.AddTicks", 2),
        Some(Reading::ValueMethod)
    );
    assert_eq!(
        reading("System.Int32.GetHashCode", 1),
        Some(Reading::ValueMethod)
    );
    assert_eq!(reading(&format!("{queue}.get_Count"), 1), None);
    // A type or a member the table does not hold, and a path of no type.
    assert_eq!(reading("type_8000003E.Method_4", 1), None);
    assert_eq!(reading("System.Text.StringBuilder.Method_7", 1), None);
    assert_eq!(reading("Clear", 1), None);
}

#[test]
fn a_call_the_table_does_not_prove_a_method_of_its_receiver_stays_as_it_is() {
    let clear = "System.Text.StringBuilder.Clear";
    for left in [
        // Handed an address, a constant, or arguments no overload takes.
        eval(builtin(clear, vec![address(1)], 1)),
        eval(builtin(clear, vec![int(0)], 1)),
        eval(builtin(clear, vec![p(1), p(0)], 1)),
        // A method a script's type may override, and one of a value type.
        eval(builtin("System.Exception.GetBaseException", vec![p(1)], 1)),
        eval(builtin("System.DateTime.AddTicks", vec![p(1), int(1)], 1)),
        // An object's accessor, which `properties` reads, and a method of the type.
        assign(
            Var::Local(0),
            builtin(
                "System.Collections.Generic.Queue_1.get_Count",
                vec![p(1)],
                1,
            ),
        ),
        assign(
            Var::Local(0),
            builtin("System.String.Compare", vec![p(0), p(1)], 1),
        ),
        // A builtin no list names.
        eval(builtin("type_8000003E.Method_4", vec![p(1)], 1)),
    ] {
        let body = std::slice::from_ref(&left);
        assert_eq!(ran(body, Options::default()), body);
    }
}

/// The runtime's type of random numbers as a program states it where an object of it is made.
fn made_random(index: u32) -> VmType {
    VmType {
        name: "System.Random".to_owned(),
        byte_size: 16,
        id: BUILTIN | index,
        flags: 0,
    }
}

#[test]
fn a_local_a_wider_variable_below_it_may_run_across_proves_no_object() {
    let path = "System.Random.NextBytes";
    let body = vec![
        assign(Var::Local(1), Expr::NewObject(made_random(INDEX))),
        eval(builtin(path, vec![local(1), p(1)], 0)),
    ];
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    let read = |vars: BTreeMap<Var, VarInfo>| {
        let mut f = tree::Function {
            head: Head { vars, ..head() },
            body: body.clone(),
        };
        run(&mut f, &cx, &mut Stats::default());
        on_receiver(&f.body, path)
    };
    assert!(read(BTreeMap::new()));
    assert!(read(BTreeMap::from([(
        Var::Local(2),
        VarInfo::new(Width::Cells)
    )])));
    assert!(!read(BTreeMap::from([(
        Var::Local(0),
        VarInfo::new(Width::Cells)
    )])));
    // A local proved one cell wide is one no other variable runs across.
    let single = VarInfo {
        single: true,
        ..VarInfo::new(Width::Cell)
    };
    assert!(read(BTreeMap::from([
        (Var::Local(0), VarInfo::new(Width::Cells)),
        (Var::Local(1), single),
    ])));
}

#[test]
fn every_kind_the_table_states_is_of_a_member_of_its_type_that_answers_once_and_no_truth() {
    for ty in TYPES {
        for (name, _) in ty.results {
            let answers = ty.members.iter().any(|(member, form)| {
                member == name && !matches!(form, Form::Set | Form::OpenSet | Form::New(_))
            });
            assert!(answers, "{}.{name}", ty.name);
            assert!(!ty.truths.contains(name), "{}.{name}", ty.name);
        }
        let mut names: Vec<&str> = ty.results.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ty.results.len(), "{}", ty.name);
    }
}

#[test]
fn boxed_value_type_calls_rewrite_to_receiver_methods_and_round_trip() {
    let box_at = Expr::Call {
        callee: Callee::Intrinsic {
            name: "box_at".to_owned(),
            ty: Some(VmType {
                name: "type_00000000000000AA".to_owned(),
                byte_size: 16,
                id: 7,
                flags: 0x04,
            }),
            wrapper: None,
        },
        args: vec![Expr::AddrOf {
            var: Var::Param(1),
            cell: 0,
        }],
        returns: Some(1),
    };
    let box_val = Expr::Call {
        callee: Callee::Intrinsic {
            name: "box<System.Int32>".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![p(0)],
        returns: Some(1),
    };
    let mut f = tree::Function {
        head: head(),
        body: vec![
            assign(
                Var::Local(0),
                builtin("System.ValueType.GetHashCode", vec![box_at.clone()], 1),
            ),
            assign(
                Var::Local(1),
                builtin("System.ValueType.Equals", vec![box_at, p(0)], 1),
            ),
            eval(builtin("System.Object.GetHashCode", vec![box_val], 1)),
        ],
    };
    let names = Names::default();
    let options = Options::default();
    let cx = Context::new(&names, Project::empty(), options);
    run(&mut f, &cx, &mut Stats::default());
    assert!(on_receiver(&f.body, "System.ValueType.GetHashCode"));
    assert!(on_receiver(&f.body, "System.ValueType.Equals"));
    assert!(on_receiver(&f.body, "System.Object.GetHashCode"));

    let mut text = String::new();
    print::function_in(&mut text, &f, &cx);
    assert!(
        text.contains("box_at<type_00000000000000AA>(&p1).GetHashCode()"),
        "{text}"
    );
    assert!(
        text.contains("box_at<type_00000000000000AA>(&p1).Equals(p0)"),
        "{text}"
    );
    assert!(text.contains("box<int>(p0).GetHashCode()"), "{text}");
    let read = reparse::agrees_source_with(&f, &text, options, false, Project::empty());
    assert_eq!(read, Ok(()), "{text}");
}

#[test]
fn unsubclassed_builtin_virtual_methods_rewrite_on_globals_and_round_trip() {
    let global = Expr::Var(Var::Global {
        program: 0x1122_3344,
        offset: 0x1C0,
        statics: false,
    });
    let body = vec![
        assign(
            Var::Local(0),
            builtin(
                "System.Random.Next",
                vec![global.clone(), int(5000), int(10000)],
                1,
            ),
        ),
        assign(
            Var::Local(1),
            builtin("System.Random.NextDouble", vec![global], 1),
        ),
        // Unboxed `System.Object` virtual call must never rewrite even with a populated project.
        eval(builtin("System.Object.GetHashCode", vec![p(1)], 1)),
    ];
    let names = Names::default();
    let options = Options::default();

    // Populated project with no script class deriving from `System.Random`.
    let mut project = Project::default();
    project.types.insert(TypeKey(0xAA), TypeFacts::default());
    let cx = Context::new(&names, &project, options);
    let mut f = tree::Function {
        head: head(),
        body: body.clone(),
    };
    run(&mut f, &cx, &mut Stats::default());
    assert!(on_receiver(&f.body, "System.Random.Next"));
    assert!(on_receiver(&f.body, "System.Random.NextDouble"));
    assert!(!on_receiver(&f.body, "System.Object.GetHashCode"));

    let mut text = String::new();
    print::function_in(&mut text, &f, &cx);
    assert!(text.contains(".Next(5000, 10000)"), "{text}");
    assert!(text.contains(".NextDouble()"), "{text}");
    let read = reparse::agrees_source_with(&f, &text, options, false, &project);
    assert_eq!(read, Ok(()), "{text}");

    // When a script class derives from `System.Random`, its virtual calls stay static.
    project.types.insert(
        TypeKey(0xBB),
        TypeFacts {
            base: Some(TypeKey(u64::from(BUILTIN | INDEX))),
            ..TypeFacts::default()
        },
    );
    let cx_sub = Context::new(&names, &project, options);
    let mut f_sub = tree::Function { head: head(), body };
    run(&mut f_sub, &cx_sub, &mut Stats::default());
    assert!(!on_receiver(&f_sub.body, "System.Random.Next"));
    assert!(!on_receiver(&f_sub.body, "System.Random.NextDouble"));
}

#[test]
fn value_type_builtin_instance_methods_rewrite_on_cell0_addrof_receiver() {
    let p1_addr = Expr::AddrOf {
        var: Var::Param(1),
        cell: 0,
    };
    let cell1_addr = Expr::AddrOf {
        var: Var::Local(0),
        cell: 1,
    };
    let body = vec![
        assign(
            Var::Local(0),
            builtin("System.Int32.GetHashCode", vec![p1_addr.clone()], 1),
        ),
        assign(
            Var::Local(1),
            builtin("System.Guid.ToString", vec![address(0)], 1),
        ),
        assign(
            Var::Local(1),
            builtin("System.Double.CompareTo", vec![address(0), local(1)], 1),
        ),
        // Non-zero cell offset and non-address receiver stay static calls.
        assign(
            Var::Local(1),
            builtin("System.Int32.GetHashCode", vec![cell1_addr], 1),
        ),
        assign(
            Var::Local(1),
            builtin("System.UInt64.GetHashCode", vec![p(1)], 1),
        ),
    ];
    let done = ran(&body, Options::default());
    assert!(on_receiver(&done[..3], "System.Int32.GetHashCode"));
    assert!(on_receiver(&done[..3], "System.Guid.ToString"));
    assert!(on_receiver(&done[..3], "System.Double.CompareTo"));
    assert!(!on_receiver(&done[3..], "System.Int32.GetHashCode"));
    assert!(!on_receiver(&done[3..], "System.UInt64.GetHashCode"));
    // Receiver stays `Expr::AddrOf { var: Param(1), cell: 0 }` inside the wrapped call.
    assert!(matches!(
        &done[0],
        Stmt::Simple(ir::Stmt::Assign {
            value: Expr::Sugar {
                kind: ExprSugar::Method,
                e,
            },
            ..
        }) if matches!(
            &**e,
            Expr::Call { args, .. } if args.first() == Some(&p1_addr)
        )
    ));
}

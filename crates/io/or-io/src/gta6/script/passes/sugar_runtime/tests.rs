use std::collections::BTreeMap;

use super::table::{reading, Form, Reading, TYPES};
use super::*;
use crate::gta6::script::ir::{Const, Head, Returns, VmType};
use crate::gta6::script::project::Project;
use crate::gta6::script::{Names, Options};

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
    assert_eq!(reading("System.DateTime.AddTicks", 2), None);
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

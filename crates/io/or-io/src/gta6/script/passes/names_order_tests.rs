use super::*;
use crate::gta6::script::ir::{Head, Returns, VarInfo, Width};

fn named(head: &mut Head, var: Var, name: &str) {
    let mut info = VarInfo::new(Width::Cell);
    info.name = Some(name.to_owned());
    head.vars.insert(var, info);
}

fn head() -> Head {
    Head {
        value_types: Default::default(),
        program: 0x1122_3344,
        at: 0x40,
        name: "func_000040".to_owned(),
        returns: Returns::Void,
        params: 1,
        locals: 6,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

fn assign(target: Var, value: Expr) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Assign { target, value })
}

fn name(f: &tree::Function, var: Var) -> Option<&str> {
    f.head.vars.get(&var).and_then(|info| info.name.as_deref())
}

#[test]
fn the_names_of_one_role_are_numbered_in_the_order_the_text_meets_them() {
    let (late, early, between, shared, other) = (
        Var::Local(0),
        Var::Local(3),
        Var::Local(5),
        Var::Local(1),
        Var::Local(2),
    );
    let mut head = head();
    named(&mut head, late, "vehicle");
    named(&mut head, early, "vehicle_4");
    named(&mut head, between, "vehicle_2");
    named(&mut head, Var::Param(0), "ped_2");
    named(&mut head, Var::Local(4), "ped");
    // A name two variables share stays where it is, and so does a name of no role.
    named(&mut head, shared, "index");
    named(&mut head, other, "num_2");
    let body = vec![
        assign(early, Expr::Var(Var::Param(0))),
        assign(between, Expr::Var(early)),
        assign(late, Expr::Var(between)),
        assign(Var::Local(4), Expr::Var(late)),
        assign(other, Expr::Var(shared)),
    ];
    let mut f = tree::Function { head, body };
    f.head
        .vars
        .insert(Var::Local(6), f.head.vars[&shared].clone());
    assert_eq!(renumber(&mut f), 4);
    assert_eq!(name(&f, early), Some("vehicle"));
    assert_eq!(name(&f, between), Some("vehicle_2"));
    assert_eq!(name(&f, late), Some("vehicle_4"));
    assert_eq!(name(&f, Var::Param(0)), Some("ped"), "a parameter first");
    assert_eq!(name(&f, Var::Local(4)), Some("ped_2"));
    assert_eq!(name(&f, shared), Some("index"));
    assert_eq!(name(&f, other), Some("num_2"));
}

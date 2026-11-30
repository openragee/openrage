use super::*;
use crate::gta6::script::ir::{Const, Expr, Head, Scalar, Stmt, StoreKind};
use crate::gta6::script::print::method;
use crate::gta6::script::print::tests::{at, head, local, native, param, simple};
use crate::gta6::script::{Context, Level, Names, Options, Pass, Project};

const OWNER: TypeKey = TypeKey(0xAB);

fn member(role: Role, head: Head, body: Vec<tree::Stmt>) -> Method {
    Method {
        function: tree::Function { head, body },
        role,
        is_static: false,
        is_async: false,
        slot: None,
        overrides: false,
    }
}

/// A head of `params` parameters, the receiver among them, that hands back what `returns` says.
fn headed(params: u32, returns: Returns) -> Head {
    let mut head = head();
    head.params = params;
    head.returns = returns;
    head
}

/// `member` as true C# writes it in a class named `CThing`, one level in.
fn written_in(member: &Method, names: &Names) -> String {
    let mut out = String::new();
    let cx = at(names, Level::Source);
    method(&mut out, member, Some((OWNER, "CThing")), 1, &cx);
    out
}

fn written(member: &Method) -> String {
    written_in(member, &Names::default())
}

fn kept() -> tree::Stmt {
    simple(Stmt::Store {
        kind: StoreKind::U64,
        addr: param(0),
        offset: 0x8,
        value: param(1),
    })
}

#[test]
fn what_the_receiver_holds_is_written_with_a_dot_and_its_own_cell_through_its_address() {
    let read = |ty: Scalar, offset: u32| Expr::Load {
        ty,
        addr: Box::new(param(0)),
        offset,
    };
    let inside = |offset: i32| Expr::ByteOffset {
        addr: Box::new(param(0)),
        offset: Box::new(Expr::Const(Const::i32(offset))),
    };
    let embedded = Expr::Load {
        ty: Scalar::I32,
        addr: Box::new(inside(0x20)),
        offset: 4,
    };
    let args = vec![
        read(Scalar::U64, 0),
        read(Scalar::I32, 0xC),
        embedded,
        inside(0x38),
    ];
    let body = vec![
        simple(Stmt::Eval(native("USE", args))),
        simple(Stmt::StepI32 {
            addr: param(0),
            offset: 0x14,
            down: false,
        }),
        // ⚠ Four bytes of the cell the receiver stands in are no member of the object.
        simple(Stmt::Store {
            kind: StoreKind::I32,
            addr: Expr::AddrOf {
                var: Var::Param(0),
                cell: 0,
            },
            offset: 0,
            value: param(1),
        }),
    ];
    let held = member(Role::Method, headed(2, Returns::Void), body);
    let expected = "    void func_000040(Cell p1)
    {
        DEMO.USE(this.f_0, (int)this.f_C, (int)this.f_20.f_4, &this.f_38);
        this.f_14++;
        (&this)->f_0 = (int)p1;
    }
";
    assert_eq!(written(&held), expected);

    // With `fields` off the receiver is written as the pointer the code holds.
    let names = Names::default();
    let off = Options::default().without(Pass::Fields);
    let cx = Context::new(&names, Project::empty(), off);
    let mut out = String::new();
    method(&mut out, &held, Some((OWNER, "CThing")), 1, &cx);
    let expected = "    void func_000040(Cell p1)
    {
        DEMO.USE(*this, (int)this->f_C, (int)this->f_20.f_4, &this->f_38);
        this->f_14++;
        this.f_0 = (int)p1;
    }
";
    assert_eq!(out, expected);

    // A function no class owns has no receiver: its first parameter is a variable of one cell,
    // gone through with a dot as the receiver is, and its own cell is reached through its address.
    let mut free = String::new();
    method(&mut free, &held, None, 0, &at(&names, Level::Source));
    let through = "    DEMO.USE(*p0, (int)p0.f_C, (int)p0.f_20.f_4, &p0.f_38);\n";
    assert!(free.contains(through), "{free}");
    assert!(free.contains("    p0.f_14++;\n"), "{free}");
    assert!(free.contains("    (&p0)->f_0 = (int)p1;\n"), "{free}");
    // With `fields` off it is the pointer the code holds, and its own cell is in place.
    let mut old = String::new();
    method(&mut old, &held, None, 0, &cx);
    assert!(old.contains("    DEMO.USE(*p0, (int)p0->f_C, "), "{old}");
    assert!(old.contains("    p0.f_0 = (int)p1;\n"), "{old}");
}

#[test]
fn an_async_method_that_hands_its_task_back_early_is_written_leaving_with_a_bare_return() {
    let task = || Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(local(0)),
        offset: 0x10,
    };
    let hidden = |stmts| tree::Stmt::Sugar(Box::new(tree::Sugar::Hidden(stmts)));
    let early = tree::Stmt::If {
        cond: param(1),
        then: vec![tree::Stmt::Return(Some(task()))],
        els: Vec::new(),
    };
    let other = tree::Stmt::If {
        cond: param(1),
        then: vec![tree::Stmt::Return(Some(param(1)))],
        els: Vec::new(),
    };
    let last = hidden(vec![tree::Stmt::Return(Some(task()))]);
    // Where every `return` hands back the task, the method is one of a task.
    let only = vec![early.clone(), kept(), last.clone()];
    let mut tasked = member(Role::Method, headed(2, Returns::Cell), only);
    tasked.is_async = true;
    let text = written(&tasked);
    assert!(
        text.starts_with("    async Task func_000040(Cell p1)\n"),
        "{text}"
    );
    // ⚠ One that returns anything else is not: its head stays the type it returns.
    let body = vec![early, other, kept(), last];
    let mut kicked = member(Role::Method, headed(2, Returns::Cell), body.clone());
    kicked.is_async = true;
    let text = written(&kicked);
    // The task is what the hidden last `return` hands back: a `return` of it is the source's `return;`.
    let expected = "    async Cell func_000040(Cell p1)
    {
        Cell local_0;
        if (p1)
        {
            return;
        }
        if (p1)
        {
            return p1;
        }
        this.f_8 = p1;
    }
";
    assert_eq!(text, expected);
    // A method that is not async returns what it returns.
    let plain = member(Role::Method, headed(2, Returns::Cell), body);
    assert!(
        written(&plain).contains("return local_0.f_10;"),
        "{}",
        written(&plain)
    );
}

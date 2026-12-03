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
fn an_accessor_is_a_property_and_a_getter_that_only_yields_is_its_value() {
    let field = Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(param(0)),
        offset: 0x10,
    };
    let yields = vec![tree::Stmt::Return(Some(field))];
    let get = member(Role::Getter, headed(1, Returns::Cell), yields);
    assert_eq!(written(&get), "    Cell func_000040 => this.f_10;\n");

    let set = member(Role::Setter, headed(2, Returns::Void), vec![kept()]);
    let expected = "    Cell func_000040
    {
        set
        {
            this.f_8 = value;
        }
    }
";
    assert_eq!(written(&set), expected);

    // ⚠ A getter that reads a local declares it, which an expression alone cannot.
    let read = vec![tree::Stmt::Return(Some(local(0)))];
    let reads = member(Role::Getter, headed(1, Returns::Cell), read);
    let expected = "    Cell func_000040
    {
        get
        {
            Cell local_0 = 0;
            return local_0;
        }
    }
";
    assert_eq!(written(&reads), expected);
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

#[test]
fn a_member_written_without_this_reads_back_as_the_receivers_own() {
    use crate::gta6::script::ir::{Callee, ExprSugar};
    use crate::gta6::script::reparse;
    let call = |at: u32, args: Vec<Expr>| {
        let callee = Callee::Local {
            at,
            name: format!("func_{at:06X}"),
        };
        Expr::sugar(
            ExprSugar::Method,
            Expr::Call {
                callee,
                args,
                returns: Some(0),
            },
        )
    };
    let body = vec![
        kept(),
        simple(Stmt::Eval(call(0x60, vec![param(0), param(1)]))),
        // A free function of the program called with the receiver as its argument, bare too.
        simple(Stmt::Eval(Expr::Call {
            callee: Callee::Local {
                at: 0x80,
                name: "func_000080".to_owned(),
            },
            args: vec![param(1)],
            returns: Some(0),
        })),
    ];
    let held = member(Role::Method, headed(2, Returns::Void), body);
    let text = written(&held);
    assert!(text.contains("        this.f_8 = p1;\n"), "{text}");
    assert!(text.contains("        this.func_000060(p1);\n"), "{text}");
    let bare = crate::gta6::script::print::implied_this(&text, &std::collections::BTreeSet::new());
    let expected = "    void func_000040(Cell p1)
    {
        f_8 = p1;
        func_000060(p1);
        func_000080(p1);
    }
";
    assert_eq!(bare, expected);
    let f = &held.function;
    let options = Options::default();
    reparse::agrees_source(f, &text, options, true).expect("the text with this reads back");
    reparse::agrees_source(f, &bare, options, true).expect("the text without this reads back");
    // Another field, or a free function's call where the method was called, is another statement.
    let other = bare.replace("f_8 = p1", "f_10 = p1");
    assert!(
        reparse::agrees_source(f, &other, options, true).is_err(),
        "{other}"
    );
    let freed = bare.replace("func_000060(p1)", "func_000060(this, p1)");
    assert!(
        reparse::agrees_source(f, &freed, options, true).is_err(),
        "{freed}"
    );
    // With no receiver, a bare `f_8` is no field of anything.
    assert!(
        reparse::agrees_source(f, &bare, options, false).is_err(),
        "{bare}"
    );
}

#[test]
fn a_local_named_as_a_field_is_read_back_as_the_local_and_the_field_keeps_its_this() {
    use crate::gta6::script::ir::{VarInfo, Width};
    use crate::gta6::script::reparse;
    let mut head = headed(2, Returns::Void);
    let mut info = VarInfo::new(Width::Cell);
    info.name = Some("f_8".to_owned());
    head.vars.insert(Var::Local(2), info);
    let body = vec![
        simple(crate::gta6::script::print::tests::assign(
            Var::Local(2),
            param(1),
        )),
        kept(),
        simple(Stmt::Eval(native("USE", vec![local(2)]))),
    ];
    let held = member(Role::Method, head, body);
    let text = written(&held);
    let bare = crate::gta6::script::print::implied_this(&text, &std::collections::BTreeSet::new());
    // The local is named `f_8` bare: the field keeps its `this.`, and the local reads as itself.
    assert!(bare.contains("        this.f_8 = p1;\n"), "{bare}");
    assert!(bare.contains("USE(f_8);"), "{bare}");
    let options = Options::default();
    reparse::agrees_source(&held.function, &bare, options, true)
        .expect("the local named as a field reads back as the local");
    // Read as the receiver's field, `USE(this.f_8)` is another statement.
    let field = bare.replace("USE(f_8)", "USE(this.f_8)");
    assert!(
        reparse::agrees_source(&held.function, &field, options, true).is_err(),
        "{field}"
    );
}

#[test]
fn a_struct_or_an_interface_fills_a_slot_with_no_virtual() {
    use crate::gta6::script::project::TypeFacts;
    let mut filler = member(Role::Method, headed(1, Returns::Void), Vec::new());
    filler.slot = Some(3);
    // A struct, an interface (abstract, of no base), a class.
    for (flags, said) in [
        (0x04, "    void Method_3() // func_000040"),
        (0x2_0000, "    void Method_3() // func_000040"),
        (0, "    virtual void Method_3() // func_000040"),
    ] {
        let mut project = Project::default();
        let facts = TypeFacts {
            flags,
            ..TypeFacts::default()
        };
        project.types.insert(OWNER, facts);
        let names = Names::default();
        let cx = Context::new(&names, &project, Options::default());
        let mut out = String::new();
        method(&mut out, &filler, Some((OWNER, "CThing")), 1, &cx);
        assert_eq!(first(&out), said, "{out}");
        // Off, `modifiers` writes every slot filler `virtual`, as the earlier form did.
        let off = Context::new(
            &names,
            &project,
            Options::default().without(Pass::Modifiers),
        );
        let mut out = String::new();
        method(&mut out, &filler, Some((OWNER, "CThing")), 1, &off);
        assert_eq!(
            first(&out),
            "    virtual void Method_3() // func_000040",
            "{out}"
        );
    }
}

/// The first line of what is written.
fn first(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

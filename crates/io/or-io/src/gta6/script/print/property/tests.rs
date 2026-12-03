use crate::gta6::script::ir::{Callee, Const, Expr, ExprSugar, Kind, Stmt, TypeKey, Var};
use crate::gta6::script::passes::classes;
use crate::gta6::script::print::function_in;
use crate::gta6::script::print::tests::{head, kinds, local, param, simple};
use crate::gta6::script::project::TypeFacts;
use crate::gta6::script::tree;
use crate::gta6::script::{reparse, Context, Level, Names, Options, Pass, Project, Stats};

/// A class that derives from the runtime's object: a slot of it is one method down its line.
const CLASS: TypeKey = TypeKey(0x22 << 40);
const OBJECT: TypeKey = TypeKey(0x8000_0000);

fn project() -> Project {
    let mut project = Project::default();
    let facts = TypeFacts {
        base: Some(OBJECT),
        home: 0x1122_3344,
        ..TypeFacts::default()
    };
    project.types.insert(CLASS, facts);
    project
}

/// A call through slot `slot` of the class, under the name `method` the listing gives it.
fn through(method: &str, slot: u32, args: Vec<Expr>, returns: u32) -> Expr {
    Expr::Call {
        callee: Callee::Virtual {
            class: CLASS.to_string(),
            method: method.to_owned(),
            ty: CLASS.to_string(),
            slot,
        },
        args,
        returns: Some(returns),
    }
}

fn seven() -> Expr {
    Expr::Const(Const {
        bits: 7,
        kind: Kind::I32,
    })
}

fn taken(n: u32, value: Expr) -> tree::Stmt {
    simple(Stmt::Assign {
        target: Var::Local(n),
        value,
    })
}

fn eval(e: Expr) -> tree::Stmt {
    simple(Stmt::Eval(e))
}

/// The body every test reads: an element taken and stored, a count taken and dropped, a name set.
fn body(item: &str, count: &str, name: &str) -> Vec<tree::Stmt> {
    let get = |at: &str| format!("get_{at}");
    let set = |at: &str| format!("set_{at}");
    vec![
        taken(0, through(&get(item), 3, vec![param(1), param(0)], 1)),
        eval(through(&set(item), 4, vec![param(1), param(0), seven()], 0)),
        taken(1, through(&get(count), 5, vec![param(1)], 1)),
        eval(through(&get(count), 5, vec![param(1)], 1)),
        eval(through(&set(name), 6, vec![param(1), param(0)], 0)),
    ]
}

/// The kinds the receivers of the tests are declared with: `p1` an object of the class, `local_2` a value of the runtime's `TimeSpan`.
fn declared() -> Vec<(Var, Kind)> {
    let span = Kind::Value {
        ty: "System.TimeSpan".to_owned(),
        cells: 1,
    };
    vec![
        (Var::Param(1), Kind::Object(CLASS.to_string())),
        (Var::Local(2), span),
    ]
}

fn read(
    body: Vec<tree::Stmt>,
    names: &Names,
    project: &Project,
    options: Options,
) -> tree::Function {
    read_as(body, &declared(), names, project, options)
}

/// [`read`], of a function whose variables are declared with the kinds `of`.
fn read_as(
    body: Vec<tree::Stmt>,
    of: &[(Var, Kind)],
    names: &Names,
    project: &Project,
    options: Options,
) -> tree::Function {
    let mut f = tree::Function {
        head: {
            let mut head = kinds(of);
            head.params = 2;
            head
        },
        body,
    };
    let cx = Context::new(names, project, options);
    classes::run(&mut f, &cx, &mut Stats::default());
    f
}

fn written(f: &tree::Function, names: &Names, project: &Project, options: Options) -> String {
    let mut out = String::new();
    let cx = Context::new(names, project, options);
    function_in(&mut out, f, &cx);
    out
}

#[test]
fn a_slots_accessors_read_as_its_property_and_its_indexer_and_read_back() {
    let (names, project) = (Names::default(), project());
    let options = Options::at(Level::Source);
    let f = read(body("Item", "Count", "Name"), &names, &project, options);
    let text = written(&f, &names, &project, options);
    for line in [
        "local_0 = p1[p0];",
        "p1[p0] = 7;",
        "local_1 = p1.Count;",
        "_ = p1.Count;",
        "p1.Name = p0;",
    ] {
        assert!(text.contains(line), "{line} in\n{text}");
    }
    assert!(!text.contains("get_") && !text.contains("set_"), "{text}");
    reparse::agrees_source_named(&f, &text, options, &project, &names)
        .unwrap_or_else(|why| panic!("{why}\n{text}"));

    // With the name off, each stays the call it is, and the readings come off whole.
    let off = options.without(Pass::Properties);
    let plain = read(body("Item", "Count", "Name"), &names, &project, off);
    let text = written(&plain, &names, &project, off);
    assert!(text.contains("p1.get_Item(p0)"), "{text}");
    assert!(text.contains("p1.set_Item(p0, 7);"), "{text}");
    assert_eq!(tree::desugar(f.body), body("Item", "Count", "Name"));
}

#[test]
fn a_slot_a_list_names_as_an_accessor_reads_as_the_property_the_list_says() {
    // The listing knows each slot by its number; the list names them.
    let project = project();
    let mut names = Names::default();
    names.methods.insert((CLASS, 3), "get_Item".to_owned());
    names.methods.insert((CLASS, 5), "get_Count".to_owned());
    names.methods.insert((CLASS, 7), "Reset".to_owned());
    let options = Options::at(Level::Source);
    let numbered = vec![
        taken(0, through("Method_3", 3, vec![param(1), param(0)], 1)),
        taken(1, through("Method_5", 5, vec![param(1)], 1)),
        taken(1, through("Method_7", 7, vec![param(1)], 1)),
    ];
    let f = read(numbered, &names, &project, options);
    let kinds: Vec<Option<ExprSugar>> = (f.body.iter())
        .map(|stmt| match stmt {
            tree::Stmt::Simple(Stmt::Assign {
                value: Expr::Sugar { kind, .. },
                ..
            }) => Some(*kind),
            _ => None,
        })
        .collect();
    let (property, method) = (Some(ExprSugar::Property), Some(ExprSugar::Method));
    assert_eq!(kinds, [property, property, method]);
    let text = written(&f, &names, &project, options);
    assert!(text.contains("local_0 = p1[p0];"), "{text}");
    assert!(text.contains("local_1 = p1.Count;"), "{text}");
    assert!(text.contains("local_1 = p1.Reset();"), "{text}");
    // ⚠ The reader names each slot by the list as the printer does, not by the listing's number.
    reparse::agrees_source_named(&f, &text, options, &project, &names)
        .unwrap_or_else(|why| panic!("{why}\n{text}"));
}

#[test]
fn an_accessor_of_another_shape_stays_the_call_it_is() {
    let (names, project) = (Names::default(), project());
    let options = Options::at(Level::Source);
    let address = Expr::AddrOf {
        var: Var::Local(2),
        cell: 1,
    };
    // A getter of a name and an index, a setter whose value is taken, a getter that yields
    // nothing, an indexer handed no index, and a value's getter handed an address inside a
    // variable.
    let left = vec![
        taken(0, through("get_Name", 3, vec![param(1), param(0)], 1)),
        taken(0, through("set_Name", 4, vec![param(1), param(0)], 0)),
        taken(0, through("get_Count", 5, vec![param(1)], 0)),
        taken(0, through("get_Item", 6, vec![param(1)], 1)),
        taken(0, through("get_Count", 7, vec![address], 1)),
        tree::Stmt::Return(Some(local(0))),
    ];
    let f = read(left.clone(), &names, &project, options);
    let mut properties = 0;
    tree::each_expr(&f.body, &mut |top| {
        top.walk(&mut |e| {
            properties += usize::from(matches!(
                e,
                Expr::Sugar {
                    kind: ExprSugar::Property,
                    ..
                }
            ));
        })
    });
    assert_eq!(properties, 0);
    assert_eq!(tree::desugar(f.body), left);
}

#[test]
fn a_runtime_getter_whose_value_is_dropped_is_given_to_the_discard() {
    let names = Names::default();
    let options = Options::at(Level::Source);
    let count = Expr::Call {
        callee: Callee::Builtin {
            path: "System.Collections.Generic.List_1.get_Count".to_owned(),
            ty: 3,
            method: 1,
        },
        args: vec![param(1)],
        returns: Some(1),
    };
    let project = Project::default();
    let f = read(vec![eval(count)], &names, &project, options);
    let text = written(&f, &names, &project, options);
    assert!(text.contains("_ = p1.Count;"), "{text}");
    reparse::agrees_source_named(&f, &text, options, &project, &names)
        .unwrap_or_else(|why| panic!("{why}\n{text}"));
}

#[test]
fn a_values_accessor_handed_the_address_of_a_whole_variable_reads_as_the_variables_property() {
    let names = Names::default();
    let options = Options::at(Level::Source);
    let seconds = |cell: u32| Expr::Call {
        callee: Callee::Builtin {
            path: "System.TimeSpan.get_Seconds".to_owned(),
            ty: 9,
            method: 4,
        },
        args: vec![Expr::AddrOf {
            var: Var::Local(2),
            cell,
        }],
        returns: Some(1),
    };
    let project = Project::default();
    let f = read(vec![taken(0, seconds(0))], &names, &project, options);
    let text = written(&f, &names, &project, options);
    assert!(text.contains("local_0 = local_2.Seconds;"), "{text}");
    reparse::agrees_source_named(&f, &text, options, &project, &names)
        .unwrap_or_else(|why| panic!("{why}\n{text}"));
    // The address of a cell past the variable's first is no whole value.
    let part = read(vec![taken(0, seconds(1))], &names, &project, options);
    assert_eq!(part.body, [taken(0, seconds(1))]);
}

#[test]
fn a_getter_whose_value_a_construct_stores_reads_as_the_property() {
    let (names, project) = (Names::default(), project());
    let options = Options::at(Level::Source);
    let count = through("get_Count", 5, vec![param(1)], 1);
    let stored = Stmt::Store {
        kind: crate::gta6::script::ir::StoreKind::U64,
        addr: param(0),
        offset: 8,
        value: count.clone(),
    };
    let run = Stmt::Eval(count.clone());
    let group = |parts: Vec<Stmt>| {
        tree::Stmt::Sugar(Box::new(tree::Sugar::Group {
            kind: tree::Group::Field { owner: CLASS },
            parts,
        }))
    };
    let f = read(vec![group(vec![stored.clone()])], &names, &project, options);
    let tree::Stmt::Sugar(sugar) = &f.body[0] else {
        panic!("{:?}", f.body);
    };
    let tree::Sugar::Group { parts, .. } = &**sugar else {
        panic!("{sugar:?}");
    };
    let Stmt::Store { value, .. } = &parts[0] else {
        panic!("{parts:?}");
    };
    assert!(matches!(
        value,
        Expr::Sugar {
            kind: ExprSugar::Property,
            ..
        }
    ));
    // A construct's call that is run for nothing says neither: it stays the method it is.
    let ran = read(vec![group(vec![run])], &names, &project, options);
    let mut properties = 0;
    tree::each_expr(&ran.body, &mut |top| {
        top.walk(&mut |e| {
            properties += usize::from(matches!(
                e,
                Expr::Sugar {
                    kind: ExprSugar::Property,
                    ..
                }
            ));
        })
    });
    assert_eq!(properties, 0);
}

#[test]
fn an_object_made_for_a_setters_value_alone_is_made_in_its_place() {
    let (names, project) = (Names::default(), project());
    let options = Options::at(Level::Source);
    let made = Var::Value { at: 0x50, index: 1 };
    let ty = crate::gta6::script::ir::VmType {
        name: "type_0000330000000000".to_owned(),
        byte_size: 16,
        id: 1,
        flags: 0,
    };
    let body = |value: Expr| {
        vec![
            simple(Stmt::Assign {
                target: made,
                value: Expr::NewObject(ty.clone()),
            }),
            eval(through("set_Item", 4, vec![param(1), param(0), value], 0)),
        ]
    };
    let f = read(body(Expr::Var(made)), &names, &project, options);
    let text = written(&f, &names, &project, options);
    assert!(
        text.contains("p1[p0] = new type_0000330000000000();"),
        "{text}"
    );
    reparse::agrees_source_named(&f, &text, options, &project, &names)
        .unwrap_or_else(|why| panic!("{why}\n{text}"));
}

#[test]
fn a_member_declared_under_an_accessors_name_alone_in_its_class_is_a_property() {
    use crate::gta6::script::class::Role;
    use crate::gta6::script::ir::{FunctionKey, Returns};
    use crate::gta6::script::project::{FieldFacts, Member};
    let mut project = project();
    let program = head().program;
    let field = FieldFacts {
        offset: 8,
        bytes: 8,
        kind: crate::gta6::script::ir::Kind::Unknown,
    };
    project.fields.insert(CLASS, vec![field]);
    // Slots 1 to 6 of the class: a count, a name set, an item got and set, a value got and set.
    let slots = [
        (1, "get_Count", 1, Returns::Cell),
        (2, "set_Name", 2, Returns::Void),
        (3, "get_Item", 2, Returns::Cell),
        (4, "set_Item", 3, Returns::Void),
        (5, "get_Value", 1, Returns::Cell),
        (6, "set_Value", 2, Returns::Void),
        (7, "get_Size", 2, Returns::Cell),
        (8, "get_Current", 1, Returns::Cell),
        (9, "get_Current", 1, Returns::Cells),
    ];
    let mut names = Names::default();
    let mut functions = Vec::new();
    for (slot, name, params, returns) in slots {
        let at = 0x100 * slot;
        let member = Member {
            owner: CLASS,
            role: Role::Method,
            is_static: false,
            slot: Some(slot),
        };
        project
            .members
            .insert(FunctionKey::new(program, at), member);
        names.methods.insert((CLASS, slot), name.to_owned());
        let mut head = head();
        head.at = at;
        head.name = format!("func_{at:06X}");
        head.params = params;
        head.returns = returns;
        functions.push(tree::Function {
            head,
            body: Vec::new(),
        });
    }
    let roles = |options: Options| {
        let cx = Context::new(&names, &project, options);
        let unit = classes::unit(program, Vec::new(), functions.clone(), &cx);
        let class = unit.classes.iter().find(|class| class.key == CLASS);
        let methods = class
            .map(|class| class.methods.as_slice())
            .unwrap_or_default();
        methods.iter().map(|m| m.role).collect::<Vec<Role>>()
    };
    // The count and the name alone in the class, and the indexer's two; a getter and a setter
    // of one property, a getter that takes a value besides its receiver, and two getters of
    // one property, as a type's own and an interface's, stay methods.
    let method = Role::Method;
    let (get, set) = (Role::Getter, Role::Setter);
    let declared = [get, set, get, set, method, method, method, method, method];
    assert_eq!(roles(Options::at(Level::Source)), declared);
    let off = Options::at(Level::Source).without(Pass::Properties);
    assert_eq!(roles(off), [method; 9]);
}

#[test]
fn a_values_accessor_handed_the_address_of_a_field_reads_as_the_fields_property() {
    let names = Names::default();
    let options = Options::at(Level::Source);
    let token = |offset: u64, returns: Option<u32>| Expr::Call {
        callee: Callee::Builtin {
            path: "System.Threading.CancellationToken.get_IsCancellationRequested".to_owned(),
            ty: 9,
            method: 4,
        },
        args: vec![Expr::ByteOffset {
            addr: Box::new(param(0)),
            offset: Box::new(Expr::Const(Const {
                bits: offset,
                kind: Kind::I32,
            })),
        }],
        returns,
    };
    let project = Project::default();
    // A value taken is one, whatever the call says of its cells.
    let f = read(vec![taken(0, token(0x10, None))], &names, &project, options);
    let text = written(&f, &names, &project, options);
    assert!(
        text.contains("local_0 = p0.f_10.IsCancellationRequested;"),
        "{text}"
    );
    reparse::agrees_source_named(&f, &text, options, &project, &names)
        .unwrap_or_else(|why| panic!("{why}\n{text}"));
    // A field at byte 0 is written as its base's address, and a value dropped of no cells said
    // may be none.
    for left in [taken(0, token(0, Some(1))), eval(token(0x10, None))] {
        let done = read(vec![left.clone()], &names, &project, options);
        assert_eq!(done.body, [left]);
    }
}

#[test]
fn a_getter_that_only_yields_a_value_of_several_cells_is_that_value_as_its_return_writes_it() {
    use crate::gta6::script::class::{Method, Role};
    use crate::gta6::script::ir::{FunctionKey, Returns};
    use crate::gta6::script::project::Signature;
    let mut project = project();
    let mut head = head();
    head.returns = Returns::Cells;
    let yields = Signature {
        returns: 2,
        ..Signature::default()
    };
    project
        .signatures
        .insert(FunctionKey::new(head.program, head.at), yields);
    let field = Expr::LoadBytes {
        addr: Box::new(param(0)),
        offset: 0x10,
        bytes: 16,
    };
    let getter = Method {
        function: tree::Function {
            head,
            body: vec![tree::Stmt::Return(Some(field))],
        },
        role: Role::Getter,
        is_static: false,
        is_async: false,
        slot: None,
        overrides: false,
    };
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::at(Level::Source));
    let mut out = String::new();
    crate::gta6::script::print::method(&mut out, &getter, Some((CLASS, "CThing")), 1, &cx);
    assert!(out.contains("=> this.f_10;"), "{out}");
}

/// A class of accessors of `Item`, each `(slot, name, index, value)`: a getter's value is what it returns, read from a field, and a setter's is stored to it.
fn indexers(
    accessors: &[(u32, &str, Kind, Kind)],
    names: &mut Names,
    project: &mut Project,
) -> Vec<tree::Function> {
    use crate::gta6::script::class::Role;
    use crate::gta6::script::ir::{FunctionKey, Returns, Scalar, StoreKind, VarInfo, Width};
    use crate::gta6::script::project::{FieldFacts, Member, Signature};
    let program = head().program;
    let field = FieldFacts {
        offset: 8,
        bytes: 8,
        kind: Kind::Unknown,
    };
    project.fields.insert(CLASS, vec![field]);
    let element = Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(param(0)),
        offset: 8,
    };
    let stored = simple(Stmt::Store {
        kind: StoreKind::U64,
        addr: param(0),
        offset: 8,
        value: param(2),
    });
    let mut functions = Vec::new();
    for (slot, name, index, value) in accessors {
        let at = 0x100 * slot;
        let key = FunctionKey::new(program, at);
        let member = Member {
            owner: CLASS,
            role: Role::Method,
            is_static: false,
            slot: Some(*slot),
        };
        project.members.insert(key, member);
        names.methods.insert((CLASS, *slot), (*name).to_owned());
        let getter = name.starts_with("get_");
        let mut head = kinds(&[(Var::Param(1), index.clone())]);
        head.at = at;
        head.name = format!("func_{at:06X}");
        head.params = if getter { 2 } else { 3 };
        head.returns = if getter { Returns::Cell } else { Returns::Void };
        let body = match getter {
            true => {
                let yields = Signature {
                    returns: 1,
                    result: value.clone(),
                    ..Signature::default()
                };
                project.signatures.insert(key, yields);
                vec![tree::Stmt::Return(Some(element.clone()))]
            }
            false => {
                let mut info = VarInfo::new(Width::Cell);
                info.kind = value.clone();
                head.vars.insert(Var::Param(2), info);
                vec![stored.clone()]
            }
        };
        functions.push(tree::Function { head, body });
    }
    functions
}

#[test]
fn an_indexers_getter_and_the_one_setter_written_with_its_index_and_type_are_one_indexer() {
    use crate::gta6::script::class::Role;
    let (int, cell) = (Kind::I32, Kind::Unknown);
    let named = Kind::Object("type_00003300000000AA".to_owned());
    // Two getters and three setters: each getter has the setter of its index and its type; the
    // setter of another value type has none.
    let accessors = [
        (1, "get_Item", int.clone(), cell.clone()),
        (2, "set_Item", int.clone(), cell.clone()),
        (3, "get_Item", cell.clone(), cell.clone()),
        (4, "set_Item", cell.clone(), cell.clone()),
        (5, "set_Item", int.clone(), named.clone()),
    ];
    let (mut names, mut project) = (Names::default(), project());
    let functions = indexers(&accessors, &mut names, &mut project);
    let program = head().program;
    let cx = Context::new(&names, &project, Options::at(Level::Source));
    let unit = classes::unit(program, Vec::new(), functions, &cx);
    let Some(class) = unit.classes.iter().find(|class| class.key == CLASS) else {
        panic!("no class");
    };
    let pairs = classes::indexer_pairs(&class.methods, &project);
    let ats = |n: usize| class.methods[n].function.head.at;
    let pairs: Vec<(u32, Option<u32>)> = pairs.iter().map(|(g, s)| (ats(*g), s.map(ats))).collect();
    assert_eq!(pairs, [(0x100, Some(0x200)), (0x300, Some(0x400))]);
    // ⚠ The setter of a value the getter does not yield keeps its own type, as a method.
    let roles: Vec<Role> = class.methods.iter().map(|m| m.role).collect();
    let (get, set) = (Role::Getter, Role::Setter);
    assert_eq!(roles, [get, set, get, set, Role::Method]);
    let mut out = String::new();
    let (getter, setter) = (&class.methods[0], Some(&class.methods[1]));
    super::indexer(&mut out, getter, setter, "CThing", 1, &cx);
    let expected = "    virtual Cell this[int p1] // func_000100
    {
        get
        {
            return this.f_8;
        }
        set // func_000200
        {
            this.f_8 = value;
        }
    }
";
    assert_eq!(out, expected);

    // A pointer and a cell of no proved kind are one cell of no named type either way.
    let loose = [
        (1, "get_Item", Kind::Pointer, cell.clone()),
        (2, "set_Item", cell.clone(), Kind::Pointer),
    ];
    let (mut names, mut project) = (Names::default(), self::project());
    let functions = indexers(&loose, &mut names, &mut project);
    let cx = Context::new(&names, &project, Options::at(Level::Source));
    let unit = classes::unit(program, Vec::new(), functions, &cx);
    let class = unit.classes.iter().find(|class| class.key == CLASS);
    let pairs = class.map(|class| classes::indexer_pairs(&class.methods, &project));
    assert_eq!(pairs, Some(vec![(0, Some(1))]));
    // A setter written exactly with one getter is that one's; the other pairs loosely with what
    // is left, as a type's own and an interface's indexers do.
    let both = [
        (1, "get_Item", cell.clone(), cell.clone()),
        (2, "set_Item", cell.clone(), cell.clone()),
        (3, "get_Item", Kind::Pointer, cell.clone()),
        (4, "set_Item", Kind::Pointer, Kind::Pointer),
    ];
    let (mut names, mut project) = (Names::default(), self::project());
    let functions = indexers(&both, &mut names, &mut project);
    let cx = Context::new(&names, &project, Options::at(Level::Source));
    let unit = classes::unit(program, Vec::new(), functions, &cx);
    let class = unit.classes.iter().find(|class| class.key == CLASS);
    let pairs = class.map(|class| classes::indexer_pairs(&class.methods, &project));
    assert_eq!(pairs, Some(vec![(0, Some(1)), (2, Some(3))]));
    // Two getters written alike are no indexer, nor the setters written with them.
    let alike = [
        (1, "get_Item", cell.clone(), cell.clone()),
        (2, "set_Item", cell.clone(), cell.clone()),
        (3, "get_Item", cell.clone(), cell.clone()),
    ];
    let (mut names, mut project) = (Names::default(), self::project());
    let functions = indexers(&alike, &mut names, &mut project);
    let cx = Context::new(&names, &project, Options::at(Level::Source));
    let unit = classes::unit(program, Vec::new(), functions, &cx);
    let class = unit.classes.iter().find(|class| class.key == CLASS);
    let roles: Vec<Role> = (class.into_iter())
        .flat_map(|class| class.methods.iter().map(|m| m.role))
        .collect();
    assert_eq!(roles, [Role::Method; 3]);
}

#[test]
fn an_indexer_and_the_properties_a_file_declares_read_back_by_the_functions_their_comments_name() {
    let int = Kind::I32;
    let accessors = [
        (1, "get_Item", int.clone(), Kind::Unknown),
        (2, "set_Item", int.clone(), Kind::Unknown),
    ];
    let (mut names, mut project) = (Names::default(), project());
    let mut functions = indexers(&accessors, &mut names, &mut project);
    // A count read from the field, and a name stored to it, alone of their properties.
    let mut count = functions[0].clone();
    count.head.at = 0x700;
    count.head.name = "func_000700".to_owned();
    count.head.params = 1;
    let mut name = functions[1].clone();
    name.head.at = 0x800;
    name.head.name = "func_000800".to_owned();
    name.head.params = 2;
    name.body = vec![simple(Stmt::Store {
        kind: crate::gta6::script::ir::StoreKind::U64,
        addr: param(0),
        offset: 8,
        value: param(1),
    })];
    let program = head().program;
    for (at, slot, accessor) in [(0x700, 7, "get_Count"), (0x800, 8, "set_Name")] {
        let member = crate::gta6::script::project::Member {
            owner: CLASS,
            role: crate::gta6::script::class::Role::Method,
            is_static: false,
            slot: Some(slot),
        };
        let key = crate::gta6::script::ir::FunctionKey::new(program, at);
        project.members.insert(key, member);
        names.methods.insert((CLASS, slot), accessor.to_owned());
    }
    functions.extend([count, name]);
    let options = Options::at(Level::Source);
    // Switched off by its name, a script's accessor is the method it is.
    let off = Context::new(&names, &project, options.without(Pass::Accessors));
    let unit = classes::unit(program, Vec::new(), functions.clone(), &off);
    let files = crate::gta6::script::emit::unit(&unit, &off, &Stats::default());
    let text = &files[0].text;
    assert!(
        !text.contains("this[") && !text.contains("Count =>"),
        "{text}"
    );
    assert!(super::declared_accessors(&unit.classes, &off).is_empty());
    let cx = Context::new(&names, &project, options);
    let unit = classes::unit(program, Vec::new(), functions, &cx);
    let files = crate::gta6::script::emit::unit(&unit, &cx, &Stats::default());
    let text = &files[0].text;
    for line in [
        "public virtual Cell this[int p1] // func_000100",
        "set // func_000200",
        "public virtual Cell Count => f_8; // func_000700",
        "public virtual int Name // func_000800",
    ] {
        assert!(text.contains(line), "{line} in\n{text}");
    }
    let accessors = super::declared_accessors(&unit.classes, &cx);
    assert_eq!(accessors.len(), 4);
    let read = reparse::agrees_members(text, &accessors, &names, options, &project);
    assert!(read.iter().all(Result::is_ok), "{read:?}\n{text}");
    // ⚠ A setter's body under another accessor's comment reads as another function.
    let swapped = text.replace("set // func_000200", "set // func_000700");
    let read = reparse::agrees_members(&swapped, &accessors, &names, options, &project);
    assert!(read.iter().any(Result::is_err), "{swapped}");
    // An expression-bodied getter whose value differs from the function's.
    let other = text.replace("Count => f_8;", "Count => f_10;");
    let read = reparse::agrees_members(&other, &accessors, &names, options, &project);
    assert!(read.iter().any(Result::is_err), "{other}");
}

#[test]
fn a_direct_call_of_a_member_declared_a_property_reads_as_the_property_but_a_bases_on_this() {
    use crate::gta6::script::class::Role;
    use crate::gta6::script::ir::{FunctionKey, Returns, Scalar};
    use crate::gta6::script::project::{FieldFacts, Member};
    let (mut names, mut project) = (Names::default(), project());
    let program = head().program;
    let field = FieldFacts {
        offset: 8,
        bytes: 8,
        kind: Kind::Unknown,
    };
    project.fields.insert(CLASS, vec![field]);
    // The class's count, at 0x100 in slot 5, read from its field.
    let key = FunctionKey::new(program, 0x100);
    let member = Member {
        owner: CLASS,
        role: Role::Method,
        is_static: false,
        slot: Some(5),
    };
    project.members.insert(key, member);
    names.methods.insert((CLASS, 5), "get_Count".to_owned());
    let mut getter = head();
    getter.at = 0x100;
    getter.name = "func_000100".to_owned();
    getter.returns = Returns::Cell;
    let field = Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(param(0)),
        offset: 8,
    };
    let count = tree::Function {
        head: getter,
        body: vec![tree::Stmt::Return(Some(field))],
    };
    // A free function that takes the count of what it is given, by the function itself.
    let direct = Expr::Call {
        callee: Callee::Local {
            at: 0x100,
            name: "func_000100".to_owned(),
        },
        args: vec![param(1)],
        returns: Some(1),
    };
    let options = Options::at(Level::Source);
    let caller = read(vec![taken(0, direct.clone())], &names, &project, options);
    let cx = Context::new(&names, &project, options);
    let unit = classes::unit(program, Vec::new(), vec![count.clone(), caller], &cx);
    let files = crate::gta6::script::emit::unit(&unit, &cx, &Stats::default());
    let text = &files[0].text;
    assert!(text.contains("Count => f_8; // func_000100"), "{text}");
    assert!(text.contains("local_0 = p1.Count;"), "{text}");
    let functions: Vec<&tree::Function> = unit.functions.iter().map(|m| &m.function).collect();
    let back = reparse::agrees_file(text, &names, &functions, options, &project);
    let back = back.unwrap_or_else(|why| panic!("{why}\n{text}"));
    assert!(back.iter().all(Result::is_ok), "{back:?}\n{text}");

    // ⚠ Run on `this` by a method of another class, it may be a base's: it stays the call.
    const DERIVED: TypeKey = TypeKey(0x23 << 40);
    let derived = TypeFacts {
        base: Some(CLASS),
        home: 0x1122_3344,
        ..TypeFacts::default()
    };
    project.types.insert(DERIVED, derived);
    let own = FunctionKey::new(program, 0x40);
    let in_derived = Member {
        owner: DERIVED,
        role: Role::Method,
        is_static: false,
        slot: None,
    };
    project.members.insert(own, in_derived);
    let on_this = Expr::Call {
        callee: Callee::Local {
            at: 0x100,
            name: "func_000100".to_owned(),
        },
        args: vec![param(0)],
        returns: Some(1),
    };
    let caller = read(vec![taken(0, on_this)], &names, &project, options);
    let cx = Context::new(&names, &project, options);
    let unit = classes::unit(program, Vec::new(), vec![count, caller], &cx);
    let files = crate::gta6::script::emit::unit(&unit, &cx, &Stats::default());
    let text = &files[0].text;
    // The base's member stays the call, written as `implied-this` writes a method of the receiver.
    assert!(text.contains("local_0 = func_000100();"), "{text}");
}

#[test]
fn an_indexer_on_a_receiver_of_no_written_type_and_a_values_accessor_on_a_pointer_stay_calls() {
    let (names, project) = (Names::default(), project());
    let options = Options::at(Level::Source);
    let token = Expr::Call {
        callee: Callee::Builtin {
            path: "System.Threading.CancellationToken.get_IsCancellationRequested".to_owned(),
            ty: 9,
            method: 4,
        },
        args: vec![Expr::AddrOf {
            var: Var::Local(2),
            cell: 0,
        }],
        returns: Some(1),
    };
    let body = vec![
        taken(0, through("get_Item", 3, vec![param(1), param(0)], 1)),
        eval(through("set_Item", 4, vec![param(1), param(0), seven()], 0)),
        taken(1, token),
    ];
    // `p1` holds no proved kind and `local_2` is a pointer.
    let untyped = [(Var::Local(2), Kind::Pointer)];
    let f = read_as(body, &untyped, &names, &project, options);
    let text = written(&f, &names, &project, options);
    for line in [
        "local_0 = p1.get_Item(p0);",
        "p1.set_Item(p0, 7);",
        "CancellationToken.get_IsCancellationRequested(&local_2);",
    ] {
        assert!(text.contains(line), "{line} in\n{text}");
    }
    reparse::agrees_source_named(&f, &text, options, &project, &names)
        .unwrap_or_else(|why| panic!("{why}\n{text}"));
}

#[test]
fn a_structs_member_run_on_this_by_another_of_its_members_reads_as_its_property() {
    use crate::gta6::script::class::Role;
    use crate::gta6::script::ir::{FunctionKey, Returns, Scalar};
    use crate::gta6::script::project::{FieldFacts, Member};
    // A struct: its methods take the address of its value, which reads as no receiver.
    const STRUCT: TypeKey = TypeKey(0x24 << 40);
    let mut project = Project::default();
    let facts = TypeFacts {
        flags: 0x04,
        home: 0x1122_3344,
        ..TypeFacts::default()
    };
    project.types.insert(STRUCT, facts);
    let field = FieldFacts {
        offset: 8,
        bytes: 8,
        kind: Kind::Unknown,
    };
    project.fields.insert(STRUCT, vec![field]);
    let mut names = Names::default();
    names.methods.insert((STRUCT, 2), "get_Entry".to_owned());
    let program = head().program;
    let member = |slot: Option<u32>| Member {
        owner: STRUCT,
        role: Role::Method,
        is_static: false,
        slot,
    };
    project
        .members
        .insert(FunctionKey::new(program, 0x100), member(Some(2)));
    project
        .members
        .insert(FunctionKey::new(program, 0x40), member(None));
    let mut getter = head();
    getter.at = 0x100;
    getter.name = "func_000100".to_owned();
    getter.returns = Returns::Cell;
    let field = Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(param(0)),
        offset: 8,
    };
    let entry = tree::Function {
        head: getter,
        body: vec![tree::Stmt::Return(Some(field))],
    };
    // The struct's other member returns its entry, by the function itself, run on `this`.
    let on_this = Expr::Call {
        callee: Callee::Local {
            at: 0x100,
            name: "func_000100".to_owned(),
        },
        args: vec![param(0)],
        returns: Some(1),
    };
    let mut current = head();
    current.returns = Returns::Cell;
    let current = tree::Function {
        head: current,
        body: vec![tree::Stmt::Return(Some(on_this.clone()))],
    };
    let options = Options::at(Level::Source);
    let cx = Context::new(&names, &project, options);
    let unit = classes::unit(program, Vec::new(), vec![entry, current], &cx);
    let files = crate::gta6::script::emit::unit(&unit, &cx, &Stats::default());
    let text = &files[0].text;
    assert!(text.contains("Entry => f_8; // func_000100"), "{text}");
    assert!(text.contains("return this.Entry;"), "{text}");
    let accessors = super::declared_accessors(&unit.classes, &cx);
    let read = reparse::agrees_members(text, &accessors, &names, options, &project);
    assert!(read.iter().all(Result::is_ok), "{read:?}\n{text}");
    // The reading comes off whole.
    let Some(class) = unit.classes.iter().find(|class| class.key == STRUCT) else {
        panic!("no struct");
    };
    let held = (class.methods.iter()).find(|m| m.function.head.at == 0x40);
    let body = held.map(|m| tree::desugar(m.function.body.clone()));
    assert_eq!(body, Some(vec![tree::Stmt::Return(Some(on_this))]));
}

/// A class whose field at byte 8 holds one of its own and whose getters `get_Key` (slot 7) and `get_Count` (slot 8) are the functions at 0x700 and 0x800: the file written of them, and the read-back of their declarations.
fn getters_read(
    key: Vec<tree::Stmt>,
    count: Vec<tree::Stmt>,
) -> (String, Vec<Result<(), reparse::ReparseError>>) {
    use crate::gta6::script::ir::{FunctionKey, Returns};
    let (mut names, mut project) = (Names::default(), project());
    // The field at byte 8 holds an object of the class.
    let field = crate::gta6::script::project::FieldFacts {
        offset: 8,
        bytes: 8,
        kind: Kind::Object(CLASS.to_string()),
    };
    project.fields.insert(CLASS, vec![field]);
    let program = head().program;
    let mut functions = Vec::new();
    for (at, slot, accessor, body) in [(0x700, 7, "get_Key", key), (0x800, 8, "get_Count", count)] {
        let member = crate::gta6::script::project::Member {
            owner: CLASS,
            role: crate::gta6::script::class::Role::Method,
            is_static: false,
            slot: Some(slot),
        };
        project
            .members
            .insert(FunctionKey::new(program, at), member);
        names.methods.insert((CLASS, slot), accessor.to_owned());
        let mut getter = head();
        getter.at = at;
        getter.name = format!("func_{at:06X}");
        getter.returns = Returns::Cell;
        functions.push(tree::Function { head: getter, body });
    }
    let options = Options::at(Level::Source);
    let cx = Context::new(&names, &project, options);
    let unit = classes::unit(program, Vec::new(), functions, &cx);
    let files = crate::gta6::script::emit::unit(&unit, &cx, &Stats::default());
    let text = files[0].text.clone();
    let accessors = super::declared_accessors(&unit.classes, &cx);
    let read = reparse::agrees_members(&text, &accessors, &names, options, &project);
    (text, read)
}

#[test]
fn a_getter_that_declares_its_local_with_its_zero_or_calls_a_method_of_a_field_reads_back() {
    use crate::gta6::script::ir::{BinOp, Scalar};
    let field = |offset: u32| Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(param(0)),
        offset,
    };
    let zero = Expr::Const(Const {
        bits: 0,
        kind: Kind::Unknown,
    });
    // The local is given in a branch and returned: the source level declares it at the top, with its zero.
    let set = tree::Stmt::If {
        cond: Expr::Binary {
            op: BinOp::Ne,
            at: Kind::Unknown,
            l: Box::new(field(0x18)),
            r: Box::new(zero),
        },
        then: vec![taken(0, seven())],
        els: Vec::new(),
    };
    let key = vec![set, tree::Stmt::Return(Some(local(0)))];
    // A method of the object a field holds, called by the field's name alone.
    let held = Expr::Sugar {
        kind: ExprSugar::Field { owner: CLASS },
        e: Box::new(field(8)),
    };
    let method = Expr::Sugar {
        kind: ExprSugar::Method,
        e: Box::new(through("Method_4", 4, vec![held], 1)),
    };
    let count = vec![tree::Stmt::Return(Some(method))];
    let (text, read) = getters_read(key, count);
    for line in [
        "public virtual Cell Key // func_000700",
        "= 0;",
        "public virtual Cell Count => f_8.Method_4(); // func_000800",
    ] {
        assert!(text.contains(line), "{line} in\n{text}");
    }
    assert!(read.iter().all(Result::is_ok), "{read:?}\n{text}");
}

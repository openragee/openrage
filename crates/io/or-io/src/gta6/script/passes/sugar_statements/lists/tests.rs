use std::collections::BTreeMap;

use super::*;
use crate::gta6::script::ir::{Const, Head, Returns, Scalar, VarInfo, Width};
use crate::gta6::script::passes::sugar_statements::{rewrite, Found};
use crate::gta6::script::{Context, Names, Options, Pass, Project};

/// The enumerator, the value it is made in, the list taken, the list fetched each round, the item.
const E: Var = Var::Local(0);
const MADE: Var = Var::Value { at: 0x40, index: 0 };
const LIST: Var = Var::Local(8);
const FETCHED: Var = Var::Local(9);
const ITEM: Var = Var::Local(3);

fn int(value: i32) -> Expr {
    Expr::Const(Const::i32(value))
}

fn address(var: Var) -> Expr {
    Expr::AddrOf { var, cell: 0 }
}

fn assign(target: Var, value: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Assign { target, value })
}

fn store(var: Var, offset: u32, value: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Store {
        kind: ir::StoreKind::I32,
        addr: address(var),
        offset,
        value,
    })
}

/// `var.f_<offset>`, a part of a variable's own cells.
fn own(var: Var, offset: u32, ty: Scalar) -> Expr {
    Expr::Load {
        ty,
        addr: Box::new(address(var)),
        offset,
    }
}

/// `var->f_<offset>`, through the reference the variable holds.
fn through_var(var: Var, offset: u32, ty: Scalar) -> Expr {
    Expr::Load {
        ty,
        addr: Box::new(Expr::Var(var)),
        offset,
    }
}

fn native(name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: name.to_owned(),
            hash: 0xA1,
            rva: 0,
        },
        args,
        returns: Some(1),
    }
}

fn eval(e: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Eval(e))
}

/// `made = default; list = p0.f_10; made.f_0 = list; made.f_8 = 0; made.f_C = list.f_14; made.f_10 = 0; e = made;`.
fn setup() -> Vec<Stmt> {
    vec![
        assign(MADE, Expr::ZeroSlots(3)),
        assign(LIST, through_var(Var::Param(0), 0x10, Scalar::U64)),
        store(MADE, 0, Expr::Var(LIST)),
        store(MADE, 8, int(0)),
        store(MADE, 0xC, through_var(LIST, 0x14, Scalar::I32)),
        store(MADE, 0x10, int(0)),
        assign(E, Expr::Var(MADE)),
    ]
}

/// `e.f_8 = e[0]->f_10 + 1; e.f_10 = 0;`.
fn reset() -> Vec<Stmt> {
    let list = Expr::Cell {
        base: Box::new(Expr::Var(E)),
        index: 0,
    };
    let count = Expr::Load {
        ty: Scalar::I32,
        addr: Box::new(list),
        offset: 0x10,
    };
    vec![
        store(E, 8, Expr::binary(BinOp::Add, count, int(1))),
        store(E, 0x10, int(0)),
    ]
}

/// The loop, with the reset in its arm where `inside`, and `body` after the item is taken.
fn round(inside: bool, body: Vec<Stmt>) -> Stmt {
    let version = Expr::binary(
        BinOp::Ne,
        own(E, 0xC, Scalar::I32),
        through_var(FETCHED, 0x14, Scalar::I32),
    );
    let count = Expr::Binary {
        op: BinOp::Ge,
        at: Kind::U32,
        l: Box::new(own(E, 8, Scalar::U32)),
        r: Box::new(through_var(FETCHED, 0x10, Scalar::U32)),
    };
    let mut arm = if inside { reset() } else { Vec::new() };
    arm.push(Stmt::Break);
    let element = Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_get_i32".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![through_var(FETCHED, 8, Scalar::U64), own(E, 8, Scalar::I32)],
        returns: Some(1),
    };
    let mut round = vec![
        assign(
            FETCHED,
            Expr::Cell {
                base: Box::new(Expr::Var(E)),
                index: 0,
            },
        ),
        Stmt::If {
            cond: Expr::binary(BinOp::LogicalOr, version, count),
            then: arm,
            els: Vec::new(),
        },
        store(E, 0x10, element),
        Stmt::Simple(ir::Stmt::StepI32 {
            addr: address(E),
            offset: 8,
            down: false,
        }),
    ];
    round.extend(body);
    Stmt::While {
        cond: Expr::Const(Const::bool(true)),
        body: round,
    }
}

/// The whole expansion, the reset after the loop unless `inside`, the item taken into `local_3` first.
fn site(inside: bool, body: Vec<Stmt>) -> Vec<Stmt> {
    let mut taken = vec![assign(ITEM, own(E, 0x10, Scalar::I32))];
    taken.extend(body);
    bare_site(inside, taken)
}

/// [`site`] with no item taken: the body as it is.
fn bare_site(inside: bool, body: Vec<Stmt>) -> Vec<Stmt> {
    let mut stmts = setup();
    stmts.push(round(inside, body));
    if !inside {
        stmts.extend(reset());
    }
    stmts
}

fn function(body: Vec<Stmt>) -> tree::Function {
    let wide = |cells: u32| VarInfo {
        width: Width::Cells,
        kind: Kind::Aggregate(cells),
        name: None,
        single: false,
    };
    let vars = BTreeMap::from([(E, wide(3)), (MADE, wide(3))]);
    tree::Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at: 0x10,
            name: "func_000010".to_owned(),
            returns: Returns::Cell,
            params: 1,
            locals: 16,
            vars,
            incomplete: None,
        },
        body,
    }
}

/// What the pass makes of `body`.
fn read_with(body: Vec<Stmt>, options: Options) -> (Vec<Stmt>, Found) {
    let mut f = function(body);
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, options);
    let found = rewrite(&mut f, &cx);
    (f.body, found)
}

fn read(body: Vec<Stmt>) -> (Vec<Stmt>, Found) {
    read_with(body, Options::default())
}

#[test]
fn a_list_enumerator_made_advanced_and_reset_in_place_is_a_foreach() {
    for inside in [true, false] {
        let used = eval(native("USE", vec![Expr::Var(ITEM)]));
        let (is, found) = read(site(inside, vec![used.clone()]));
        assert_eq!(found.lists, 1, "{is:#?}");
        let [Stmt::Sugar(sugar)] = is.as_slice() else {
            panic!("one construct: {is:#?}");
        };
        let Sugar::InlinedForeach {
            setup: made,
            item,
            body,
            reset: cleared,
            ..
        } = &**sugar
        else {
            panic!("a foreach: {sugar:?}");
        };
        assert_eq!(body.as_slice(), std::slice::from_ref(&used));
        assert_eq!(item.targets(), [ITEM]);
        assert_eq!(made.len(), 7);
        assert_eq!(cleared.len(), 2);
        assert_eq!(
            listed(made),
            Some(&through_var(Var::Param(0), 0x10, Scalar::U64))
        );
        // The way back is the loop with the reset in its arm.
        assert_eq!(
            tree::desugar(is.clone()),
            site(true, vec![eval(native("USE", vec![Expr::Var(ITEM)]))])
        );
        // Switched off by its name, the loop stays as it was, and `foreach` reads the rest.
        let was = site(inside, vec![used.clone()]);
        let off = Options::default().without(Pass::ListForeach);
        let (is, found) = read_with(was.clone(), off);
        assert_eq!((found.lists, is), (0, was));
    }
}

#[test]
fn a_list_enumerator_the_body_names_stays_a_loop_and_an_item_not_its_own_is_taken_from_one_made() {
    let named_in_body = eval(native("USE", vec![Expr::Var(E)]));
    let was = site(true, vec![named_in_body]);
    let (is, found) = read(was.clone());
    assert_eq!((found.lists, is), (0, was));
    // The variable the body takes the item into is changed, handed, or read after the loop: it
    // is no `foreach`'s own, so it takes the item from one made for it.
    let made = Var::Value { at: 0x10, index: 0 };
    let item_changed = vec![assign(ITEM, int(4))];
    let item_handed = vec![eval(native("FILL", vec![address(ITEM)]))];
    let mut read_after = site(true, Vec::new());
    read_after.push(eval(native("USE", vec![Expr::Var(ITEM)])));
    for was in [
        site(true, item_changed),
        site(true, item_handed),
        read_after,
    ] {
        let (is, found) = read(was.clone());
        assert_eq!(found.lists, 1, "{is:#?}");
        let Some(Stmt::Sugar(sugar)) = is.first() else {
            panic!("a construct: {is:#?}");
        };
        let Sugar::InlinedForeach { item, body, .. } = &**sugar else {
            panic!("a foreach: {sugar:?}");
        };
        assert_eq!(item.targets(), [made]);
        assert_eq!(body.first(), Some(&assign(ITEM, Expr::Var(made))));
    }
    // A `break` of the loop where the reset stands after it: the reset would run on that way out.
    let broken = site(
        false,
        vec![Stmt::If {
            cond: Expr::Var(Var::Param(1)),
            then: vec![Stmt::Break],
            els: Vec::new(),
        }],
    );
    let (is, found) = read(broken.clone());
    assert_eq!((found.lists, is), (0, broken));
    // With the reset in the arm, a `break` leaves as it did.
    let (_, found) = read(site(
        true,
        vec![Stmt::If {
            cond: Expr::Var(Var::Param(1)),
            then: vec![Stmt::Break],
            els: Vec::new(),
        }],
    ));
    assert_eq!(found.lists, 1);
    // A test of another part, or a signed count.
    let mut other = site(true, Vec::new());
    if let Some(Stmt::While { body, .. }) = other.get_mut(7) {
        if let Stmt::If {
            cond: Expr::Binary { r, .. },
            ..
        } = &mut body[1]
        {
            if let Expr::Binary { at, .. } = &mut **r {
                *at = Kind::I32;
            }
        }
    }
    let (is, found) = read(other.clone());
    assert_eq!((found.lists, is), (0, other));
    // Switched off with `foreach`.
    let was = site(true, Vec::new());
    let (is, found) = read_with(was.clone(), Options::default().without(Pass::Foreach));
    assert_eq!((found.lists, is), (0, was));
}

#[test]
fn a_list_enumerator_read_as_foreach_is_written_by_its_item_and_its_list_and_reads_back() {
    use crate::gta6::script::{print, reparse};
    let used = eval(native("USE", vec![Expr::Var(ITEM)]));
    let mut f = function(site(false, vec![used]));
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    assert_eq!(rewrite(&mut f, &cx).lists, 1);
    let mut text = String::new();
    print::function_in(&mut text, &f, &cx);
    assert!(text.contains("foreach (Cell local_3 in p0.f_10)"), "{text}");
    // Nothing of the enumerator is written: no part of it, no declaration of it.
    assert!(
        !text.contains("f_C") && !text.contains("local_0") && !text.contains("local_9"),
        "{text}"
    );
    assert_eq!(
        reparse::agrees_source(&f, &text, cx.options, false),
        Ok(()),
        "{text}"
    );
    let other = text.replace("in p0.f_10)", "in p0.f_18)");
    assert!(
        reparse::agrees_source(&f, &other, cx.options, false).is_err(),
        "{other}"
    );
}

#[test]
fn a_list_enumerator_whose_item_the_body_reads_in_place_is_a_foreach_over_an_item_made_for_it() {
    let current = || own(E, 0x10, Scalar::I32);
    let body = vec![
        eval(native("USE", vec![current()])),
        eval(native("MORE", vec![current(), Expr::Var(Var::Param(1))])),
    ];
    let (is, found) = read_with(bare_site(true, body), Options::default());
    assert_eq!(found.lists, 1, "{is:#?}");
    let [Stmt::Sugar(sugar)] = is.as_slice() else {
        panic!("one construct: {is:#?}");
    };
    let Sugar::InlinedForeach { item, body, .. } = &**sugar else {
        panic!("a foreach: {sugar:?}");
    };
    let made = Var::Value { at: 0x10, index: 0 };
    assert_eq!(
        **item,
        ir::Stmt::Assign {
            target: made,
            value: current()
        }
    );
    let uses = vec![
        eval(native("USE", vec![Expr::Var(made)])),
        eval(native(
            "MORE",
            vec![Expr::Var(made), Expr::Var(Var::Param(1))],
        )),
    ];
    assert_eq!(*body, uses);
    // Read at another width, or the enumerator named otherwise: no item is made.
    let other = vec![
        eval(native("USE", vec![current()])),
        eval(native("USE", vec![own(E, 0x10, Scalar::U8)])),
    ];
    let was = bare_site(true, other);
    let (is, found) = read(was.clone());
    assert_eq!((found.lists, is), (0, was));
    let named = vec![eval(native("USE", vec![current(), own(E, 8, Scalar::I32)]))];
    let was = bare_site(true, named);
    let (is, found) = read(was.clone());
    assert_eq!((found.lists, is), (0, was));
}

#[test]
fn two_loops_that_make_their_enumerators_in_the_same_variables_are_each_a_foreach() {
    // Each sets every variable of its shape before it reads it: no value goes from one to the next.
    let used = |n: i32| eval(native("USE", vec![Expr::Var(ITEM), int(n)]));
    let mut body = site(true, vec![used(1)]);
    body.extend(site(false, vec![used(2)]));
    let (is, found) = read(body.clone());
    assert_eq!(found.lists, 2, "{is:#?}");
    // A naming of the enumerator outside both keeps both loops.
    body.push(eval(native("USE", vec![own(E, 8, Scalar::I32)])));
    let (is, found) = read(body.clone());
    assert_eq!((found.lists, is), (0, body));
}

#[test]
fn a_search_over_a_list_gives_its_value_for_nothing_found_before_the_loop() {
    const FOUND: Var = Var::Local(11);
    // `found = 0` in the arm that leaves where the list is run through; `found = 5; break;` in the body.
    let search = |body: Vec<Stmt>| {
        let mut stmts = site(true, body);
        if let Some(Stmt::While { body, .. }) = stmts.get_mut(7) {
            if let Stmt::If { then, .. } = &mut body[1] {
                then.insert(2, assign(FOUND, int(0)));
            }
        }
        stmts.push(eval(native("USE", vec![Expr::Var(FOUND)])));
        stmts
    };
    let hit = || Stmt::If {
        cond: Expr::Var(ITEM),
        then: vec![assign(FOUND, int(5)), Stmt::Break],
        els: Vec::new(),
    };
    let (is, found) = read(search(vec![hit()]));
    assert_eq!(found.lists, 1, "{is:#?}");
    assert_eq!(is.first(), Some(&assign(FOUND, int(0))), "{is:#?}");
    assert!(matches!(is.get(1), Some(Stmt::Sugar(_))), "{is:#?}");
    // The body reads the value, or gives it where it goes on: no move, no `foreach`.
    let reads = vec![hit(), eval(native("USE", vec![Expr::Var(FOUND)]))];
    let was = search(reads);
    let (is, found) = read(was.clone());
    assert_eq!((found.lists, is), (0, was));
    let goes_on = vec![assign(FOUND, int(5)), hit()];
    let was = search(goes_on);
    let (is, found) = read(was.clone());
    assert_eq!((found.lists, is), (0, was));
}

#[test]
fn a_list_of_values_of_several_cells_cleared_by_their_bytes_is_a_foreach_over_an_item_of_their_cells(
) {
    let clear = |var: Var| {
        Stmt::Simple(ir::Stmt::ZeroBytes {
            addr: Expr::AddrOf { var, cell: 2 },
            bytes: 20,
        })
    };
    let bytes = || Expr::LoadBytes {
        addr: Box::new(address(E)),
        offset: 0x10,
        bytes: 20,
    };
    let used = eval(native(
        "USE",
        vec![Expr::ExtractBytes {
            value: Box::new(bytes()),
            offset: 0,
            bytes: 4,
        }],
    ));
    let mut stmts = bare_site(false, vec![used]);
    // The value made and the item reset are cleared by their bytes, and the element stored whole.
    stmts[5] = clear(MADE);
    let last = stmts.len() - 1;
    stmts[last] = clear(E);
    if let Some(Stmt::While { body, .. }) = stmts.get_mut(7) {
        if let Stmt::Simple(ir::Stmt::Store { value, .. }) = &body[2] {
            let value = value.clone();
            body[2] = Stmt::Simple(ir::Stmt::StoreBytes {
                addr: address(E),
                offset: 0x10,
                bytes: 20,
                value,
            });
        }
    }
    let mut f = function(stmts);
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let found = rewrite(&mut f, &cx);
    assert_eq!(found.lists, 1, "{:#?}", f.body);
    let made = Var::Value { at: 0x10, index: 0 };
    assert_eq!(
        f.head.vars.get(&made).map(|info| info.kind.clone()),
        Some(Kind::Aggregate(3))
    );
}

const FOUND: Var = Var::Local(11);

/// The search of `a_search_over_a_list_gives_..`, giving `found` its value for nothing found in the arm, with `body` after the item is taken and the list taken from `from` where one is given.
fn search(found: Var, body: Vec<Stmt>, from: Option<Var>) -> Vec<Stmt> {
    let mut stmts = site(true, body);
    if let Some(from) = from {
        stmts[1] = assign(LIST, through_var(from, 0x10, Scalar::U64));
    }
    if let Some(Stmt::While { body, .. }) = stmts.get_mut(7) {
        if let Stmt::If { then, .. } = &mut body[1] {
            then.insert(2, assign(found, int(0)));
        }
    }
    stmts
}

/// `if (item) { found = 5; break; }`.
fn hit(found: Var) -> Stmt {
    Stmt::If {
        cond: Expr::Var(ITEM),
        then: vec![assign(found, int(5)), Stmt::Break],
        els: Vec::new(),
    }
}

/// `if (item == value) then`.
fn on(value: i32, then: Stmt) -> Stmt {
    Stmt::If {
        cond: Expr::binary(BinOp::Eq, Expr::Var(ITEM), int(value)),
        then: vec![then],
        els: Vec::new(),
    }
}

fn used(found: Var) -> Stmt {
    eval(native("USE", vec![Expr::Var(found)]))
}

/// That `was` is read as it stands: no `foreach`, no value moved.
fn kept(was: Vec<Stmt>) {
    let (is, found) = read(was.clone());
    assert_eq!((found.lists, is), (0, was));
}

#[test]
fn a_search_keeps_its_value_for_nothing_found_where_a_jump_leaves_the_loop_past_it() {
    let l = tree::Label::Block(7);
    let mut was = vec![assign(FOUND, int(9))];
    was.extend(search(FOUND, vec![on(7, Stmt::Goto(l)), hit(FOUND)], None));
    // What the jump goes to reads the value it had before the loop.
    was.extend([used(FOUND), Stmt::Return(None), Stmt::Label(l), used(FOUND)]);
    kept(was);
}

#[test]
fn a_search_keeps_its_value_for_nothing_found_where_a_break_gives_none() {
    let mut was = vec![assign(FOUND, int(9))];
    was.extend(search(FOUND, vec![on(7, Stmt::Break), hit(FOUND)], None));
    was.push(used(FOUND));
    kept(was);
}

#[test]
fn a_search_keeps_its_value_for_nothing_found_where_the_setup_reads_it() {
    let mut was = search(FOUND, vec![hit(FOUND)], Some(FOUND));
    was.push(used(FOUND));
    kept(was);
}

#[test]
fn a_search_keeps_its_value_for_nothing_found_where_it_is_a_global_a_call_may_read() {
    let global = Var::Global {
        program: 1,
        offset: 0x40,
        statics: true,
    };
    let reads = eval(native("READS", Vec::new()));
    let mut was = search(global, vec![reads, hit(global)], None);
    was.push(used(global));
    kept(was);
}

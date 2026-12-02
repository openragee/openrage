//! Iterators written as the methods they were compiled from: the one function that makes an
//! enumerator holds its `MoveNext`'s body, the enumerator's fields read as `this`, the parameters
//! and the locals, and the enumerator's class is written nowhere.

// What each field holds when the first `MoveNext` runs is read off the code: the function that
// makes the object stores constants, its receiver and its parameters into it, and an enumerable's
// `GetEnumerator` hands on the object or a copy, each way storing what it copies from the
// parameters' fields into the fields `MoveNext` reads. A field is the method's receiver or
// parameter only where every way gives it that; one no way sets is a local, which the body must
// assign before it reads it.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::class::{Class, Field, Method, Unit};
use crate::gta6::script::ir::{
    Callee, Expr, FunctionKey, Returns, Stmt, TypeKey, Var, FUNCTION_OFFSET,
};
use crate::gta6::script::tree::{self, Sugar};
use crate::gta6::script::{print, Context};

use super::calls::{every, named_types, Written};
use super::hoist::{self, Machine};
use super::{constant, kick, unwide, yields};

/// The paths a `GetEnumerator` is followed along; more leaves the class as it is.
const PATHS: usize = 8;

/// What a field holds when the first `MoveNext` runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// Parameter `k` of the function that made the object, its receiver the first, as many bytes of it as a store of this width keeps.
    Param(u32, u32),
    Const(u64),
}

/// What each field of an object holds, by offset, with the width of the store that put it there.
type Fields = BTreeMap<u32, (Held, u32)>;

/// Why an enumerator's class is written as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
enum Kept {
    #[error("a method of the class is none of an enumerator's: {0}")]
    Method(u32),
    #[error("no one function only makes the object, or another makes it too")]
    Made,
    #[error("no function only makes the object, and code elsewhere makes it")]
    MadeInLine,
    #[error("no code in sight makes the object")]
    MadeNowhere,
    #[error("the ways `GetEnumerator` hands on an object disagree on a field `MoveNext` reads")]
    Handed,
    #[error("a field holds what no variable of the method is")]
    Field,
    #[error("a method of the class is named outside it, or its type is in this program's text")]
    Named,
    #[error("another program may name its type")]
    Seen,
    #[error("the body does not read as the method's")]
    Hoisted,
}

/// The fields of the enumerator `MoveNext` steps: its state, the value it yields, and where an enumerable keeps the thread it was made on.
struct Layout {
    current: u32,
    /// How many bytes the value is.
    bytes: u32,
    thread: Option<u32>,
}

/// Writes each iterator of `unit` as the method it was compiled from; what was written, each with its way back.
pub(super) fn written(unit: &mut Unit, cx: &Context<'_>) -> Vec<Written> {
    let mut made = Vec::new();
    // ⚠ Read before any is written: a method written with an enumerator's body yields too, and its
    // class is no enumerator.
    let keys: Vec<TypeKey> = shown(unit).into_keys().collect();
    for key in keys {
        match one(unit, key, cx) {
            Ok(written) => made.extend(written),
            Err(why) => tracing::debug!(
                program = unit.program,
                class = %format!("{:016X}", key.0),
                reason = %why,
                "an enumerator's class is written"
            ),
        }
    }
    made
}

/// The enumerators of `unit` whose `MoveNext` reads as an iterator, each with the offsets of its class's methods: what another program must not name for the class to go.
pub(super) fn shown(unit: &Unit) -> BTreeMap<TypeKey, BTreeSet<u32>> {
    let mut found = BTreeMap::new();
    for class in classes(unit) {
        let steps = (class.methods.iter())
            .filter(|method| iterates(&method.function.body))
            .count();
        if steps == 1 {
            let methods = class.methods.iter().map(|m| m.function.head.at).collect();
            found.insert(class.key, methods);
        }
    }
    found
}

/// Every class of `unit`, at any depth.
fn classes(unit: &Unit) -> Vec<&Class> {
    let mut all = Vec::new();
    let mut open: Vec<&Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        all.push(class);
        open.extend(&class.nested);
    }
    all
}

fn class_of(unit: &Unit, key: TypeKey) -> Option<&Class> {
    classes(unit).into_iter().find(|class| class.key == key)
}

/// Whether a body holds a yield of an enumerator `yields` read.
fn iterates(body: &[tree::Stmt]) -> bool {
    let mut found = false;
    tree::each_sugar(body, &mut |sugar| {
        found |= matches!(sugar, Sugar::Yield { .. });
    });
    found
}

/// The simple statements and the ways out of a body written back, in order; `None` where it holds a test or a loop.
fn straight(body: &[tree::Stmt]) -> Option<Vec<tree::Stmt>> {
    let flat = tree::desugar(body.to_vec());
    let plain = flat
        .iter()
        .all(|stmt| matches!(stmt, tree::Stmt::Simple(_) | tree::Stmt::Return(_)));
    plain.then_some(flat)
}

/// Whether `e` reads the receiver's value field, `bytes` bytes at `at`, and nothing else of it: under readings, as cells, or boxed.
fn reads_field(e: &Expr, at: u32, bytes: u32) -> bool {
    let within = |offset: u32| offset >= at && u64::from(offset) < u64::from(at) + u64::from(bytes);
    let mut loads = 0usize;
    let mut fits = true;
    e.walk(&mut |node| match node {
        Expr::Load { addr, offset, .. } | Expr::LoadBytes { addr, offset, .. }
            if **addr == Expr::Var(Var::Param(0)) =>
        {
            loads += 1;
            fits &= within(*offset);
        }
        Expr::Call {
            callee: Callee::Intrinsic { .. },
            ..
        } => {}
        Expr::Call { .. } => fits = false,
        _ => {}
    });
    let mut named = 0usize;
    e.walk(&mut |node| {
        named += usize::from(matches!(
            node,
            Expr::Var(Var::Param(0))
                | Expr::AddrOf {
                    var: Var::Param(0),
                    ..
                }
        ));
    });
    fits && loads > 0 && named == loads
}

/// Whether a method is a straight-line method an enumerator's class holds beside `MoveNext`: the value got, a reset that does nothing, or a dispose that only stores constants into the object.
fn compilers(method: &Method, layout: &Layout) -> bool {
    let body = &method.function.body;
    let Some(flat) = straight(body) else {
        return false;
    };
    match flat.as_slice() {
        [] | [tree::Stmt::Return(None)] => true,
        [tree::Stmt::Return(Some(e))] => reads_field(e, layout.current, layout.bytes),
        stmts => stmts.iter().all(|stmt| match stmt {
            tree::Stmt::Simple(Stmt::Store {
                addr: Expr::Var(Var::Param(0)),
                value,
                ..
            }) => constant(value).is_some(),
            tree::Stmt::Simple(Stmt::ZeroBytes {
                addr: Expr::ByteOffset { addr, offset },
                ..
            }) => **addr == Expr::Var(Var::Param(0)) && constant(offset).is_some(),
            tree::Stmt::Return(None) => true,
            _ => false,
        }),
    }
}

/// Whether `method` has the signature and branching shape of an enumerable's `GetEnumerator`.
fn is_getter(method: &Method) -> bool {
    !method.is_static
        && method.function.head.params == 1
        && method.function.head.returns == Returns::Cell
        && straight(&method.function.body).is_none()
}

/// The non-intrinsic callee a call invokes, compared by target identity rather than display name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum CalleeKey {
    Local(u32),
    Import(u32, u32),
    Native(u64),
    Builtin(u32, u32),
    Virtual(String, u32),
}

impl CalleeKey {
    fn of(callee: &Callee) -> Option<CalleeKey> {
        Some(match callee {
            Callee::Local { at, .. } => CalleeKey::Local(*at),
            Callee::Import { program, at, .. } => {
                CalleeKey::Import(*program, *at & FUNCTION_OFFSET)
            }
            Callee::Native { hash, .. } => CalleeKey::Native(*hash),
            Callee::Builtin { ty, method, .. } => CalleeKey::Builtin(*ty, *method),
            Callee::Virtual { ty, slot, .. } => CalleeKey::Virtual(ty.clone(), *slot),
            Callee::Intrinsic { .. } => return None,
        })
    }
}

/// What `MoveNext` accesses and calls, used to verify that a branching `Dispose` carries only equivalent cleanup.
struct Cleanup<'a> {
    class: &'a Class,
    step_at: u32,
    current: u32,
    fields: BTreeSet<u32>,
    callees: BTreeSet<CalleeKey>,
    globals: BTreeSet<Var>,
}

impl<'a> Cleanup<'a> {
    fn of(class: &'a Class, step: &tree::Function, current: u32) -> Cleanup<'a> {
        let shown = kick::written(step);
        let fields = reached(step);
        let mut callees = BTreeSet::new();
        let mut globals = BTreeSet::new();
        tree::each_expr(&shown.body, &mut |top| {
            top.walk(&mut |e| {
                if let Expr::Call { callee, .. } = e {
                    callees.extend(CalleeKey::of(callee));
                }
            });
        });
        tree::each_simple(&shown.body, &mut |stmt| {
            for target in stmt.targets() {
                if matches!(target, Var::Global { .. }) {
                    globals.insert(*target);
                }
            }
            if let Stmt::Store { addr, .. }
            | Stmt::StoreBytes { addr, .. }
            | Stmt::ZeroBytes { addr, .. }
            | Stmt::StepI32 { addr, .. }
            | Stmt::StoreF32Slots { addr, .. } = stmt
            {
                addr.walk(&mut |e| {
                    if let Expr::AddrOf {
                        var: var @ Var::Global { .. },
                        ..
                    } = e
                    {
                        globals.insert(*var);
                    }
                });
            }
        });
        Cleanup {
            class,
            step_at: step.head.at,
            current,
            fields,
            callees,
            globals,
        }
    }
}

/// Maximum nesting depth of `<>m__Finally` helper calls admitted from `Dispose`.
const DISPOSE_DEPTH: usize = 4;

/// The byte offset into `p0` (`this`) that `addr + offset` addresses, if `addr` is `p0` with constant byte offsets.
fn param0_offset(addr: &Expr, offset: u32) -> Option<u32> {
    match unwide(addr) {
        Expr::Var(Var::Param(0)) => Some(offset),
        Expr::ByteOffset {
            addr: inner,
            offset: by,
        } => {
            let by = u32::try_from(constant(by)?.bits).ok()?;
            param0_offset(inner, by.checked_add(offset)?)
        }
        _ => None,
    }
}

/// Whether `addr` takes the address of any global variable not in `allowed`.
fn writes_unknown_global(addr: &Expr, allowed: &BTreeSet<Var>) -> bool {
    let mut bad = false;
    addr.walk(&mut |e| {
        if let Expr::AddrOf {
            var: var @ Var::Global { .. },
            ..
        } = e
        {
            bad |= !allowed.contains(var);
        }
    });
    bad
}

/// Whether `body` holds any `try` with a `catch` handler (which `desugar` drops).
fn has_catch(body: &[tree::Stmt]) -> bool {
    let mut found = false;
    tree::each_sugar(body, &mut |sugar| {
        if let Sugar::Try { catches, .. } = sugar {
            found |= !catches.is_empty();
        }
    });
    found
}

/// Whether a desugared body contains any backward `goto` (which could form a loop).
fn has_backward_goto(body: &[tree::Stmt]) -> bool {
    let mut labels: BTreeMap<tree::Label, usize> = BTreeMap::new();
    let mut gotos: Vec<(usize, tree::Label)> = Vec::new();
    let mut pos = 0usize;
    let mut walk: Vec<(&[tree::Stmt], usize)> = vec![(body, 0)];
    while let Some((list, idx)) = walk.last_mut() {
        if *idx >= list.len() {
            walk.pop();
            continue;
        }
        let stmt = &list[*idx];
        *idx += 1;
        pos += 1;
        match stmt {
            tree::Stmt::Label(label) => {
                labels.insert(*label, pos);
            }
            tree::Stmt::Goto(label) => gotos.push((pos, *label)),
            tree::Stmt::If { then, els, .. } => {
                walk.push((els, 0));
                walk.push((then, 0));
            }
            tree::Stmt::Switch { cases, .. } => {
                for case in cases.iter().rev() {
                    walk.push((&case.body, 0));
                }
            }
            _ => {}
        }
    }
    gotos
        .into_iter()
        .any(|(at, label)| labels.get(&label).is_none_or(|target| *target <= at))
}

/// Whether `method` is a compiler-emitted `Dispose` state-switch / conditional-finally dispatcher
/// (when `require_state` is true) or a `<>m__Finally` helper called by one, whose cleanup is already
/// carried by `MoveNext`.
fn verify_cleanup(
    method: &Method,
    cleanup: &Cleanup<'_>,
    require_state: bool,
    depth: usize,
    helpers: &mut BTreeSet<u32>,
) -> bool {
    let head = &method.function.head;
    if method.is_static
        || head.params != 1
        || head.returns != Returns::Void
        || head.incomplete.is_some()
        || has_catch(&method.function.body)
    {
        return false;
    }
    let flat = tree::desugar(method.function.body.clone());
    if has_backward_goto(&flat) {
        return false;
    }
    let no_zeros = BTreeSet::new();
    let mut touches_state = false;
    let mut called_helpers: BTreeSet<u32> = BTreeSet::new();

    let check_expr = |top: &Expr,
                      touches_state: &mut bool,
                      called_helpers: &mut BTreeSet<u32>,
                      fair: &mut usize|
     -> bool {
        let mut ok = true;
        top.walk(&mut |e| match e {
            Expr::NewObject(_) | Expr::NewArray { .. } => ok = false,
            Expr::Load { addr, offset, .. } => {
                if let Some(at) = param0_offset(addr, *offset) {
                    if at == yields::STATE {
                        *touches_state = true;
                        *fair += 1;
                    } else if at >= cleanup.current && cleanup.fields.contains(&at) {
                        *fair += 1;
                    } else {
                        ok = false;
                    }
                }
            }
            Expr::LoadBytes { addr, offset, .. } => {
                if let Some(at) = param0_offset(addr, *offset) {
                    if at >= cleanup.current && cleanup.fields.contains(&at) {
                        *fair += 1;
                    } else {
                        ok = false;
                    }
                }
            }
            Expr::Call { callee, args, .. } => {
                // Direct call to a `<>m__Finally` helper on the same enumerator class.
                match (callee, args.as_slice()) {
                    (Callee::Local { at, .. }, [only])
                        if *at != cleanup.step_at
                            && *at != head.at
                            && *unwide(only) == Expr::Var(Var::Param(0))
                            && cleanup
                                .class
                                .methods
                                .iter()
                                .any(|m| m.function.head.at == *at) =>
                    {
                        called_helpers.insert(*at);
                        *fair += 1;
                        return;
                    }
                    _ => {}
                }
                if CalleeKey::of(callee).is_some_and(|key| !cleanup.callees.contains(&key)) {
                    ok = false;
                    return;
                }
                for arg in args {
                    if param0_offset(arg, 0)
                        .is_some_and(|at| at >= cleanup.current && cleanup.fields.contains(&at))
                    {
                        *fair += 1;
                    }
                }
            }
            _ => {}
        });
        ok
    };

    let count_p0 = |top: &Expr| -> usize {
        let mut n = 0usize;
        top.walk(&mut |e| {
            n += usize::from(matches!(
                e,
                Expr::Var(Var::Param(0))
                    | Expr::AddrOf {
                        var: Var::Param(0),
                        ..
                    }
            ));
        });
        n
    };

    let check_simple =
        |stmt: &Stmt, touches_state: &mut bool, called_helpers: &mut BTreeSet<u32>| -> bool {
            if stmt.targets().contains(&Var::Param(0)) {
                return false;
            }
            for target in stmt.targets() {
                if matches!(target, Var::Global { .. }) && !cleanup.globals.contains(target) {
                    return false;
                }
            }
            let mut named = 0usize;
            let mut fair = 0usize;
            let mut ok = true;
            stmt.each_expr(&mut |top| {
                named += count_p0(top);
                ok &= check_expr(top, touches_state, called_helpers, &mut fair);
            });
            if !ok {
                return false;
            }
            match stmt {
                Stmt::Store {
                    addr,
                    offset,
                    value,
                    ..
                } => {
                    if let Some(at) = param0_offset(addr, *offset) {
                        if at == yields::STATE && constant(value).is_some() {
                            *touches_state = true;
                            fair += 1;
                        } else if at >= cleanup.current
                            && (constant(value).is_some() || kick::blank(value, &no_zeros))
                        {
                            fair += 1;
                        } else {
                            return false;
                        }
                    } else if writes_unknown_global(addr, &cleanup.globals) {
                        return false;
                    }
                }
                Stmt::StoreBytes {
                    addr,
                    offset,
                    value,
                    ..
                } => {
                    if let Some(at) = param0_offset(addr, *offset) {
                        if at >= cleanup.current && kick::blank(value, &no_zeros) {
                            fair += 1;
                        } else {
                            return false;
                        }
                    } else if writes_unknown_global(addr, &cleanup.globals) {
                        return false;
                    }
                }
                Stmt::ZeroBytes { addr, .. } => {
                    if let Some(at) = param0_offset(addr, 0) {
                        if at >= cleanup.current {
                            fair += 1;
                        } else {
                            return false;
                        }
                    } else if writes_unknown_global(addr, &cleanup.globals) {
                        return false;
                    }
                }
                Stmt::StepI32 { addr, .. } | Stmt::StoreF32Slots { addr, .. }
                    if writes_unknown_global(addr, &cleanup.globals) =>
                {
                    return false;
                }
                _ => {}
            }
            named == fair
        };

    let mut work: Vec<&[tree::Stmt]> = vec![&flat];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                tree::Stmt::Simple(simple) => {
                    if !check_simple(simple, &mut touches_state, &mut called_helpers) {
                        return false;
                    }
                }
                tree::Stmt::If { cond, then, els } => {
                    let mut fair = 0usize;
                    if !check_expr(cond, &mut touches_state, &mut called_helpers, &mut fair)
                        || count_p0(cond) != fair
                    {
                        return false;
                    }
                    work.push(then);
                    work.push(els);
                }
                tree::Stmt::Switch { value, cases } => {
                    let mut fair = 0usize;
                    if !check_expr(value, &mut touches_state, &mut called_helpers, &mut fair)
                        || count_p0(value) != fair
                    {
                        return false;
                    }
                    for case in cases {
                        work.push(&case.body);
                    }
                }
                tree::Stmt::Return(None)
                | tree::Stmt::Break
                | tree::Stmt::Goto(_)
                | tree::Stmt::Label(_)
                | tree::Stmt::Unreachable => {}
                _ => return false,
            }
        }
    }

    if require_state && !touches_state {
        return false;
    }

    for target_at in called_helpers {
        if helpers.contains(&target_at) {
            continue;
        }
        if depth == 0 {
            return false;
        }
        let Some(target) = cleanup
            .class
            .methods
            .iter()
            .find(|m| m.function.head.at == target_at)
        else {
            return false;
        };
        if !verify_cleanup(target, cleanup, false, depth - 1, helpers) {
            return false;
        }
        helpers.insert(target_at);
    }
    true
}

/// What the object one function makes holds: its type, and each field it stores, by offset; `None` where the function does more than make it, store into it and return it.
fn made(f: &tree::Function, ctors: &Ctors) -> Option<(TypeKey, Fields)> {
    let flat = straight(&f.body)?;
    let (first, rest) = flat.split_first()?;
    let tree::Stmt::Simple(Stmt::Assign {
        target,
        value: Expr::NewObject(ty),
    }) = first
    else {
        return None;
    };
    let (last, stores) = rest.split_last()?;
    if *last != tree::Stmt::Return(Some(Expr::Var(*target))) {
        return None;
    }
    let mut held = BTreeMap::new();
    for stmt in stores {
        if let Some(stored) = constructed(stmt, *target, ctors, &|arg| match unwide(arg) {
            Expr::Var(Var::Param(k)) => Some(Held::Param(*k, 8)),
            other => Some(Held::Const(constant(other)?.bits)),
        }) {
            for (offset, value) in stored? {
                if held.insert(offset, value).is_some() {
                    return None;
                }
            }
            continue;
        }
        // A parameter of several cells is stored whole, by as many bytes.
        let (var, offset, value, bytes) = match stmt {
            tree::Stmt::Simple(Stmt::Store {
                kind,
                addr: Expr::Var(var),
                offset,
                value,
            }) => (var, offset, value, kind.bytes()),
            tree::Stmt::Simple(Stmt::StoreBytes {
                addr: Expr::Var(var),
                offset,
                value,
                bytes,
            }) => (var, offset, value, *bytes),
            _ => return None,
        };
        let value = match unwide(value) {
            _ if var != target => return None,
            Expr::Var(Var::Param(k)) => Held::Param(*k, bytes),
            other => Held::Const(constant(other)?.bits),
        };
        if held.insert(*offset, (value, bytes)).is_some() {
            return None;
        }
    }
    Some((TypeKey::of(ty)?, held))
}

/// What each constructor of the enumerator stores into the object, by its offset: each field, as what of its arguments, by place, or what constant it holds, and the store's width.
type Ctors = BTreeMap<u32, Vec<(u32, Ctored, u32)>>;

/// What a constructor stores into a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ctored {
    Arg(usize),
    Const(u64),
}

/// The constructors of `class`: each a method of the role whose body only stores its arguments or constants into the object.
fn ctors_of(class: &Class) -> Ctors {
    let mut found = Ctors::new();
    for method in &class.methods {
        if method.role != crate::gta6::script::class::Role::Constructor {
            continue;
        }
        let Some(flat) = straight(&method.function.body) else {
            continue;
        };
        let mut stores = Vec::new();
        let fits = flat.iter().all(|stmt| match stmt {
            tree::Stmt::Simple(Stmt::Store {
                kind,
                addr: Expr::Var(Var::Param(0)),
                offset,
                value,
            }) => {
                let held = match unwide(value) {
                    Expr::Var(Var::Param(k)) if *k > 0 => Ctored::Arg(*k as usize),
                    other => match constant(other) {
                        Some(c) => Ctored::Const(c.bits),
                        None => return false,
                    },
                };
                stores.push((*offset, held, kind.bytes()));
                true
            }
            tree::Stmt::Return(None) => true,
            _ => false,
        });
        if fits {
            found.insert(method.function.head.at, stores);
        }
    }
    found
}

/// What a statement that runs a constructor of `ctors` on `target` stores, each argument read as `arg` reads it; `None` where it is no such call, `Some(None)` where an argument reads as nothing.
#[allow(clippy::type_complexity)]
fn constructed(
    stmt: &tree::Stmt,
    target: Var,
    ctors: &Ctors,
    arg: &dyn Fn(&Expr) -> Option<Held>,
) -> Option<Option<Vec<(u32, (Held, u32))>>> {
    let tree::Stmt::Simple(Stmt::Eval(Expr::Call {
        callee: Callee::Local { at, .. },
        args,
        ..
    })) = stmt
    else {
        return None;
    };
    let stores = ctors.get(at)?;
    if args.first().map(unwide) != Some(&Expr::Var(target)) {
        return Some(None);
    }
    let mut out = Vec::new();
    for (offset, held, bytes) in stores {
        let value = match held {
            Ctored::Arg(k) => match arg(args.get(*k)?) {
                Some(Held::Param(j, wide)) => Held::Param(j, wide.min(*bytes)),
                Some(other) => other,
                None => return Some(None),
            },
            Ctored::Const(c) => Held::Const(*c),
        };
        out.push((*offset, (value, *bytes)));
    }
    Some(Some(out))
}

/// One way through a `GetEnumerator`: each field of the object it hands on, as what it holds; `None` where the way does more than a `GetEnumerator` does.
fn handed_along(
    path: &[&tree::Stmt],
    from: &BTreeMap<u32, (Held, u32)>,
    ty: TypeKey,
    ctors: &Ctors,
) -> Option<BTreeMap<u32, (Held, u32)>> {
    // The receiver, with what the maker stored in it; the object handed on, the receiver or one made here.
    let mut receiver = from.clone();
    let mut made: BTreeMap<u32, (Held, u32)> = BTreeMap::new();
    let mut object: Option<(Var, bool)> = None;
    for stmt in path {
        if let Some((target, false)) = object {
            let read = |arg: &Expr| match unwide(arg) {
                Expr::Load { addr, offset, .. } if **addr == Expr::Var(Var::Param(0)) => {
                    receiver.get(offset).map(|(held, _)| *held)
                }
                other => constant(other).map(|c| Held::Const(c.bits)),
            };
            if let Some(stored) = constructed(stmt, target, ctors, &read) {
                made.extend(stored?);
                continue;
            }
        }
        match stmt {
            tree::Stmt::Simple(Stmt::Assign { target, value }) => match unwide(value) {
                Expr::Var(Var::Param(0)) => object = Some((*target, true)),
                Expr::NewObject(of) if TypeKey::of(of) == Some(ty) => {
                    made.clear();
                    object = Some((*target, false));
                }
                _ => return None,
            },
            tree::Stmt::Simple(
                stored @ (Stmt::Store {
                    addr: Expr::Var(var),
                    offset,
                    value,
                    ..
                }
                | Stmt::StoreBytes {
                    addr: Expr::Var(var),
                    offset,
                    value,
                    ..
                }),
            ) => {
                let wrote = match stored {
                    Stmt::Store { kind, .. } => kind.bytes(),
                    Stmt::StoreBytes { bytes, .. } => *bytes,
                    _ => return None,
                };
                let held = match unwide(value) {
                    Expr::Load {
                        addr, offset: at, ..
                    }
                    | Expr::LoadBytes {
                        addr, offset: at, ..
                    } if **addr == Expr::Var(Var::Param(0)) => {
                        let read = match unwide(value) {
                            Expr::Load { ty, .. } => ty.bytes(),
                            Expr::LoadBytes { bytes, .. } => *bytes,
                            _ => return None,
                        };
                        let (held, bytes) = *receiver.get(at)?;
                        // A copy keeps no more than its load and its store read and write.
                        let keeps = read >= bytes && wrote >= bytes;
                        keeps.then_some((held, bytes))?
                    }
                    other => (Held::Const(constant(other)?.bits), wrote),
                };
                let into = match (object, var) {
                    (_, Var::Param(0)) => &mut receiver,
                    (Some((target, true)), var) if var == &target => &mut receiver,
                    (Some((target, false)), var) if var == &target => &mut made,
                    _ => return None,
                };
                into.insert(*offset, held);
            }
            tree::Stmt::Return(Some(Expr::Var(var))) => {
                let (target, itself) = object?;
                let fields = match itself {
                    true => receiver,
                    false => made,
                };
                return (target == *var).then_some(fields);
            }
            _ => return None,
        }
    }
    None
}

/// Every way through a body of tests and simple statements, each as its statements; `None` past [`PATHS`] or where it holds a loop.
fn paths(body: &[tree::Stmt]) -> Option<Vec<Vec<&tree::Stmt>>> {
    let mut done: Vec<Vec<&tree::Stmt>> = vec![Vec::new()];
    for stmt in body {
        match stmt {
            tree::Stmt::If { cond, then, els } => {
                let mut quiet = true;
                cond.walk(&mut |e| quiet &= !matches!(e, Expr::Call { .. }));
                if !quiet {
                    return None;
                }
                let (then, els) = (paths(then)?, paths(els)?);
                let mut more = Vec::new();
                for way in &done {
                    for arm in then.iter().chain(&els) {
                        let mut next = way.clone();
                        next.extend(arm.iter().copied());
                        more.push(next);
                    }
                }
                if more.len() > PATHS {
                    return None;
                }
                done = more;
            }
            tree::Stmt::Simple(_) | tree::Stmt::Return(_) => {
                for way in &mut done {
                    way.push(stmt);
                }
            }
            _ => return None,
        }
    }
    Some(done)
}

/// What a `GetEnumerator` hands on, where every way through it agrees on each field `read` names and the state is that of a first call: the fields, by offset.
fn handed_on(
    f: &tree::Function,
    from: &BTreeMap<u32, (Held, u32)>,
    (ty, ctors): (TypeKey, &Ctors),
    read: &BTreeSet<u32>,
) -> Option<BTreeMap<u32, (Held, u32)>> {
    let flat = tree::desugar(f.body.clone());
    let ways = paths(&flat)?;
    let mut agreed: Option<BTreeMap<u32, (Held, u32)>> = None;
    for way in ways {
        let fields = handed_along(&way, from, ty, ctors)?;
        if fields.get(&yields::STATE).map(|(held, _)| *held) != Some(Held::Const(0)) {
            return None;
        }
        let seen: BTreeMap<u32, (Held, u32)> = (fields.into_iter())
            .filter(|(at, _)| read.contains(at))
            .collect();
        match &agreed {
            Some(other) if *other != seen => return None,
            Some(_) => {}
            None => agreed = Some(seen),
        }
    }
    agreed
}

/// The fields the code the source wrote of `f` reaches through its receiver, by offset.
fn reached(f: &tree::Function) -> BTreeSet<u32> {
    let mut found = BTreeSet::new();
    let shown = kick::written(f);
    tree::each_expr(&shown.body, &mut |top| {
        top.walk(&mut |e| match e {
            Expr::Load { addr, offset, .. } | Expr::LoadBytes { addr, offset, .. }
                if **addr == Expr::Var(Var::Param(0)) =>
            {
                found.insert(*offset);
            }
            Expr::ByteOffset { addr, offset } if **addr == Expr::Var(Var::Param(0)) => {
                if let Some(by) = constant(offset).and_then(|c| u32::try_from(c.bits).ok()) {
                    found.insert(by);
                }
            }
            _ => {}
        })
    });
    tree::each_simple(&shown.body, &mut |stmt| {
        if let Stmt::Store { addr, offset, .. }
        | Stmt::StoreBytes { addr, offset, .. }
        | Stmt::StepI32 { addr, offset, .. } = stmt
        {
            if *addr == Expr::Var(Var::Param(0)) {
                found.insert(*offset);
            }
        }
    });
    found
}

/// The field each yield of a body keeps its value in, where they agree.
fn current_of(body: &[tree::Stmt]) -> Option<u32> {
    let mut at: Option<u32> = None;
    let mut agree = true;
    tree::each_sugar(body, &mut |sugar| {
        if let Sugar::Yield { value, .. } = sugar {
            if let [Stmt::Store { offset, .. } | Stmt::StoreBytes { offset, .. }] = value.as_slice()
            {
                agree &= *at.get_or_insert(*offset) == *offset;
            }
        }
    });
    at.filter(|_| agree)
}

/// Writes the iterator whose enumerator is of class `key` as the method that makes the enumerator, where that is proved.
fn one(unit: &mut Unit, key: TypeKey, cx: &Context<'_>) -> Result<Vec<Written>, Kept> {
    let program = unit.program;
    let Some(class) = class_of(unit, key) else {
        return Ok(Vec::new());
    };
    let steps: Vec<&Method> = (class.methods.iter())
        .filter(|method| iterates(&method.function.body))
        .collect();
    let [step] = steps.as_slice() else {
        return Ok(Vec::new());
    };
    let step = (*step).clone();
    // The body reads the object's fields as fields of the class: what is hoisted reads them bare.
    let mut bare = step.function.clone();
    kick::unfielded(&mut bare.body, &BTreeSet::from([key]));
    // An enumerator alone yields its first value with no yield of none; one that yields none is an empty enumerable.
    let current = current_of(&bare.body)
        .or_else(|| {
            class
                .fields
                .iter()
                .map(|field| field.offset)
                .find(|at| *at > yields::STATE)
        })
        .ok_or(Kept::Field)?;
    let bytes = (class.fields.iter())
        .find(|field| field.offset == current && !field.is_static)
        .map_or(8, |field| field.bytes);
    let mut layout = Layout {
        current,
        bytes,
        thread: None,
    };
    let others: Vec<&Method> = (class.methods.iter())
        .filter(|method| method.function.head.at != step.function.head.at)
        .collect();
    // A constructor that only stores its arguments and constants into the object is the compiler's.
    let ctors = ctors_of(class);
    let others: Vec<&Method> = (others.into_iter())
        .filter(|method| !ctors.contains_key(&method.function.head.at))
        .collect();
    let getters: Vec<&Method> = others
        .iter()
        .copied()
        .filter(|method| is_getter(method))
        .collect();
    let enumerable = !getters.is_empty();
    let cleanup = Cleanup::of(class, &bare, current);
    let mut disposes: BTreeSet<u32> = BTreeSet::new();
    let mut finally_helpers: BTreeSet<u32> = BTreeSet::new();
    for method in &others {
        if !is_getter(method)
            && !compilers(method, &layout)
            && verify_cleanup(method, &cleanup, true, DISPOSE_DEPTH, &mut finally_helpers)
        {
            disposes.insert(method.function.head.at);
        }
    }
    if let Some(other) = others.iter().find(|method| {
        let at = method.function.head.at;
        !is_getter(method)
            && !compilers(method, &layout)
            && !disposes.contains(&at)
            && !finally_helpers.contains(&at)
    }) {
        return Err(Kept::Method(other.function.head.at));
    }
    let fields = class.fields.clone();
    let own: BTreeSet<u32> = class.methods.iter().map(|m| m.function.head.at).collect();

    // The one function that makes the object, and nothing else making one.
    let mut makers: Vec<(u32, Fields)> = Vec::new();
    let mut elsewhere = false;
    for method in every(unit) {
        let f = &method.function;
        if own.contains(&f.head.at) {
            continue;
        }
        let mut news = 0usize;
        tree::each_expr(&f.body, &mut |top| {
            top.walk(&mut |e| {
                news +=
                    usize::from(matches!(e, Expr::NewObject(ty) if TypeKey::of(ty) == Some(key)));
            })
        });
        if news == 0 {
            continue;
        }
        match made(f, &ctors) {
            Some((ty, held)) if ty == key && news == 1 => makers.push((f.head.at, held)),
            _ => elsewhere = true,
        }
    }
    // ⚠ A method that makes the object as another does is the other compiled in its place, as an
    // interface's method may be: each is the iterator method, and each is written with the body.
    let Some((_, stored)) = makers.first().cloned() else {
        return Err(match elsewhere {
            true => Kept::MadeInLine,
            false => Kept::MadeNowhere,
        });
    };
    if elsewhere || makers.iter().any(|(_, other)| *other != stored) {
        return Err(Kept::Made);
    }
    let methods: Vec<Method> = (makers.iter())
        .map(|(at, _)| {
            (every(unit).into_iter())
                .find(|m| m.function.head.at == *at)
                .cloned()
                .ok_or(Kept::Made)
        })
        .collect::<Result<_, Kept>>()?;
    let maker_method = methods.first().cloned().ok_or(Kept::Made)?;
    let alike = methods.iter().all(|m| {
        m.is_static == maker_method.is_static
            && m.function.head.params == maker_method.function.head.params
    });
    if !alike {
        return Err(Kept::Made);
    }

    // What each field `MoveNext` reads holds when it first runs.
    let read = reached(&bare);
    let holds: BTreeMap<u32, (Held, u32)> = match enumerable {
        true => {
            let mut agreed: Option<BTreeMap<u32, (Held, u32)>> = None;
            for getter in &getters {
                let handed = handed_on(&getter.function, &stored, (key, &ctors), &read)
                    .ok_or(Kept::Handed)?;
                match &agreed {
                    Some(other) if *other != handed => return Err(Kept::Handed),
                    _ => agreed = Some(handed),
                }
            }
            // The thread a fresh enumerable was made on is the field the maker stores and `MoveNext` never reads.
            layout.thread = (stored.keys().copied()).find(|at| {
                *at > current
                    && !read.contains(at)
                    && matches!(stored.get(at), Some((Held::Const(0), _)))
            });
            agreed.ok_or(Kept::Handed)?
        }
        false => {
            if stored.get(&yields::STATE).map(|(held, _)| *held) != Some(Held::Const(0)) {
                return Err(Kept::Made);
            }
            (stored.iter())
                .filter(|(at, _)| read.contains(at))
                .map(|(at, held)| (*at, *held))
                .collect()
        }
    };

    // The receiver and the parameters, each a field; every other field a local the body sets first.
    let head = &maker_method.function.head;
    let receiver = !maker_method.is_static && head.params > 0;
    let mut params: Vec<Option<u32>> = vec![None; head.params as usize];
    let mut widths: BTreeMap<u32, u32> = BTreeMap::new();
    for (at, (held, _)) in &holds {
        let field = fields
            .iter()
            .find(|field| field.offset == *at && !field.is_static);
        let bytes = field.map_or(0, |field| field.bytes);
        let k = match held {
            Held::Param(k, wide) if *wide >= bytes => *k,
            Held::Const(0) => continue,
            _ => return Err(Kept::Field),
        };
        let place = params.get_mut(k as usize).ok_or(Kept::Field)?;
        if place.replace(*at).is_some() {
            return Err(Kept::Field);
        }
        widths.insert(*at, bytes);
    }
    // The receiver is never assigned.
    if let Some(Some(this)) = params.first().filter(|_| receiver) {
        let mut assigned = false;
        tree::each_simple(&bare.body, &mut |stmt| {
            assigned |= matches!(stmt, Stmt::Store { addr: Expr::Var(Var::Param(0)), offset, .. } if offset == this);
        });
        if assigned {
            return Err(Kept::Field);
        }
    }
    let declared: Vec<Field> = (fields.iter())
        .filter(|field| field.offset >= current && Some(field.offset) != layout.thread)
        .cloned()
        .collect();
    let mut hoisted = hoist::hoisted_at(
        &bare,
        Machine::Param,
        &declared,
        &params,
        &widths,
        current,
        hoist::Filled::of(cx),
    )
    .ok_or(Kept::Hoisted)?;
    hoisted.zero_unset();

    // Nothing else may name the class: its type, or a method of it.
    // ⚠ A method of it reached through a slot from outside is reached by no name: only code that
    // knows the type calls one by its own, and that code names the type, which the programs showed.
    let alone = print::unimported(program, cx.project);
    let outside = !alone && !cx.project.outside.asyncs.iterator_unseen(key);
    let mut named: BTreeMap<u32, u32> = BTreeMap::new();
    // ⚠ What the makers name goes with their bodies.
    let makers_at: BTreeSet<u32> = makers.iter().map(|(at, _)| *at).collect();
    for method in every(unit) {
        let at = method.function.head.at;
        if !own.contains(&at) && !makers_at.contains(&at) {
            kick::names_in(&kick::written(&method.function).body, program, &mut named);
        }
    }
    // ⚠ A head is written with the kinds the project proves of its function: one that hands back
    // or takes the enumerator names the class, which only the makers' heads do not, as they are written otherwise.
    let headed = (every(unit).into_iter())
        .map(|method| method.function.head.at)
        .filter(|at| !own.contains(at) && !makers_at.contains(at))
        .any(|at| {
            let mut found = BTreeSet::new();
            if let Some(signature) = cx.project.signatures.get(&FunctionKey::new(program, at)) {
                print::kind_types(&signature.result, &mut found);
                for param in &signature.params {
                    print::kind_types(&param.kind, &mut found);
                }
            }
            found.contains(&key)
        });
    let called = headed || own.iter().any(|at| named.contains_key(at));
    if outside {
        return Err(Kept::Seen);
    }
    if called {
        return Err(Kept::Named);
    }

    // Each method that makes the object takes the body, under its own head; the class goes where no text left names its type.
    let mut made: Vec<Written> = Vec::new();
    let mut was: BTreeMap<u32, tree::Function> = BTreeMap::new();
    for method in &methods {
        let head = &method.function.head;
        let mut whole = hoisted.whole.clone();
        let mut written_head = whole.head.clone();
        written_head.name = head.name.clone();
        written_head.at = head.at;
        written_head.returns = head.returns;
        written_head.params = head.params;
        written_head
            .vars
            .retain(|var, _| !matches!(var, Var::Param(_)));
        for (var, info) in &head.vars {
            if matches!(var, Var::Param(_)) {
                written_head.vars.insert(*var, info.clone());
            }
        }
        whole.head = written_head;
        made.push(Written::iterated(
            step.function.clone(),
            whole,
            hoisted.clone(),
        ));
    }
    for list in super::calls::methods_mut(unit) {
        for method in list.iter_mut() {
            let at = method.function.head.at;
            if let Some(w) = made.iter().find(|w| w.whole.head.at == at) {
                was.insert(at, std::mem::replace(&mut method.function, w.whole.clone()));
            }
        }
    }
    if named_types(unit, &BTreeSet::from([key])).contains(&key) {
        for list in super::calls::methods_mut(unit) {
            for method in list.iter_mut() {
                if let Some(old) = was.get(&method.function.head.at) {
                    method.function = old.clone();
                }
            }
        }
        return Err(Kept::Named);
    }
    remove_class(unit, key);
    tracing::debug!(
        program,
        class = %format!("{:016X}", key.0),
        methods = made.len(),
        "an iterator is written as its method"
    );
    Ok(made)
}

/// Takes the class `key` out of `unit`, wherever it is nested.
fn remove_class(unit: &mut Unit, key: TypeKey) {
    unit.classes.retain(|class| class.key != key);
    let mut open: Vec<&mut Class> = unit.classes.iter_mut().collect();
    while let Some(class) = open.pop() {
        class.nested.retain(|nested| nested.key != key);
        open.extend(class.nested.iter_mut());
    }
}

#[cfg(test)]
#[path = "async_await_iterated_tests.rs"]
mod tests;

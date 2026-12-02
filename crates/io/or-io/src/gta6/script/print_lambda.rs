//! Lambdas written where they are bound: which bodies a function binds in place, and the writer
//! of one function that writes them there; the closure classes written nowhere once every lambda
//! of theirs is; and the method group a delegate of no lambda reads as.

#[path = "print_lambda_jumps.rs"]
mod jumps;
#[path = "print_lambda_through.rs"]
mod through;
#[path = "print_lambda_widths.rs"]
mod widths;
use widths::Shape;

use super::*;
use crate::gta6::script::class::{Class, ClassKind, Field, Unit};
use crate::gta6::script::ir::VarInfo;

/// The lambdas of a program whose bodies are written where they are bound, each by its offset.
pub(crate) type Lambdas<'a> = BTreeMap<u32, &'a tree::Function>;

/// The most rounds [`Hidden::of`] takes to settle which classes it hides; past them it hides none.
const ROUNDS: usize = 8;
/// The deepest chain of nested closure objects [`read_in_place`] follows.
const CHAIN_DEPTH: usize = 8;
/// The most arrays one kind is read through for the type it names.
const NESTING: usize = 64;
/// The most statements of a lambda's block that is written at each of the places it is bound.
// ⚠ Each place is a copy of the helper the compiler wrote out where it was called: its lambda
// written there reads as the rest of the copy does, and past this the class keeps one body.
const COPIED: usize = 16;

/// Writes one function as [`method`] does, the body of each lambda of `lambdas` it binds written where it binds it.
pub(crate) fn method_in(
    out: &mut String,
    method: &Method,
    class: Option<(TypeKey, &str)>,
    depth: usize,
    cx: &Context<'_>,
    lambdas: &Lambdas<'_>,
) {
    method_in_as(out, method, class, None, depth, cx, lambdas);
}

fn method_in_as(
    out: &mut String,
    method: &Method,
    class: Option<(TypeKey, &str)>,
    explicit_iface: Option<TypeKey>,
    depth: usize,
    cx: &Context<'_>,
    lambdas: &Lambdas<'_>,
) {
    let mut writer = Writer::in_context(out, cx, &method.function.head);
    writer.depth = depth;
    writer.explicit_iface = explicit_iface;
    // ⚠ A lambda's own body binds in place what it binds wherever it is written: as a member
    // here, or where it is bound, by the writer of its binder.
    writer.sited = bound_in_place(&method.function, lambdas, cx);
    writer.lambdas = Some(lambdas);
    writer.as_member(method, class);
}

/// Writes one function as [`method_in`] does, as `hidden` writes it where it makes an object of a class written nowhere.
pub(crate) fn method_hiding(
    out: &mut String,
    method: &Method,
    class: Option<(TypeKey, &str)>,
    depth: usize,
    cx: &Context<'_>,
    lambdas: &Lambdas<'_>,
    hidden: &Hidden,
) {
    method_hiding_as(out, method, class, None, depth, cx, lambdas, hidden);
}

/// [`method_hiding`], optionally written as an explicit interface implementation of `explicit_iface`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn method_hiding_as(
    out: &mut String,
    method: &Method,
    class: Option<(TypeKey, &str)>,
    explicit_iface: Option<TypeKey>,
    depth: usize,
    cx: &Context<'_>,
    lambdas: &Lambdas<'_>,
    hidden: &Hidden,
) {
    let Some((written, sited)) = hidden.binders.get(&method.function.head.at) else {
        return method_in_as(out, method, class, explicit_iface, depth, cx, lambdas);
    };
    // The lambdas of a hidden class read what their object held as the variables it was given.
    let mut bodies: Lambdas<'_> = lambdas
        .iter()
        .map(|(at, body)| (*at, hidden.bodies.get(at).unwrap_or(*body)))
        .collect();
    // A lambda its binder's object kept out of place is written in place once the object is gone.
    for (at, body) in &hidden.bodies {
        bodies.entry(*at).or_insert(body);
    }
    // One bound at several places reads at each what that binder gave its object.
    let at = method.function.head.at;
    for ((binder, lambda), body) in &hidden.copies {
        if *binder == at {
            bodies.insert(*lambda, body);
        }
    }
    let mut writer = Writer::in_context(out, cx, &written.function.head);
    writer.depth = depth;
    writer.explicit_iface = explicit_iface;
    // ⚠ What the original binds in place: the object a body was bound to is gone from `written`.
    writer.sited = sited.clone();
    writer.lambdas = Some(&bodies);
    writer.as_member(written, class);
}

/// The closure classes of a unit written nowhere, with what is written in their place.
#[derive(Debug, Default)]
pub(crate) struct Hidden {
    classes: BTreeSet<TypeKey>,
    /// Each function that makes an object of one of them, by offset, as it is written, with the lambdas the original binds in place.
    binders: BTreeMap<u32, (Method, BTreeSet<u32>)>,
    /// Each lambda of one of them, by offset, as it is written where it is bound.
    bodies: BTreeMap<u32, tree::Function>,
    /// Each lambda of one of them bound by several binders that read it apart, by the binder's offset and its own, as that binder writes it.
    copies: BTreeMap<(u32, u32), tree::Function>,
}

impl Hidden {
    /// Whether the class `key` is written nowhere.
    pub(crate) fn hides(&self, key: TypeKey) -> bool {
        self.classes.contains(&key)
    }

    /// Whether the function at `at` is written otherwise than its tree: it makes an object of a class written nowhere.
    #[cfg(test)]
    pub(crate) fn rewrites(&self, at: u32) -> bool {
        self.binders.contains_key(&at)
    }

    /// The closure classes of `unit` every lambda of which is written in place, by `lambdas` or where only its object's name kept it out, and that nothing written otherwise names, with their binders and bodies as they are then written.
    // ⚠ A closure captures a variable and not its value: the object's field is what both sides
    // read. A field reads as the variable it was given only where neither is written after the
    // object is given it; any other field is a variable of its own, which binder and lambdas
    // read and write as they did the field. Either holds only where the object reaches nothing
    // but the lambdas bound to it. Each part is proved on its own copy: the tree keeps the
    // object, and `lambdas` off writes it.
    pub(crate) fn of(unit: &Unit, lambdas: &Lambdas<'_>, cx: &Context<'_>) -> Hidden {
        let on = cx.options.level == Level::Source
            && true_csharp(&cx.options)
            && cx.options.on(Pass::Delegates)
            && cx.options.on(Pass::Lambdas)
            && cx.options.on(Pass::ClosureBodies);
        if !on || !cx.project.programs.contains_key(&unit.program) {
            return Hidden::default();
        }
        // ⚠ What another program names of this one it names through an import: in a program one
        // imports, a class stays where the project's references across programs name it or reach
        // a member of it.
        let imported = !unimported(unit.program, cx.project);
        // Every method of the unit, and whether it is written as a member of a class.
        let mut methods: Vec<(&Method, bool)> = unit.functions.iter().map(|m| (m, false)).collect();
        let mut indexed: BTreeSet<u32> = BTreeSet::new();
        let mut classes: Vec<&Class> = Vec::new();
        let mut open: Vec<&Class> = unit.classes.iter().collect();
        while let Some(class) = open.pop() {
            classes.push(class);
            for m in &class.methods {
                if !matches!(indexer_part(class, m, cx), IndexerPart::Not) {
                    indexed.insert(m.function.head.at);
                }
                methods.push((m, true));
            }
            open.extend(&class.nested);
        }
        if !classes.iter().any(|class| class.kind == ClassKind::Closure) {
            return Hidden::default();
        }
        let (extra, several) = renamed(unit.program, &methods, &classes, lambdas);
        let mut every: Lambdas<'_> = lambdas.iter().map(|(at, body)| (*at, *body)).collect();
        every.extend(extra.iter().map(|(at, body)| (*at, *body)));
        let mut keep: BTreeSet<TypeKey> = (classes.iter())
            .filter(|class| candidate(class, &every, cx.project))
            .filter(|class| !imported || unseen(class, unit.program, cx.project))
            .map(|class| class.key)
            .collect();
        if keep.is_empty() {
            return Hidden::default();
        }
        let owned: BTreeMap<TypeKey, BTreeSet<u32>> = (classes.iter())
            .filter(|class| keep.contains(&class.key))
            .map(|class| {
                let ats = class
                    .methods
                    .iter()
                    .filter(|m| m.role == Role::Lambda)
                    .map(|m| m.function.head.at);
                (class.key, ats.collect())
            })
            .collect();
        let ctors: BTreeMap<TypeKey, BTreeSet<u32>> = (classes.iter())
            .filter(|class| keep.contains(&class.key))
            .map(|class| (class.key, class_ctors(class)))
            .collect();
        let mut cctors: BTreeMap<TypeKey, BTreeSet<u32>> = BTreeMap::new();
        let mut singletons: BTreeMap<TypeKey, BTreeSet<Var>> = BTreeMap::new();
        for class in classes.iter().filter(|class| keep.contains(&class.key)) {
            let own_ctors = ctors.get(&class.key);
            let empty = BTreeSet::new();
            let own_ctors = own_ctors.unwrap_or(&empty);
            let mut cctor_ats = BTreeSet::new();
            let mut globals = BTreeSet::new();
            for m in &class.methods {
                if let Some(singleton) = trivial_cctor(m, class.key, own_ctors) {
                    cctor_ats.insert(m.function.head.at);
                    if let Some(var) = singleton {
                        globals.insert(var);
                    }
                }
            }
            cctors.insert(class.key, cctor_ats);
            if !globals.is_empty() {
                singletons.insert(class.key, globals);
            }
        }
        let plans: BTreeMap<TypeKey, Plan> = (classes.iter())
            .filter(|class| keep.contains(&class.key))
            .map(|class| (class.key, Plan::of(class, cx.names, cx.project)))
            .collect();
        let sites = Sites {
            lambdas,
            every: &every,
            extra: &extra,
        };
        let binders: Vec<Binder<'_>> = (methods.iter())
            .filter(|(method, _)| !indexed.contains(&method.function.head.at))
            .filter_map(|(method, member)| Binder::of(method, *member, &keep, &sites, cx))
            .collect();
        // ⚠ A lambda named at several places is written in place only where every place that
        // names it is a binder that binds it in place.
        let apart: BTreeSet<u32> = several.keys().copied().collect();
        // One `lambdas` holds is bound in place wherever it is named already.
        let short: BTreeSet<u32> = (several.iter())
            .filter(|(at, _)| !lambdas.contains_key(*at))
            .filter(|(at, times)| {
                let bound: u32 = binders.iter().filter_map(|b| b.extra.get(*at)).sum();
                **times != bound
            })
            .map(|(at, _)| *at)
            .collect();
        keep.retain(|key| owned.get(key).is_none_or(|ats| ats.is_disjoint(&short)));
        let found = Found {
            methods: &methods,
            classes: &classes,
            binders: &binders,
            owned: &owned,
            ctors: &ctors,
            cctors: &cctors,
            singletons: &singletons,
            plans: &plans,
            program: unit.program,
            imported,
            lambdas,
            apart: &apart,
            in_place: lambdas.keys().copied().collect(),
        };
        // Each round leaves out the classes some part of whose writing failed.
        for _ in 0..ROUNDS {
            if keep.is_empty() {
                break;
            }
            let (hidden, failed) = found.settle(&keep, cx);
            if failed.is_empty() {
                return hidden;
            }
            keep.retain(|key| !failed.contains(key));
        }
        Hidden::default()
    }
}

/// Whether the project holds `program` and no program of it imports `program`: what another program names of it, it names through an import.
pub(crate) fn unimported(program: u32, project: &Project) -> bool {
    let mut others = project.programs.iter().filter(|(of, _)| **of != program);
    let named = others.any(|(_, info)| info.imports.iter().any(|i| i.program == program));
    project.programs.contains_key(&program) && !named
}

/// Whether no other program names `class` or reaches a member of it, as the project's references across programs say.
fn unseen(class: &Class, program: u32, project: &Project) -> bool {
    let reached =
        |m: &Method| project.reached_from_outside(FunctionKey::new(program, m.function.head.at));
    !project.type_named_outside(class.key) && !class.methods.iter().any(reached)
}

/// Whether `method` is a parameterless instance constructor whose body does nothing.
fn trivial_ctor(method: &Method) -> bool {
    let f = &method.function;
    let empty = matches!(f.body.as_slice(), [] | [tree::Stmt::Return(None)]);
    method.role == Role::Constructor
        && !method.is_static
        && !method.is_async
        && f.head.incomplete.is_none()
        && f.head.params <= 1
        && f.head.returns == Returns::Void
        && empty
}

/// The offsets of `class`'s trivial empty instance constructors.
fn class_ctors(class: &Class) -> BTreeSet<u32> {
    class
        .methods
        .iter()
        .filter(|m| trivial_ctor(m))
        .map(|m| m.function.head.at)
        .collect()
}

/// Whether `method` is a static constructor of `class` whose body does nothing or only initializes
/// one global singleton to a fresh `new class()` (optionally calling a trivial constructor of
/// `class` on it). Returns `Some(singleton)` on match (`None` for an empty `.cctor`).
fn trivial_cctor(method: &Method, class: TypeKey, ctors: &BTreeSet<u32>) -> Option<Option<Var>> {
    let f = &method.function;
    if method.role != Role::StaticConstructor
        || !method.is_static
        || method.is_async
        || f.head.incomplete.is_some()
        || f.head.params != 0
        || f.head.returns != Returns::Void
    {
        return None;
    }
    let stmts = match f.body.split_last() {
        Some((tree::Stmt::Return(None), rest)) => rest,
        _ => f.body.as_slice(),
    };
    if stmts.is_empty() {
        return Some(None);
    }
    let mut flat: Vec<&Stmt> = Vec::new();
    for stmt in stmts {
        match stmt {
            tree::Stmt::Simple(s) => flat.push(s),
            tree::Stmt::Sugar(sugar) => match &**sugar {
                tree::Sugar::Group {
                    kind: tree::Group::Construct,
                    parts,
                } => flat.extend(parts.iter()),
                _ => return None,
            },
            _ => return None,
        }
    }
    singleton_init(&flat, class, ctors).map(Some)
}

/// The global singleton `stmts` initializes to `new class()` (with an optional trivial constructor call), where that is all `stmts` does.
fn singleton_init(stmts: &[&Stmt], class: TypeKey, ctors: &BTreeSet<u32>) -> Option<Var> {
    let is_new =
        |e: &Expr| matches!(underneath(e), Expr::NewObject(ty) if TypeKey::of(ty) == Some(class));
    match stmts {
        [Stmt::Assign {
            target: global @ Var::Global { .. },
            value,
        }] if is_new(value) => Some(*global),
        [Stmt::Assign {
            target: global @ Var::Global { .. },
            value,
        }, ctor]
            if is_new(value) && trivial_ctor_call_stmt(ctor, *global, ctors) =>
        {
            Some(*global)
        }
        [Stmt::Assign { target: tmp, value }, Stmt::Assign {
            target: global @ Var::Global { .. },
            value: assigned,
        }] if !matches!(tmp, Var::Global { .. })
            && is_new(value)
            && *underneath(assigned) == Expr::Var(*tmp) =>
        {
            Some(*global)
        }
        [Stmt::Assign { target: tmp, value }, ctor, Stmt::Assign {
            target: global @ Var::Global { .. },
            value: assigned,
        }] if !matches!(tmp, Var::Global { .. })
            && is_new(value)
            && trivial_ctor_call_stmt(ctor, *tmp, ctors)
            && *underneath(assigned) == Expr::Var(*tmp) =>
        {
            Some(*global)
        }
        _ => None,
    }
}

/// Whether `class` is a closure class whose every member, of none or more, is a lambda `lambdas` writes in place, a trivial empty constructor, or a trivial static constructor (`<>c` singleton init).
// A class of no member is one whose object holds variables alone: hidden only where the object
// is read away whole, and bound to no delegate. ⚠ A class nested in it is written in it: the
// class is hidden only with every class nested in it, which `Found::settle` asks.
fn candidate(class: &Class, lambdas: &Lambdas<'_>, project: &Project) -> bool {
    let ctors = class_ctors(class);
    let allowed = |m: &Method| {
        (m.role == Role::Lambda && !m.is_async && lambdas.contains_key(&m.function.head.at))
            || trivial_ctor(m)
            || trivial_cctor(m, class.key, &ctors).is_some()
    };
    let slots = (project.types.get(&class.key)).is_none_or(|facts| facts.slots.is_empty());
    class.kind == ClassKind::Closure && class.methods.iter().all(allowed) && slots
}

/// The lambdas of the unit's closure classes that `lambdas` leaves out and that are not `async` and of a form a lambda is written in, named once, or at several places with a body that short: those the name of their binder's object may have kept out of place; and every such lambda named at several places, with how often.
// ⚠ Such a body reads its object by the binder's variable, and a variable of its own goes by that
// name: it is written in place only where its class is hidden and the object read away.
fn renamed<'u>(
    program: u32,
    methods: &[(&'u Method, bool)],
    classes: &[&'u Class],
    lambdas: &Lambdas<'_>,
) -> (Lambdas<'u>, BTreeMap<u32, u32>) {
    // How often the unit names each of its functions: a call, or a reference bound or kept.
    let mut named: BTreeMap<u32, u32> = BTreeMap::new();
    for (method, _) in methods {
        tree::each_expr(&method.function.body, &mut |top| {
            top.walk(&mut |e| match e {
                Expr::FunctionRef { program: of, at } if *of == program => {
                    *named
                        .entry(*at & crate::gta6::script::ir::FUNCTION_OFFSET)
                        .or_default() += 1;
                }
                Expr::Call {
                    callee: Callee::Local { at, .. },
                    ..
                } => *named.entry(*at).or_default() += 1,
                _ => {}
            });
        });
    }
    let mut found = Lambdas::new();
    let mut several = BTreeMap::new();
    for class in classes.iter().copied() {
        if class.kind != ClassKind::Closure {
            continue;
        }
        for method in &class.methods {
            let body = &method.function;
            let at = body.head.at;
            let times = named.get(&at).copied().unwrap_or(0);
            let fits = method.role == Role::Lambda
                && !method.is_async
                && (times == 1 || (times > 1 && short(body)))
                && closures::inline(body).is_some();
            if fits && times > 1 {
                several.insert(at, times);
            }
            if fits && !lambdas.contains_key(&at) {
                found.insert(at, body);
            }
        }
    }
    (found, several)
}

/// Whether a body is written at each place it is bound: one value, or `COPIED` written statements at most.
fn short(body: &tree::Function) -> bool {
    match closures::inline(body) {
        Some(closures::Inline::Value(_)) => true,
        Some(closures::Inline::Block(stmts)) => written_statements(stmts) <= COPIED,
        None => false,
    }
}

/// The lambdas a binder may write in place: those of the unit, those [`renamed`] found, and both.
struct Sites<'s, 'l> {
    lambdas: &'s Lambdas<'l>,
    every: &'s Lambdas<'l>,
    extra: &'s Lambdas<'l>,
}

/// What the fields of a closure class are where one is read away: each field of one cell by offset with the kind it holds and the name a list gives it, each of another shape the same way, the fields its lambdas store, and the names its lambdas' own variables go by.
struct Plan {
    cells: BTreeMap<u32, (Kind, Option<String>)>,
    shaped: BTreeMap<u32, (Shape, Kind, Option<String>)>,
    stored: BTreeSet<u32>,
    /// The fields of `cells` whose address its lambdas hand to a function bounded to the cell.
    handed: BTreeSet<u32>,
    reserved: BTreeSet<String>,
}

impl Plan {
    fn of(class: &Class, names: &Names, project: &Project) -> Plan {
        const RECEIVER: Var = Var::Param(0);
        let several = |kind: &Kind| {
            matches!(
                kind,
                Kind::Aggregate(_) | Kind::Value { .. } | Kind::Vector | Kind::Handle
            )
        };
        let name = |field: &Field| names.field(class.key, field.offset).map(str::to_owned);
        let cells = (class.fields.iter())
            .filter(|field| !field.is_static && field.bytes == 8 && !several(&field.kind))
            .map(|field| (field.offset, (field.kind.clone(), name(field))))
            .collect();
        let shaped = (class.fields.iter())
            .filter(|field| !field.is_static && (field.bytes != 8 || several(&field.kind)))
            .filter_map(|field| {
                let shape = Shape::of(field.bytes, &field.kind)?;
                Some((field.offset, (shape, field.kind.clone(), name(field))))
            })
            .collect();
        let mut stored = BTreeSet::new();
        let mut reserved = BTreeSet::new();
        for method in &class.methods {
            let f = &method.function;
            tree::each_simple(&f.body, &mut |s| {
                stored.extend(field_store(s, RECEIVER).map(|(offset, _)| offset));
            });
            for var in own_vars(f) {
                reserved.insert(label(&f.head, var));
            }
        }
        let mut plan = Plan {
            cells,
            shaped,
            stored,
            handed: BTreeSet::new(),
            reserved,
        };
        for method in &class.methods {
            let f = &method.function;
            let handed = through::handed(&f.body, RECEIVER, &plan, &f.head, project);
            plan.handed.extend(handed);
        }
        plan
    }
}

/// The variables a body names of its own: its parameters but the receiver, and every other one it mentions but a global.
fn own_vars(f: &tree::Function) -> BTreeSet<Var> {
    let mut own: BTreeSet<Var> = (1..f.head.params).map(Var::Param).collect();
    tree::each_simple(&f.body, &mut |s| own.extend(s.targets().iter().copied()));
    tree::each_expr(&f.body, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                own.insert(*var);
            }
        });
    });
    own.retain(|var| *var != Var::Param(0) && !matches!(var, Var::Global { .. }));
    own
}

/// What a lambda reads of its object, field by field: the offset, the name of the binder's variable the field was given, what the binder knows of it, and whether the field is a variable of its own, which a lambda may write.
#[derive(Clone, PartialEq, Eq)]
struct Given {
    offset: u32,
    name: String,
    info: VarInfo,
    hoisted: bool,
    /// The lambda whose own object the field was given, where it was: what the binder of that lambda reads its fields as is what the field's fields read as.
    chain: Option<u32>,
    /// The field's shape, where it is no one whole cell.
    shape: Option<Shape>,
    /// The lambda whose variable the field was given, and the variable, where a lambda is the binder.
    from: Option<(u32, Var)>,
}

/// How a function's code uses its variables.
#[derive(Default)]
struct Facts {
    assigned: BTreeMap<Var, u32>,
    addressed: BTreeSet<Var>,
    /// How often each variable is assigned, read or has its address taken.
    mentions: BTreeMap<Var, usize>,
}

impl Facts {
    fn of(body: &[tree::Stmt]) -> Facts {
        let mut facts = Facts {
            mentions: through::mentions(body),
            ..Facts::default()
        };
        tree::each_simple(body, &mut |s| {
            for target in s.targets() {
                *facts.assigned.entry(*target).or_default() += 1;
            }
        });
        tree::each_expr(body, &mut |top| {
            top.walk(&mut |e| {
                if let Expr::AddrOf { var, .. } = e {
                    facts.addressed.insert(*var);
                }
            });
        });
        facts
    }
}

/// A function that makes objects of classes that may be hidden.
struct Binder<'u> {
    method: &'u Method,
    /// Whether it is written as a member of a class, its receiver as `this`.
    member: bool,
    /// Each variable that holds an object of such a class, and the class.
    objects: BTreeMap<Var, TypeKey>,
    /// Every variable that holds a closure object, of any class.
    closures: BTreeSet<Var>,
    /// The variables declared anew each round of a loop, closure objects among them.
    rounds: BTreeSet<Var>,
    /// The lambdas the function binds in place.
    sited: BTreeSet<u32>,
    /// The lambdas of [`renamed`] it would bind in place but for the name of its object, with how many steady sites bind each.
    extra: BTreeMap<u32, u32>,
    facts: Facts,
    /// Every name it writes a variable under, `this` among them.
    names: BTreeSet<String>,
    /// The first local slot no variable of it takes.
    free: u32,
}

impl<'u> Binder<'u> {
    fn of(
        method: &'u Method,
        member: bool,
        keep: &BTreeSet<TypeKey>,
        sites: &Sites<'_, '_>,
        cx: &Context<'_>,
    ) -> Option<Binder<'u>> {
        let f = &method.function;
        // ⚠ A lambda binds what it binds wherever it is written: its own receiver is the one
        // thing of it a field may not read as its variable, which `Given::chain` reads instead.
        if method.role == Role::Step || f.head.incomplete.is_some() {
            return None;
        }
        let closures = closures::closures(&f.body);
        if closures.is_empty() {
            return None;
        }
        let mut objects = BTreeMap::new();
        tree::each_simple(&f.body, &mut |s| {
            let Stmt::Assign { target, value } = s else {
                return;
            };
            let Expr::NewObject(ty) = underneath(value) else {
                return;
            };
            let key = TypeKey::of(ty).filter(|key| keep.contains(key));
            if let (true, Some(key)) = (closures.contains(target), key) {
                objects.insert(*target, key);
            }
        });
        if objects.is_empty() {
            return None;
        }
        let mut vars: BTreeSet<Var> = (0..f.head.params).map(Var::Param).collect();
        vars.extend(f.head.vars.keys().copied());
        tree::each_simple(&f.body, &mut |s| vars.extend(s.targets().iter().copied()));
        tree::each_expr(&f.body, &mut |top| {
            top.walk(&mut |e| {
                if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                    vars.insert(*var);
                }
            });
        });
        let mut free = f.head.locals;
        for var in &vars {
            if let Var::Local(n) = var {
                free = free.max(n.checked_add(1)?);
            }
        }
        let mut names: BTreeSet<String> = vars.iter().map(|var| label(&f.head, *var)).collect();
        names.insert("this".to_owned());
        if member && written_role(method) == Role::Setter {
            names.insert("value".to_owned());
        }
        let extra = match sites.extra.is_empty() {
            true => BTreeMap::new(),
            false => (bound_in_place_counts_by(f, sites.every, cx, false).into_iter())
                .filter(|(at, _)| sites.extra.contains_key(at))
                .collect(),
        };
        Some(Binder {
            method,
            member,
            objects,
            closures,
            rounds: closures::per_round(f),
            sited: bound_in_place(f, sites.lambdas, cx),
            extra,
            facts: Facts::of(&f.body),
            names,
            free,
        })
    }

    /// The name the binder is written with for `var`.
    fn spoken(&self, var: Var) -> String {
        let head = &self.method.function.head;
        let this = self.member && !self.method.is_static && head.params > 0;
        if this && var == Var::Param(0) {
            return "this".to_owned();
        }
        let setter = self.member && written_role(self.method) == Role::Setter;
        let value = Var::Param(u32::from(this));
        if setter && var == value {
            return "value".to_owned();
        }
        label(head, var)
    }

    fn info(&self, var: Var) -> VarInfo {
        let held = self.method.function.head.vars.get(&var).cloned();
        held.unwrap_or_else(|| VarInfo::new(Width::Cell))
    }

    /// Whether `var`, given to an object by a statement that `before` (and ancestor prefixes `outer_before`) stands before, holds that value for as long as the function runs: one cell, assigned by a statement of `before` or `outer_before` itself or never, and reached through no address.
    // ⚠ An address of a parameter reaches every cell from it on, the locals included; one of a
    // local, every local from it on. A variable assigned only in a block nested there may be
    // declared in that block, where a lambda bound after it cannot read it.
    fn steady(&self, var: Var, before: &[tree::Stmt], outer_before: &BTreeSet<Var>) -> bool {
        let head = &self.method.function.head;
        let several = |kind: &Kind| {
            matches!(
                kind,
                Kind::Aggregate(_) | Kind::Value { .. } | Kind::Vector | Kind::Handle
            )
        };
        let whole = (head.vars.get(&var))
            .is_none_or(|info| info.width == Width::Cell && !several(&info.kind));
        let times = self.facts.assigned.get(&var).copied().unwrap_or(0);
        let addressed = &self.facts.addressed;
        let set_before = || {
            outer_before.contains(&var)
                || before.iter().any(|stmt| match stmt {
                    tree::Stmt::Simple(s) => s.targets().contains(&var),
                    tree::Stmt::Sugar(sugar) => match &**sugar {
                        tree::Sugar::Group { parts, .. } => {
                            parts.iter().any(|s| s.targets().contains(&var))
                        }
                        _ => false,
                    },
                    _ => false,
                })
        };
        let unchanged = match var {
            Var::Global { .. } => false,
            Var::Param(n) => {
                times == 0
                    && !addressed
                        .iter()
                        .any(|v| matches!(v, Var::Param(k) if *k <= n))
            }
            Var::Local(n) => {
                let reached = addressed
                    .iter()
                    .any(|v| matches!(v, Var::Param(_)) || matches!(v, Var::Local(k) if *k <= n));
                times == 1 && !reached && set_before()
            }
            Var::Value { .. } | Var::Stack { .. } => {
                times == 1 && !addressed.contains(&var) && set_before()
            }
        };
        whole && unchanged && !self.closures.contains(&var)
    }
}

/// What one allocation of a closure object came to, read away.
struct Captured {
    /// The binder's variable each field was given, or the one it is read as, by offset.
    held: BTreeMap<u32, Var>,
    /// The fields of `held` that are variables of their own.
    hoisted: BTreeSet<u32>,
    /// The fields of `hoisted` that are no one whole cell, with their shapes.
    shapes: BTreeMap<u32, Shape>,
    /// What the binder is to know of each of those variables.
    declared: Vec<(Var, VarInfo)>,
    /// The lambdas bound to the object.
    bound: BTreeSet<u32>,
    /// The variables that held the address of a field of `hoisted`, written nowhere now.
    pointers: Vec<Var>,
}

/// One closure object a binder makes: the variable that holds it, its class, the lambdas bound to it that may be written in place, its trivial empty constructors, and what its fields are.
struct Object<'p> {
    var: Var,
    key: TypeKey,
    allowed: BTreeSet<u32>,
    ctors: &'p BTreeSet<u32>,
    plan: &'p Plan,
    project: &'p Project,
}

/// The local slots and the names a binder's fields are read as: the next slot no variable takes, and every name already written.
struct Fresh {
    next: u32,
    taken: BTreeSet<String>,
}

impl Fresh {
    fn local(&mut self) -> Option<Var> {
        let var = Var::Local(self.next);
        self.next = self.next.checked_add(1)?;
        Some(var)
    }
}

/// What [`Hidden::of`] reads of a unit once.
struct Found<'f, 'u, 'l> {
    methods: &'f [(&'u Method, bool)],
    classes: &'f [&'u Class],
    binders: &'f [Binder<'u>],
    /// The lambdas of each class that may be hidden.
    owned: &'f BTreeMap<TypeKey, BTreeSet<u32>>,
    /// The trivial empty constructors of each class that may be hidden.
    ctors: &'f BTreeMap<TypeKey, BTreeSet<u32>>,
    /// The trivial static constructors (`<>c` singleton init) of each class that may be hidden.
    cctors: &'f BTreeMap<TypeKey, BTreeSet<u32>>,
    /// The singleton globals each candidate class's `.cctor` initializes.
    singletons: &'f BTreeMap<TypeKey, BTreeSet<Var>>,
    plans: &'f BTreeMap<TypeKey, Plan>,
    program: u32,
    imported: bool,
    lambdas: &'f Lambdas<'l>,
    /// The lambdas named at several places that each binder may read apart.
    apart: &'f BTreeSet<u32>,
    /// The lambdas already written in place before `Hidden::of`.
    in_place: BTreeSet<u32>,
}

impl Found<'_, '_, '_> {
    /// How the unit is written with the classes of `keep` hidden, and those of them some part of whose writing fails.
    fn settle(&self, keep: &BTreeSet<TypeKey>, cx: &Context<'_>) -> (Hidden, BTreeSet<TypeKey>) {
        let mut hidden = Hidden::default();
        let mut failed: BTreeSet<TypeKey> = BTreeSet::new();
        let mut given: BTreeMap<u32, Vec<Given>> = BTreeMap::new();
        // What each binder gives a lambda of `apart` it binds, by the lambda, and whether that
        // reading is of no lambda's object or variable.
        let mut apart: BTreeMap<u32, Vec<(u32, Vec<Given>, bool)>> = BTreeMap::new();
        // The classes an object of which some binder read away.
        let mut dissolved: BTreeSet<TypeKey> = BTreeSet::new();
        for binder in self.binders {
            let objects: Vec<(Var, TypeKey)> = (binder.objects.iter())
                .filter(|(_, key)| keep.contains(*key))
                .map(|(object, key)| (*object, *key))
                .collect();
            if objects.is_empty() {
                continue;
            }
            // ⚠ A round in which one fails is thrown away whole: what it changed of the copy
            // is never written.
            let mut written = binder.method.clone();
            let mut fresh = Fresh {
                next: binder.free,
                taken: binder.names.clone(),
            };
            for (object, key) in objects {
                let own = self.owned.get(&key);
                let allowed: BTreeSet<u32> =
                    (binder.sited.iter().chain(binder.extra.keys()).copied())
                        .filter(|at| own.is_some_and(|all| all.contains(at)))
                        .collect();
                let (Some(plan), Some(ctors)) = (self.plans.get(&key), self.ctors.get(&key)) else {
                    failed.insert(key);
                    continue;
                };
                let target = Object {
                    var: object,
                    key,
                    allowed,
                    ctors,
                    plan,
                    project: cx.project,
                };
                let Some(captured) = dissolve(&mut written.function, &target, binder, &mut fresh)
                else {
                    failed.insert(key);
                    continue;
                };
                dissolved.insert(key);
                let head = &written.function.head;
                // A lambda's own object is read away by the binder of the lambda when its class is
                // hidden; when its class stays visible as a kept member, `Param(0)` is `this`.
                let binder_at = binder.method.function.head.at;
                let outer_hidden = self
                    .owned
                    .iter()
                    .any(|(c, ats)| keep.contains(c) && ats.contains(&binder_at));
                let outer_kept_method = binder.method.role == Role::Lambda
                    && !outer_hidden
                    && !self.in_place.contains(&binder_at);
                let lambda = binder.method.role == Role::Lambda && !outer_kept_method;
                let read: Vec<Given> = (captured.held.iter())
                    .map(|(offset, var)| {
                        let receiver = lambda && *var == Var::Param(0);
                        let kept_this = outer_kept_method && *var == Var::Param(0);
                        let from = lambda.then_some((binder_at, *var));
                        match (captured.hoisted.contains(offset), receiver, kept_this) {
                            (true, ..) => Given {
                                offset: *offset,
                                name: label(head, *var),
                                info: (head.vars.get(var).cloned())
                                    .unwrap_or_else(|| VarInfo::new(Width::Cell)),
                                hoisted: true,
                                chain: None,
                                shape: captured.shapes.get(offset).copied(),
                                from,
                            },
                            (false, true, _) => Given {
                                offset: *offset,
                                name: String::new(),
                                info: VarInfo::new(Width::Cell),
                                hoisted: false,
                                chain: Some(binder_at),
                                shape: None,
                                from: None,
                            },
                            (false, false, true) => Given {
                                offset: *offset,
                                name: "this".to_owned(),
                                info: binder.info(*var),
                                hoisted: false,
                                chain: None,
                                shape: None,
                                from: None,
                            },
                            (false, false, false) => Given {
                                offset: *offset,
                                name: binder.spoken(*var),
                                info: binder.info(*var),
                                hoisted: false,
                                chain: None,
                                shape: None,
                                from,
                            },
                        }
                    })
                    .collect();
                // A lambda bound at two places reads one body: the two must read it alike, but one
                // bound at each by its own binder, of no lambda's object or variable, which each
                // reads apart.
                let plain = !lambda && read.iter().all(|g| g.chain.is_none() && g.from.is_none());
                for at in captured.bound {
                    if self.apart.contains(&at) {
                        let by = binder.method.function.head.at;
                        apart.entry(at).or_default().push((by, read.clone(), plain));
                        continue;
                    }
                    if given
                        .insert(at, read.clone())
                        .is_some_and(|was| was != read)
                    {
                        failed.insert(key);
                    }
                }
            }
            // What the binder writes in place: what it did, and the lambdas only a hidden class
            // lets it, which no other part writes once the round holds.
            let extra = (binder.extra.keys().copied()).filter(|at| {
                (self.owned.iter()).any(|(key, all)| keep.contains(key) && all.contains(at))
            });
            let sited: BTreeSet<u32> = binder.sited.iter().copied().chain(extra).collect();
            let at = binder.method.function.head.at;
            hidden.binders.insert(at, (written, sited));
        }
        // Strip trivial `<>c` singleton initializations and `.cctor` calls from free static
        // initializers (such as `initialize`) for classes in `keep`.
        let mut round_singletons: BTreeMap<TypeKey, BTreeSet<Var>> = self
            .singletons
            .iter()
            .filter(|(key, _)| keep.contains(*key))
            .map(|(key, vars)| (*key, vars.clone()))
            .collect();
        for &(method, member) in self.methods {
            if member
                || method.role != Role::StaticConstructor
                || method.function.head.incomplete.is_some()
            {
                continue;
            }
            let at = method.function.head.at;
            if let Some((written, _)) = hidden.binders.get_mut(&at) {
                strip_singleton_inits(
                    &mut written.function.body,
                    keep,
                    self.ctors,
                    self.cctors,
                    &mut round_singletons,
                );
            } else {
                let mut written = method.clone();
                if strip_singleton_inits(
                    &mut written.function.body,
                    keep,
                    self.ctors,
                    self.cctors,
                    &mut round_singletons,
                ) {
                    let sited = bound_in_place(&method.function, self.lambdas, cx);
                    hidden.binders.insert(at, (written, sited));
                }
            }
        }
        // Read alike by every binder, a lambda of `apart` is one body; read otherwise, a copy for
        // each binder where every reading is plain and each binder reads it one way.
        let class_of = |at: u32| (self.owned.iter()).find(|(_, all)| all.contains(&at));
        let mut copies: BTreeMap<u32, Vec<(u32, Vec<Given>)>> = BTreeMap::new();
        for (at, reads) in apart {
            let Some((_, first, _)) = reads.first() else {
                continue;
            };
            let distinct = reads
                .iter()
                .map(|(by, ..)| *by)
                .collect::<BTreeSet<_>>()
                .len()
                == reads.len();
            if reads.iter().all(|(_, read, _)| read == first) {
                given.insert(at, first.clone());
            } else if distinct && reads.iter().all(|(_, _, plain)| *plain) {
                let reads = reads.into_iter().map(|(by, read, _)| (by, read));
                copies.insert(at, reads.collect());
            } else if let Some((key, _)) = class_of(at) {
                failed.insert(*key);
            }
        }
        let mut pending: Vec<(TypeKey, &Method)> = Vec::new();
        for class in self.classes {
            if !keep.contains(&class.key) || failed.contains(&class.key) {
                continue;
            }
            // ⚠ A class of no lambda is hidden only where an object of it is read away: one no
            // binder makes may be made by code that is not read.
            let has_lambda = class.methods.iter().any(|m| m.role == Role::Lambda);
            if !has_lambda && !dissolved.contains(&class.key) {
                failed.insert(class.key);
            }
            pending.extend(
                class
                    .methods
                    .iter()
                    .filter(|method| method.role == Role::Lambda)
                    .map(|method| (class.key, method)),
            );
        }
        // ⚠ A variable of a lambda goes by the name that lambda is written with, which its own
        // reading may change, and a field given its object reads as that lambda's binder reads
        // it: a lambda is read after each lambda it was given a variable or the object of.
        let waiting: BTreeSet<u32> = (pending.iter())
            .map(|(_, method)| method.function.head.at)
            .collect();
        let after = |at: u32| -> BTreeSet<u32> {
            let read = given.get(&at).map(Vec::as_slice).unwrap_or_default();
            let from = read
                .iter()
                .filter_map(|one| one.from.map(|(lambda, _)| lambda));
            let chain = read.iter().filter_map(|one| one.chain);
            from.chain(chain)
                .filter(|lambda| *lambda != at && waiting.contains(lambda))
                .collect()
        };
        let mut read_first: BTreeSet<u32> = BTreeSet::new();
        while !pending.is_empty() {
            let ready = (pending.iter())
                .position(|(_, method)| after(method.function.head.at).is_subset(&read_first));
            // A ring of lambdas each given another's: none of their classes goes.
            let Some(ready) = ready else {
                failed.extend(pending.iter().map(|(key, _)| *key));
                break;
            };
            let (key, method) = pending.remove(ready);
            let at = method.function.head.at;
            read_first.insert(at);
            if let Some(reads) = copies.get(&at) {
                // ⚠ A lambda that binds an object read away is read from its binder's reading,
                // which one body a binder does not have.
                if hidden.binders.contains_key(&at) {
                    failed.insert(key);
                    continue;
                }
                let chains = Chains {
                    given: &given,
                    binders: &hidden.binders,
                    bodies: &hidden.bodies,
                    project: cx.project,
                };
                for (by, read) in reads {
                    match read_in_place(&method.function, read, &chains) {
                        Some(body) => {
                            hidden.copies.insert((*by, at), body);
                        }
                        None => {
                            failed.insert(key);
                        }
                    }
                }
                continue;
            }
            let relabeled = given.get(&at).map(|read| relabeled(read, &hidden.bodies));
            // A lambda that binds an object read away is read from its binder's reading.
            let base = (hidden.binders.get(&at)).map_or(&method.function, |(w, _)| &w.function);
            let chains = Chains {
                given: &given,
                binders: &hidden.binders,
                bodies: &hidden.bodies,
                project: cx.project,
            };
            // A stateless lambda (`<>c`) already written in place at every site never reads its
            // receiver (`Param(0)`), so no closure object needs dissolving for it.
            let stateless = self.in_place.contains(&at) && !mentioned(&base.body, Var::Param(0));
            match relabeled {
                Some(ref read) => match read_in_place(base, read, &chains) {
                    Some(body) => {
                        hidden.bodies.insert(at, body);
                    }
                    None => {
                        failed.insert(key);
                    }
                },
                None if stateless => {
                    hidden.bodies.insert(at, base.clone());
                }
                None => {
                    failed.insert(key);
                }
            }
        }
        self.enclosed(keep, &given, &mut failed);
        let named = self.named(keep, &hidden, cx);
        failed.extend(keep.intersection(&named).copied());
        failed.extend(self.ctors_referenced(keep, &hidden));
        failed.extend(self.singletons_referenced(keep, &round_singletons, &hidden));
        hidden.classes = keep.difference(&failed).copied().collect();
        (hidden, failed)
    }

    /// Each class of `keep` whose trivial constructor or static constructor is still called or referred to in what is written of the unit.
    fn ctors_referenced(&self, keep: &BTreeSet<TypeKey>, hidden: &Hidden) -> BTreeSet<TypeKey> {
        let mut owner_of: BTreeMap<u32, TypeKey> = BTreeMap::new();
        for (key, ats) in self.ctors.iter().chain(self.cctors.iter()) {
            if keep.contains(key) {
                for at in ats {
                    owner_of.insert(*at, *key);
                }
            }
        }
        if owner_of.is_empty() {
            return BTreeSet::new();
        }
        let mut found = BTreeSet::new();
        let program = self.program;
        let mut scan = |body: &[tree::Stmt]| {
            tree::each_expr(body, &mut |top| {
                top.walk(&mut |e| {
                    let at = match e {
                        Expr::Call {
                            callee: Callee::Local { at, .. },
                            ..
                        } => Some(*at),
                        Expr::FunctionRef { program: of, at } if *of == program => {
                            Some(*at & crate::gta6::script::ir::FUNCTION_OFFSET)
                        }
                        _ => None,
                    };
                    if let Some(key) = at.and_then(|at| owner_of.get(&at)) {
                        found.insert(*key);
                    }
                });
            });
        };
        for (method, _) in self.methods {
            let at = method.function.head.at;
            if owner_of.contains_key(&at) {
                continue;
            }
            let lambda = method.role == Role::Lambda;
            let f = match (lambda, hidden.bodies.get(&at), hidden.binders.get(&at)) {
                (true, Some(body), _) => body,
                (_, _, Some((written, _))) => &written.function,
                _ => &method.function,
            };
            scan(&f.body);
        }
        for body in hidden.copies.values() {
            scan(&body.body);
        }
        found
    }

    /// Each class of `keep` whose singleton global is still used outside its own hidden `.cctor`
    /// and in-place stateless delegate bindings of its own lambdas, or could be read by an importer.
    fn singletons_referenced(
        &self,
        keep: &BTreeSet<TypeKey>,
        singletons: &BTreeMap<TypeKey, BTreeSet<Var>>,
        hidden: &Hidden,
    ) -> BTreeSet<TypeKey> {
        let mut found = BTreeSet::new();
        let mut owner_of: BTreeMap<Var, TypeKey> = BTreeMap::new();
        for (key, vars) in singletons {
            if !keep.contains(key) {
                continue;
            }
            for &var in vars {
                if self.imported && matches!(var, Var::Global { statics: false, .. }) {
                    found.insert(*key);
                    continue;
                }
                if let Some(prev) = owner_of.insert(var, *key) {
                    if prev != *key {
                        found.insert(prev);
                        found.insert(*key);
                    }
                }
            }
        }
        if owner_of.is_empty() {
            return found;
        }
        let mut skip_methods: BTreeSet<u32> = BTreeSet::new();
        for (key, ats) in self.ctors.iter().chain(self.cctors.iter()) {
            if keep.contains(key) {
                skip_methods.extend(ats.iter().copied());
            }
        }
        for (method, _) in self.methods {
            let at = method.function.head.at;
            if skip_methods.contains(&at) {
                continue;
            }
            let lambda = method.role == Role::Lambda;
            let (f, sited) = match (lambda, hidden.bodies.get(&at), hidden.binders.get(&at)) {
                (true, Some(body), _) => (body, &self.in_place),
                (_, _, Some((written, sited))) => (&written.function, sited),
                _ => (&method.function, &self.in_place),
            };
            check_singleton_uses(
                &f.body,
                self.program,
                sited,
                &owner_of,
                self.owned,
                &mut found,
            );
        }
        for body in hidden.copies.values() {
            check_singleton_uses(
                &body.body,
                self.program,
                &self.in_place,
                &owner_of,
                self.owned,
                &mut found,
            );
        }
        found
    }

    /// Fails each class of `keep` a class nested in which is not hidden, and each whose lambda reads a field through the object of a lambda whose class is not.
    // ⚠ A nested class is written in the class around it, and a field given a lambda's own object
    // reads as what that lambda's binder reads: each holds only with the other.
    fn enclosed(
        &self,
        keep: &BTreeSet<TypeKey>,
        given: &BTreeMap<u32, Vec<Given>>,
        failed: &mut BTreeSet<TypeKey>,
    ) {
        let class_of: BTreeMap<u32, TypeKey> = (self.owned.iter())
            .flat_map(|(key, ats)| ats.iter().map(move |at| (*at, *key)))
            .collect();
        let out =
            |key: &TypeKey, failed: &BTreeSet<TypeKey>| !keep.contains(key) || failed.contains(key);
        // Each round fails at least one class or ends.
        for _ in 0..=self.classes.len() {
            let mut more = false;
            for class in self.classes {
                if out(&class.key, failed) {
                    continue;
                }
                let nested = class.nested.iter().any(|n| out(&n.key, failed));
                let chained = class.methods.iter().any(|m| {
                    let read = given.get(&m.function.head.at).map(Vec::as_slice);
                    read.unwrap_or_default().iter().any(|g| {
                        g.chain
                            .is_some_and(|at| class_of.get(&at).is_none_or(|k| out(k, failed)))
                    })
                });
                if nested || chained {
                    failed.insert(class.key);
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
    }

    /// Every type what is written of the unit names, with the classes of `keep` and their objects read away as `hidden` writes them.
    fn named(
        &self,
        keep: &BTreeSet<TypeKey>,
        hidden: &Hidden,
        cx: &Context<'_>,
    ) -> BTreeSet<TypeKey> {
        let mut skip_methods: BTreeSet<u32> = BTreeSet::new();
        for (key, ats) in self.ctors.iter().chain(self.cctors.iter()) {
            if keep.contains(key) {
                skip_methods.extend(ats.iter().copied());
            }
        }
        let mut found = BTreeSet::new();
        for (method, member) in self.methods {
            let at = method.function.head.at;
            if skip_methods.contains(&at) {
                continue;
            }
            let lambda = method.role == Role::Lambda;
            let f = match (lambda, hidden.bodies.get(&at), hidden.binders.get(&at)) {
                (true, Some(body), _) => body,
                (_, _, Some((written, _))) => &written.function,
                _ => &method.function,
            };
            // The receiver is declared nowhere: a member's is `this`, a lambda's the object.
            let receiver = lambda || (*member && !method.is_static);
            types_of(f, receiver, &mut found);
        }
        for body in hidden.copies.values() {
            types_of(body, true, &mut found);
        }
        for class in self
            .classes
            .iter()
            .filter(|class| !keep.contains(&class.key))
        {
            found.extend(class.base);
            found.extend(class.interfaces.iter().copied());
            for field in &class.fields {
                kind_types(&field.kind, &mut found);
            }
        }
        if let Some(info) = cx.project.programs.get(&self.program) {
            for ty in info.types.values().filter(|ty| !keep.contains(*ty)) {
                for field in cx.project.fields.get(ty).into_iter().flatten() {
                    kind_types(&field.kind, &mut found);
                }
            }
        }
        found
    }
}

/// Strips trivial `<>c` singleton initializations and `.cctor` calls for classes in `keep` from
/// a free static initializer's top-level statements; returns whether any statement was removed.
fn strip_singleton_inits(
    body: &mut Vec<tree::Stmt>,
    keep: &BTreeSet<TypeKey>,
    ctors: &BTreeMap<TypeKey, BTreeSet<u32>>,
    cctors: &BTreeMap<TypeKey, BTreeSet<u32>>,
    singletons: &mut BTreeMap<TypeKey, BTreeSet<Var>>,
) -> bool {
    let mut cctor_owner: BTreeMap<u32, TypeKey> = BTreeMap::new();
    for (key, ats) in cctors {
        if keep.contains(key) {
            for &at in ats {
                cctor_owner.insert(at, *key);
            }
        }
    }
    let mentions = through::mentions(body);
    let empty = BTreeSet::new();
    let new_key_of = |e: &Expr| -> Option<TypeKey> {
        let Expr::NewObject(ty) = underneath(e) else {
            return None;
        };
        TypeKey::of(ty).filter(|key| keep.contains(key))
    };
    let mut kept_stmts: Vec<tree::Stmt> = Vec::with_capacity(body.len());
    let mut changed = false;
    let mut idx = 0;
    while idx < body.len() {
        // 1. Bare call to a candidate class's trivial `.cctor`: `cctor();`.
        if let tree::Stmt::Simple(Stmt::Eval(call)) = &body[idx] {
            if let Expr::Call {
                callee: Callee::Local { at, .. },
                args,
                ..
            } = underneath(call)
            {
                if args.is_empty() && cctor_owner.contains_key(at) {
                    changed = true;
                    idx += 1;
                    continue;
                }
            }
        }
        // 2. Single statement or `Group::Construct` initializing a global directly:
        //    `Global = new <>c();` (optionally with trivial `.ctor` in `Group::Construct`).
        let single_flat: Option<Vec<&Stmt>> = match &body[idx] {
            tree::Stmt::Simple(s) => Some(vec![s]),
            tree::Stmt::Sugar(sugar) => match &**sugar {
                tree::Sugar::Group {
                    kind: tree::Group::Construct,
                    parts,
                } => Some(parts.iter().collect()),
                _ => None,
            },
            _ => None,
        };
        if let Some(flat) = &single_flat {
            if let Some(Stmt::Assign { target, value }) = flat.first().copied() {
                if let Some(key) = new_key_of(value) {
                    let own_ctors = ctors.get(&key).unwrap_or(&empty);
                    if let Some(global) = singleton_init(flat, key, own_ctors) {
                        // Also consume a following standalone trivial `.ctor` call on `global`.
                        let extra = usize::from(
                            body.get(idx + 1)
                                .is_some_and(|next| trivial_ctor_call(next, global, own_ctors)),
                        );
                        singletons.entry(key).or_default().insert(global);
                        changed = true;
                        idx += 1 + extra;
                        continue;
                    }
                    // 3. Temp local initialized to `new <>c()` (optionally with `.ctor`), then
                    //    assigned to `global`, with the temp mentioned nowhere else in `body`.
                    if !matches!(target, Var::Global { .. }) {
                        let tmp = *target;
                        let first_ok = match flat.as_slice() {
                            [_] => Some(1usize),
                            [_, ctor] if trivial_ctor_call_stmt(ctor, tmp, own_ctors) => {
                                Some(2usize)
                            }
                            _ => None,
                        };
                        if let Some(in_first) = first_ok {
                            let (step, next_idx, expected) = if body
                                .get(idx + 1)
                                .is_some_and(|next| trivial_ctor_call(next, tmp, own_ctors))
                            {
                                (3usize, idx + 2, in_first + 2)
                            } else {
                                (2usize, idx + 1, in_first + 1)
                            };
                            if let Some(tree::Stmt::Simple(Stmt::Assign {
                                target: global @ Var::Global { .. },
                                value: assigned,
                            })) = body.get(next_idx)
                            {
                                if *underneath(assigned) == Expr::Var(tmp)
                                    && mentions.get(&tmp) == Some(&expected)
                                {
                                    singletons.entry(key).or_default().insert(*global);
                                    changed = true;
                                    idx += step;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
        }
        kept_stmts.push(body[idx].clone());
        idx += 1;
    }
    if changed {
        *body = kept_stmts;
    }
    changed
}

/// The statement lists nested in `stmt`, a source construct's included.
fn nested_ref(stmt: &tree::Stmt) -> Vec<&[tree::Stmt]> {
    match stmt {
        tree::Stmt::If { then, els, .. } => vec![then.as_slice(), els.as_slice()],
        tree::Stmt::While { body, .. }
        | tree::Stmt::DoWhile { body, .. }
        | tree::Stmt::For { body, .. } => vec![body.as_slice()],
        tree::Stmt::Switch { cases, .. } => cases.iter().map(|case| case.body.as_slice()).collect(),
        tree::Stmt::Sugar(sugar) => sugar.parts().bodies,
        _ => Vec::new(),
    }
}

/// Calls `f` on each expression `stmt` evaluates itself (excluding nested statement lists).
fn own_exprs_ref<'a>(stmt: &'a tree::Stmt, f: &mut impl FnMut(&'a Expr)) {
    match stmt {
        tree::Stmt::Simple(s) => s.each_expr(f),
        tree::Stmt::If { cond, .. }
        | tree::Stmt::While { cond, .. }
        | tree::Stmt::DoWhile { cond, .. }
        | tree::Stmt::Switch { value: cond, .. }
        | tree::Stmt::Return(Some(cond)) => f(cond),
        tree::Stmt::For {
            init, cond, step, ..
        } => {
            if let Some(s) = init {
                s.each_expr(f);
            }
            if let Some(cond) = cond {
                f(cond);
            }
            if let Some(s) = step {
                s.each_expr(f);
            }
        }
        tree::Stmt::Sugar(sugar) => {
            let parts = sugar.parts();
            for s in parts.simples {
                s.each_expr(f);
            }
            for e in parts.exprs {
                f(e);
            }
        }
        _ => {}
    }
}

/// Notes each class in `owner_of` whose singleton global is mentioned in `body` outside the
/// receiver argument of an in-place delegate binding of one of that class's own lambdas.
fn check_singleton_uses(
    body: &[tree::Stmt],
    program: u32,
    sited: &BTreeSet<u32>,
    owner_of: &BTreeMap<Var, TypeKey>,
    owned: &BTreeMap<TypeKey, BTreeSet<u32>>,
    found: &mut BTreeSet<TypeKey>,
) {
    let note_expr = |top: &Expr, found: &mut BTreeSet<TypeKey>| {
        top.walk(&mut |e| {
            if let Expr::Var(v) | Expr::AddrOf { var: v, .. } = e {
                if let Some(&key) = owner_of.get(v) {
                    found.insert(key);
                }
            }
        });
    };
    let note_simple = |s: &Stmt, found: &mut BTreeSet<TypeKey>| {
        for target in s.targets() {
            if let Some(&key) = owner_of.get(target) {
                found.insert(key);
            }
        }
    };
    let mut work: Vec<&[tree::Stmt]> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            if let tree::Stmt::Sugar(sugar) = stmt {
                // `Sugar::Cached` prints `cache ??= target.Name`, keeping the singleton in sight.
                if matches!(&**sugar, tree::Sugar::Cached { .. }) {
                    let one = std::slice::from_ref(stmt);
                    tree::each_simple(one, &mut |s| note_simple(s, found));
                    tree::each_expr(one, &mut |top| note_expr(top, found));
                    continue;
                }
                if let tree::Sugar::Group {
                    kind: tree::Group::Delegate,
                    parts,
                } = &**sugar
                {
                    if let Some((held, at)) = bound_lambda(parts, program) {
                        if sited.contains(&at) {
                            if let Expr::Var(global) = underneath(held) {
                                if let Some(&key) = owner_of.get(global) {
                                    if owned.get(&key).is_some_and(|ats| ats.contains(&at)) {
                                        if let Some(first) = parts.first() {
                                            note_simple(first, found);
                                            first.each_expr(&mut |top| note_expr(top, found));
                                        }
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            match stmt {
                tree::Stmt::Simple(s) => note_simple(s, found),
                tree::Stmt::For { init, step, .. } => {
                    for s in [init, step].into_iter().flatten() {
                        note_simple(s, found);
                    }
                }
                tree::Stmt::Sugar(sugar) => {
                    for s in sugar.parts().simples {
                        note_simple(s, found);
                    }
                }
                _ => {}
            }
            own_exprs_ref(stmt, &mut |top| note_expr(top, found));
            work.extend(nested_ref(stmt));
        }
    }
}

/// Notes the types a function names: what it makes, the fields it reads and stores, the slots it calls, the types of the variables it mentions and of its parameters but a receiver.
pub(crate) fn types_of(f: &tree::Function, receiver: bool, found: &mut BTreeSet<TypeKey>) {
    let mut vars: BTreeSet<Var> = (u32::from(receiver)..f.head.params)
        .map(Var::Param)
        .collect();
    tree::each_simple(&f.body, &mut |s| vars.extend(s.targets().iter().copied()));
    tree::each_expr(&f.body, &mut |top| {
        top.walk(&mut |e| match e {
            Expr::Var(var) | Expr::AddrOf { var, .. } => {
                vars.insert(*var);
            }
            Expr::NewObject(ty)
            | Expr::NewArray { ty, .. }
            | Expr::VirtualFunctionRef { ty, .. } => found.extend(TypeKey::of(ty)),
            Expr::Sugar {
                kind: ExprSugar::Field { owner },
                ..
            } => {
                found.insert(*owner);
            }
            Expr::Call {
                callee: Callee::Virtual { ty, .. },
                ..
            } => found.extend(TypeKey::of_name(ty)),
            Expr::Call {
                callee: Callee::Intrinsic { ty: Some(ty), .. },
                ..
            } => found.extend(TypeKey::of(ty)),
            Expr::Const(c) => kind_types(&c.kind, found),
            Expr::Binary { at, .. } => kind_types(at, found),
            _ => {}
        });
    });
    tree::each_sugar(&f.body, &mut |sugar| match sugar {
        tree::Sugar::Group {
            kind: tree::Group::Field { owner },
            ..
        } => {
            found.insert(*owner);
        }
        tree::Sugar::Try { catches, .. } => found.extend(catches.iter().filter_map(|c| c.ty)),
        _ => {}
    });
    for var in &vars {
        if let Some(info) = f.head.vars.get(var) {
            kind_types(&info.kind, found);
        }
    }
}

/// Notes the type a kind names, through its arrays.
pub(crate) fn kind_types(kind: &Kind, found: &mut BTreeSet<TypeKey>) {
    let mut kind = kind;
    for _ in 0..NESTING {
        match kind {
            Kind::Object(name) | Kind::Value { ty: name, .. } => {
                found.extend(TypeKey::of_name(name));
                return;
            }
            Kind::Array(of) => kind = &**of,
            _ => return,
        }
    }
}

/// Whether a body reads, assigns or takes the address of `var`.
fn mentioned(body: &[tree::Stmt], var: Var) -> bool {
    let mut found = false;
    tree::each_simple(body, &mut |s| found |= s.targets().contains(&var));
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| {
            found |= matches!(e, Expr::Var(v) | Expr::AddrOf { var: v, .. } if *v == var);
        });
    });
    found
}

/// The field stores a statement that makes the object `object` of the class `key` holds besides the making: none for the assignment alone.
fn allocation(stmt: &tree::Stmt, object: Var, key: TypeKey) -> Option<&[Stmt]> {
    let made = |s: &Stmt| match s {
        Stmt::Assign { target, value } if *target == object => {
            matches!(underneath(value), Expr::NewObject(ty) if TypeKey::of(ty) == Some(key))
        }
        _ => false,
    };
    match stmt {
        tree::Stmt::Simple(s) if made(s) => Some(Default::default()),
        tree::Stmt::Sugar(sugar) => match &**sugar {
            tree::Sugar::Group {
                kind: tree::Group::Construct,
                parts,
            } => match parts.split_first() {
                Some((first, rest)) if made(first) => Some(rest),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// The offset and the variable of a store of a variable's whole cell to a field of `object`.
fn capture(s: &Stmt, object: Var) -> Option<(u32, Var)> {
    let Stmt::Store {
        kind: StoreKind::U64 | StoreKind::Ref,
        addr,
        offset,
        value,
    } = s
    else {
        return None;
    };
    let (Expr::Var(base), Expr::Var(held)) = (underneath(addr), underneath(value)) else {
        return None;
    };
    (*base == object && *held != object).then_some((*offset, *held))
}

/// [`capture`] of a statement of a list: the store alone, or the group a field's store is read as.
fn captured_at(stmt: &tree::Stmt, object: Var) -> Option<(u32, Var)> {
    match stmt {
        tree::Stmt::Simple(s) => capture(s, object),
        tree::Stmt::Sugar(sugar) => match &**sugar {
            tree::Sugar::Group {
                kind: tree::Group::Field { .. },
                parts,
            } => match parts.as_slice() {
                [s] => capture(s, object),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// Whether `s` is a call of a trivial empty constructor of `object`'s class on `object` alone.
fn trivial_ctor_call_stmt(s: &Stmt, object: Var, ctors: &BTreeSet<u32>) -> bool {
    let Stmt::Eval(call) = s else {
        return false;
    };
    let Expr::Call {
        callee: Callee::Local { at, .. },
        args,
        ..
    } = underneath(call)
    else {
        return false;
    };
    if !ctors.contains(at) {
        return false;
    }
    match args.as_slice() {
        [] => true,
        [receiver] => *underneath(receiver) == Expr::Var(object),
        _ => false,
    }
}

/// [`trivial_ctor_call_stmt`] of a statement of a list.
fn trivial_ctor_call(stmt: &tree::Stmt, object: Var, ctors: &BTreeSet<u32>) -> bool {
    matches!(stmt, tree::Stmt::Simple(s) if trivial_ctor_call_stmt(s, object, ctors))
}

/// Context of the enclosing function passed into [`dissolve_in`].
struct Scope<'a> {
    now: &'a BTreeMap<Var, usize>,
    every: &'a BTreeMap<tree::Label, usize>,
    /// Variables assigned by direct statements before the enclosing statement in ancestor blocks.
    outer: &'a BTreeSet<Var>,
}

/// Records variables directly assigned by `stmt` (not inside nested control-flow blocks).
fn record_assigned(stmt: &tree::Stmt, out: &mut BTreeSet<Var>) {
    match stmt {
        tree::Stmt::Simple(s) => out.extend(s.targets().iter().copied()),
        tree::Stmt::Sugar(sugar) => {
            if let tree::Sugar::Group { parts, .. } = &**sugar {
                for s in parts {
                    out.extend(s.targets().iter().copied());
                }
            }
        }
        _ => {}
    }
}

/// Reads the closure object `object` away from `f`: its making and the stores of its fields go, each field read as the variable it was given or as a variable of its own, each delegate of a lambda it allows bound to it bound to nothing; `None` where any of it does not hold, with `f` left part changed.
fn dissolve(
    f: &mut tree::Function,
    object: &Object<'_>,
    binder: &Binder<'_>,
    fresh: &mut Fresh,
) -> Option<Captured> {
    let now = through::mentions(&f.body);
    let (_, every) = jumps::jumps_in(&f.body);
    let found = {
        let mut found = None;
        // An explicit stack: a body nests as deep as its listing does.
        let mut work: Vec<(&mut Vec<tree::Stmt>, BTreeSet<Var>)> =
            vec![(&mut f.body, BTreeSet::new())];
        while let Some((list, outer_set)) = work.pop() {
            let at = list
                .iter()
                .position(|stmt| allocation(stmt, object.var, object.key).is_some());
            match at {
                Some(i) => {
                    let scope = Scope {
                        now: &now,
                        every: &every,
                        outer: &outer_set,
                    };
                    found = dissolve_in(list, i, object, binder, fresh, &scope);
                    break;
                }
                None => {
                    let mut prefix = outer_set;
                    for stmt in list.iter_mut() {
                        let inner_prefix = prefix.clone();
                        record_assigned(stmt, &mut prefix);
                        for nested in tree::nested_mut(stmt) {
                            work.push((nested, inner_prefix.clone()));
                        }
                    }
                }
            }
        }
        found
    };
    let captured = found?;
    let pointed = captured.pointers.iter().any(|p| mentioned(&f.body, *p));
    if mentioned(&f.body, object.var) || pointed {
        return None;
    }
    for (var, info) in &captured.declared {
        f.head.vars.insert(*var, info.clone());
    }
    Some(captured)
}

/// [`dissolve`] where `list[i]` makes the object.
// Every statement after the making is reached only through it, as the list holds no label from
// the making on, or none jumped to from elsewhere and no jump from there to elsewhere, and
// nothing outside the list may name the object. ⚠ A jump there may skip what stands before it:
// with labels, a field is given a variable only ahead of every jump, and its own starts as zero.
// A field given a variable
// once, by a statement before anything else names the object, by a variable that holds that
// value for as long as the function runs, and written by no lambda, reads as that variable. Any
// other field of one cell is a variable of its own, made where the object is or at its first
// assignment, which stands before any lambda is bound: binder and lambdas read and write it as
// they did the field, which nothing else reached.
fn dissolve_in(
    list: &mut Vec<tree::Stmt>,
    i: usize,
    object: &Object<'_>,
    binder: &Binder<'_>,
    fresh: &mut Fresh,
    scope: &Scope<'_>,
) -> Option<Captured> {
    let (var, plan) = (object.var, object.plan);
    let shapes: BTreeMap<u32, Shape> = (plan.shaped.iter())
        .map(|(offset, (shape, ..))| (*offset, *shape))
        .collect();
    let shape_at = |offset: u32| shapes.get(&offset).copied();
    // Each store the making holds: of a field of a non-cell shape whole, or of a whole cell.
    // A trivial empty constructor call on the object does nothing and goes; any other statement
    // that names nothing of the object builds what a field is given.
    let stored = |s: &Stmt| {
        if trivial_ctor_call_stmt(s, var, object.ctors) {
            return Some(Part::Skip);
        }
        match widths::shaped_store(s, var, &shape_at) {
            Some((offset, value)) => Some(Part::Field(offset, value.clone(), shape_at(offset))),
            None => match widths::shaped_zero(s, var, &shape_at) {
                Some((offset, shape)) => Some(Part::Field(
                    offset,
                    Expr::ZeroSlots(shape.slots()),
                    Some(shape),
                )),
                None => match field_store(s, var) {
                    Some((offset, value)) => Some(Part::Field(offset, value.clone(), None)),
                    None => (!names_var(s, var)).then(|| Part::Other(s.clone())),
                },
            },
        }
    };
    let parts: Vec<Part> = allocation(list.get(i)?, var, object.key)?
        .iter()
        .map(stored)
        .collect::<Option<_>>()?;
    let labelled = jumps::entered_once(list.get(i.checked_add(1)?..)?, scope.every)?;
    let init: Vec<(u32, &Expr, Option<Shape>)> = (parts.iter())
        .filter_map(|part| match part {
            Part::Field(offset, value, shape) => Some((*offset, value, *shape)),
            Part::Other(_) | Part::Skip => None,
        })
        .collect();
    let after = i.checked_add(1)?;
    // How often each field is stored, the making's own stores among them, and which are read.
    let mut stores: BTreeMap<u32, u32> = BTreeMap::new();
    let mut loaded: BTreeSet<u32> = BTreeSet::new();
    for (offset, value, shape) in &init {
        if shape.is_none() {
            *stores.entry(*offset).or_default() += 1;
        }
        value.walk(&mut |e| loaded.extend(field_load(e, var)));
    }
    let rest = list.get(after..).unwrap_or_default();
    tree::each_simple(rest, &mut |s| {
        if let Some((offset, _)) = field_store(s, var) {
            if !shapes.contains_key(&offset) {
                *stores.entry(offset).or_default() += 1;
            }
        }
    });
    tree::each_expr(rest, &mut |top| {
        top.walk(&mut |e| loaded.extend(field_load(e, var)));
    });
    // A whole cell of a field of several is read as one cell of its variable.
    loaded.retain(|offset| !widths::in_cells(&shapes, *offset));
    // Whether `stmt` only writes/clears a field of `var` without reading `var` on its RHS.
    let store_only = |stmt: &tree::Stmt| -> bool {
        let s = match stmt {
            tree::Stmt::Simple(s) => s,
            tree::Stmt::Sugar(sugar) => match &**sugar {
                tree::Sugar::Group {
                    kind: tree::Group::Field { .. },
                    parts,
                } => match parts.as_slice() {
                    [s] => s,
                    _ => return false,
                },
                _ => return false,
            },
            _ => return false,
        };
        if let Some((_, value)) = field_store(s, var) {
            return !reads(value, var);
        }
        if let Some((_, value)) = widths::shaped_store(s, var, &shape_at) {
            return !reads(value, var);
        }
        widths::shaped_zero(s, var, &shape_at).is_some()
    };
    // The statements right after the making that give a field a variable, write a field without
    // reading the object, call a trivial empty constructor on the object, or do not name the object.
    // ⚠ With labels there, a jump from the run may skip what of it stands after the jump.
    let mut run = after;
    while let Some(stmt) = list.get(run) {
        let ctor = trivial_ctor_call(stmt, var, object.ctors);
        let named = !ctor
            && captured_at(stmt, var).is_none()
            && !store_only(stmt)
            && mentioned(std::slice::from_ref(stmt), var);
        if named || (labelled && jumps::jumps(stmt)) {
            break;
        }
        run += 1;
    }
    let mut givers: Vec<(u32, Var, usize)> = Vec::new();
    for (offset, value, _) in init.iter().filter(|(.., shape)| shape.is_none()) {
        if let Expr::Var(given) = underneath(value) {
            if *given != var {
                givers.push((*offset, *given, i));
            }
        }
    }
    for j in after..run {
        if let Some((offset, given)) = list.get(j).and_then(|stmt| captured_at(stmt, var)) {
            if !shapes.contains_key(&offset) {
                givers.push((offset, given, j));
            }
        }
    }
    // The fields whose address a call bounded to their cell is handed: variables of their own.
    let head = &binder.method.function.head;
    let handed = through::handed(list.get(after..)?, var, plan, head, object.project);
    // ⚠ A variable given to a field may be read as that field: it must stay as it is.
    let mut pointing = through::pointers(list, after, var, plan, binder, scope.now);
    pointing.retain(|pointer, _| givers.iter().all(|(_, given, _)| given != pointer));
    let mut held: BTreeMap<u32, Var> = BTreeMap::new();
    // The statements of the run that call a trivial constructor or give a field its variable, which go.
    let mut gone: Vec<usize> = (after..run)
        .filter(|&j| {
            list.get(j)
                .is_some_and(|stmt| trivial_ctor_call(stmt, var, object.ctors))
        })
        .collect();
    for (offset, given, at) in givers {
        // A field written through its address is a variable of its own.
        let addressed = handed.contains(&offset) || plan.handed.contains(&offset);
        if addressed || pointing.values().any(|field| *field == offset) {
            continue;
        }
        // A lambda's own variable of the name the field is read by is renamed by `read_in_place`.
        // ⚠ An object made anew each round of a loop is read by a lambda of that round: a variable
        // it reads must be one each round has as it was, which only a parameter is.
        let once = stores.get(&offset) == Some(&1);
        let round = binder.rounds.contains(&var) && !matches!(given, Var::Param(_));
        let free = !plan.stored.contains(&offset) && !round;
        if once && free && binder.steady(given, list.get(..at).unwrap_or_default(), scope.outer) {
            held.insert(offset, given);
            if at != i {
                gone.push(at);
            }
        }
    }
    let mut hoisted: BTreeMap<u32, Var> = BTreeMap::new();
    let mut declared: Vec<(Var, VarInfo)> = Vec::new();
    let mut pick = |listed: Option<&str>, slots: u32| -> Option<(Var, Option<String>)> {
        let name = listed
            .filter(|n| !plan.reserved.contains(*n) && !fresh.taken.contains(*n))
            .map(str::to_owned);
        let local = match &name {
            Some(_) => {
                let first = fresh.local()?;
                for _ in 1..slots {
                    fresh.local()?;
                }
                first
            }
            None => loop {
                let candidate = fresh.local()?;
                let spoken = candidate.to_string();
                if !plan.reserved.contains(&spoken) && !fresh.taken.contains(&spoken) {
                    for _ in 1..slots {
                        fresh.local()?;
                    }
                    break candidate;
                }
            },
        };
        let spoken = name.clone().unwrap_or_else(|| local.to_string());
        if plan.reserved.contains(&spoken) || !fresh.taken.insert(spoken) {
            return None;
        }
        Some((local, name))
    };
    for offset in (stores.keys().chain(&loaded))
        .chain(pointing.values())
        .chain(&handed)
    {
        if held.contains_key(offset) || hoisted.contains_key(offset) {
            continue;
        }
        let (kind, listed) = plan.cells.get(offset)?;
        // An unnamed closure field takes a fresh local slot rather than a field name `f_N` that
        // reads like a field and collides with instance fields.
        let (local, name) = pick(listed.as_deref(), 1)?;
        hoisted.insert(*offset, local);
        let info = VarInfo {
            kind: kind.clone(),
            name,
            single: true,
            ..VarInfo::new(Width::Cell)
        };
        declared.push((local, info));
    }
    // ⚠ A field of another shape is always a variable of its own: a variable given to it holds
    // more than its bytes. One no store or load reaches whole stays named, and the object with it.
    let mut shaped: BTreeMap<u32, (Var, Shape)> = BTreeMap::new();
    for offset in widths::touched(list.get(i..)?, var, &shapes) {
        let (shape, kind, listed) = plan.shaped.get(&offset)?;
        let (local, name) = pick(listed.as_deref(), shape.slots())?;
        shaped.insert(offset, (local, *shape));
        declared.push((
            local,
            VarInfo {
                name,
                ..shape.info(kind)
            },
        ));
    }
    held.extend(hoisted.iter().map(|(offset, local)| (*offset, *local)));
    let deref: BTreeMap<Var, Var> = (pointing.iter())
        .filter_map(|(pointer, field)| hoisted.get(field).map(|local| (*pointer, *local)))
        .collect();
    let program = binder.method.function.head.program;
    let values: BTreeSet<Var> = held.values().copied().collect();
    let mut bound = BTreeSet::new();
    // Where the first statement that binds a lambda to the object stands.
    let mut first_bind: Option<usize> = None;
    for (j, top) in list.iter_mut().enumerate().skip(after) {
        // An explicit stack: a body nests as deep as its listing does.
        let mut work: Vec<&mut tree::Stmt> = vec![top];
        while let Some(stmt) = work.pop() {
            assign_fields(stmt, var, &hoisted);
            widths::assign(stmt, var, &shaped);
            through::assign_through(stmt, &deref);
            if let Some(at) = unbound(stmt, var, &object.allowed, program) {
                bound.insert(at);
                if first_bind.is_none() {
                    first_bind = Some(j);
                }
            }
            tree::own_exprs_mut(stmt, &mut |e| {
                through::hand_variables(e, var, &hoisted, head, object.project);
                through::read_through(e, &deref);
                read_fields(e, var, &held, &values);
                widths::read(e, var, &shaped);
            });
            for nested in tree::nested_mut(stmt) {
                work.extend(nested);
            }
        }
    }
    gone.sort_unstable();
    for j in gone.iter().rev() {
        list.remove(*j);
    }
    // Every statement gone stood in the run, before any lambda was bound.
    let first_bind = first_bind.map(|j| j.saturating_sub(gone.len()));
    let mut made: Vec<tree::Stmt> = Vec::new();
    // What the making builds before a field is given it, in the order it builds it.
    let mut building: Vec<Stmt> = Vec::new();
    for part in parts {
        let (offset, mut value, shape) = match part {
            Part::Skip => continue,
            Part::Other(s) => {
                building.push(s);
                continue;
            }
            Part::Field(offset, value, shape) => (offset, value, shape),
        };
        made.extend(regrouped(std::mem::take(&mut building)));
        let local = match shape {
            Some(_) => shaped.get(&offset).map(|(local, _)| local),
            None => hoisted.get(&offset),
        };
        if let Some(local) = local {
            read_fields(&mut value, var, &held, &values);
            widths::read(&mut value, var, &shaped);
            made.push(tree::Stmt::Simple(Stmt::Assign {
                target: *local,
                value: match shape {
                    Some(shape) => shape.stored(value),
                    None => value,
                },
            }));
        }
    }
    made.extend(regrouped(building));
    for (local, info) in &declared {
        let set = made.iter().any(|stmt| {
            matches!(stmt, tree::Stmt::Simple(Stmt::Assign { target, .. }) if target == local)
        });
        // A field starts as zero: so does its variable where something may read it first.
        if !set && (labelled || !assigned_first(list, after, *local, first_bind)) {
            // Zero of a reference's kind is the null reference.
            let kind = match reference(&info.kind) {
                true => Kind::Pointer,
                false => info.kind.clone(),
            };
            let zero = match shaped.values().find(|(held, _)| held == local) {
                Some((_, shape)) => shape.zero(&kind),
                None => Expr::Const(Const { bits: 0, kind }),
            };
            made.push(tree::Stmt::Simple(Stmt::Assign {
                target: *local,
                value: zero,
            }));
        }
    }
    let mut tail = list.split_off(after);
    through::unpointed(&mut tail, var, &pointing);
    list.truncate(i);
    list.extend(made);
    list.extend(tail);
    held.extend(shaped.iter().map(|(offset, (local, _))| (*offset, *local)));
    Some(Captured {
        held,
        hoisted: hoisted.keys().chain(shaped.keys()).copied().collect(),
        shapes: shaped
            .iter()
            .map(|(offset, (_, shape))| (*offset, *shape))
            .collect(),
        declared,
        bound,
        pointers: pointing.keys().copied().collect(),
    })
}

/// A statement of a closure object's making: a store to one of its fields, one that builds what a field is given, or a trivial empty constructor call that goes.
enum Part {
    Field(u32, Expr, Option<Shape>),
    Other(Stmt),
    Skip,
}

/// Whether a statement assigns, reads or takes the address of `var`.
fn names_var(s: &Stmt, var: Var) -> bool {
    let mut found = s.targets().contains(&var);
    s.each_expr(&mut |top| found |= reads(top, var));
    found
}

/// What a making built before a field is given it, as the group it is read as where it makes an object or an array first: the printer writes it where the field's variable is given it.
fn regrouped(stmts: Vec<Stmt>) -> Vec<tree::Stmt> {
    let kind = match stmts.first() {
        Some(Stmt::Assign { value, .. }) => match underneath(value) {
            Expr::NewObject(_) => Some(tree::Group::Construct),
            Expr::NewArray { .. } => Some(tree::Group::Collection),
            _ => None,
        },
        _ => None,
    };
    match kind {
        Some(kind) => vec![tree::Stmt::Sugar(Box::new(tree::Sugar::Group {
            kind,
            parts: stmts,
        }))],
        None => stmts.into_iter().map(tree::Stmt::Simple).collect(),
    }
}

/// Whether the first statement of `list` from `from` on that names `var` assigns it a value that does not read it, and stands before `bind` where that is given.
fn assigned_first(list: &[tree::Stmt], from: usize, var: Var, bind: Option<usize>) -> bool {
    let rest = list.get(from..).unwrap_or_default();
    let Some(at) = (rest.iter()).position(|stmt| mentioned(std::slice::from_ref(stmt), var)) else {
        return false;
    };
    let assigns = match rest.get(at) {
        Some(tree::Stmt::Simple(Stmt::Assign { target, value })) => {
            *target == var && !reads(value, var)
        }
        _ => false,
    };
    assigns && bind.is_none_or(|bind| from.saturating_add(at) < bind)
}

/// Whether `e` reads `var` or takes its address.
fn reads(e: &Expr, var: Var) -> bool {
    let mut found = false;
    e.walk(&mut |e| {
        found |= matches!(e, Expr::Var(v) | Expr::AddrOf { var: v, .. } if *v == var);
    });
    found
}

/// The offset and the value of a store of a whole cell to a field of `object`.
fn field_store(s: &Stmt, object: Var) -> Option<(u32, &Expr)> {
    let Stmt::Store {
        kind: StoreKind::U64 | StoreKind::Ref,
        addr,
        offset,
        value,
    } = s
    else {
        return None;
    };
    (*underneath(addr) == Expr::Var(object)).then_some((*offset, value))
}

/// The offset of the field of `object` a load of a whole cell reads.
fn field_load(e: &Expr, object: Var) -> Option<u32> {
    match e {
        Expr::Load {
            ty: Scalar::U64 | Scalar::I64,
            addr,
            offset,
        } if *underneath(addr) == Expr::Var(object) => Some(*offset),
        _ => None,
    }
}

/// Reads each store of a whole cell to a field of `object` that `hoisted` gives a variable, among what `stmt` holds itself, as the assignment of that variable.
// The field is the variable: nothing else reaches the object, so the two hold the same bits. A
// field's group around what is now an assignment is that assignment.
fn assign_fields(stmt: &mut tree::Stmt, object: Var, hoisted: &BTreeMap<u32, Var>) {
    if hoisted.is_empty() {
        return;
    }
    let target_of = |s: &Stmt| {
        let (offset, _) = field_store(s, object)?;
        hoisted.get(&offset).map(|var| (*var, None))
    };
    through::assign_where(stmt, &target_of);
}

/// Binds the delegate `stmt` makes to nothing where it is bound to `object` and to a lambda of `allowed`, and says which lambda.
// The lambda is written in place, so what it is bound to is written nowhere.
fn unbound(
    stmt: &mut tree::Stmt,
    object: Var,
    allowed: &BTreeSet<u32>,
    program: u32,
) -> Option<u32> {
    let tree::Stmt::Sugar(sugar) = stmt else {
        return None;
    };
    let tree::Sugar::Group {
        kind: tree::Group::Delegate,
        parts,
    } = &mut **sugar
    else {
        return None;
    };
    let [Stmt::Assign { target, value }, Stmt::Eval(call)] = parts.as_mut_slice() else {
        return None;
    };
    if !matches!(underneath(value), Expr::NewObject(_)) {
        return None;
    }
    let delegate = *target;
    let mut call = call;
    while let Expr::Sugar { e: inner, .. } = call {
        call = &mut **inner;
    }
    let Expr::Call { args, .. } = call else {
        return None;
    };
    let [made, held, Expr::Sugar {
        kind: ExprSugar::Lambda,
        e: function,
    }] = args.as_mut_slice()
    else {
        return None;
    };
    let Expr::FunctionRef { program: of, at } = &**function else {
        return None;
    };
    let at = *at;
    let ours = *of == program
        && allowed.contains(&at)
        && *underneath(made) == Expr::Var(delegate)
        && *underneath(held) == Expr::Var(object);
    if !ours {
        return None;
    }
    *held = Expr::Const(Const::i32(0));
    Some(at)
}

/// Reads each whole cell of a field of `object` that `held` gives a variable as that variable.
// A whole cell stored and a whole cell read are the same bits; any other width is left, and so
// is the object it reads.
fn read_fields(top: &mut Expr, object: Var, held: &BTreeMap<u32, Var>, values: &BTreeSet<Var>) {
    top.walk_mut(&mut |e| {
        let read = match &*e {
            Expr::Load {
                ty: Scalar::U64 | Scalar::I64,
                addr,
                offset,
            } if *underneath(addr) == Expr::Var(object) => held.get(offset).copied(),
            _ => None,
        };
        if let Some(var) = read {
            *e = Expr::Var(var);
        }
    });
    // A field's reading around what is now a variable.
    top.walk_mut(&mut |e| {
        let alone = match &*e {
            Expr::Sugar {
                kind: ExprSugar::Field { .. },
                e: inner,
            } => match &**inner {
                Expr::Var(var) if values.contains(var) => Some(*var),
                _ => None,
            },
            _ => None,
        };
        if let Some(var) = alone {
            *e = Expr::Var(var);
        }
    });
}

/// `read` with each variable of a lambda named as `bodies` writes that lambda, where it does.
fn relabeled(read: &[Given], bodies: &BTreeMap<u32, tree::Function>) -> Vec<Given> {
    let mut read = read.to_vec();
    for one in &mut read {
        let written =
            (one.from).and_then(|(at, var)| bodies.get(&at).map(|body| label(&body.head, var)));
        if let Some(name) = written {
            one.name = name;
        }
    }
    read
}

/// What a field given an enclosing lambda's own object is read through: what each lambda's binder reads its fields as, and each lambda that binds an object read away as it is then written.
struct Chains<'c> {
    given: &'c BTreeMap<u32, Vec<Given>>,
    binders: &'c BTreeMap<u32, (Method, BTreeSet<u32>)>,
    /// Each lambda as it is written where it is bound once its object is read away.
    bodies: &'c BTreeMap<u32, tree::Function>,
    /// What says which calls a field's address may be handed to.
    project: &'c Project,
}

/// A field reached through one or more enclosing closure objects: the chain of pointer field
/// offsets followed by the leaf field offset.
type ChainKey = (Vec<u32>, u32);
/// A chained field's target variable, optional non-cell shape, and whether it is hoisted (mutable).
type ChainEntry = (Var, Option<Shape>, bool);

/// One flattened chained capture with the variable names of enclosing lambdas that would shadow it.
struct Chained {
    key: ChainKey,
    given: Given,
    hidden_by: BTreeSet<String>,
}

/// `body` as it is written where it is bound once its object is read away: each field `given` names read as a variable of that name, a parameter past the body's own, and each field of a field given an enclosing lambda's object (recursively up to [`CHAIN_DEPTH`] levels) as what that lambda's binder reads it as; `None` where the body reads its object otherwise.
// ⚠ A variable of the body's own that goes by the name of one it now reads would hide it: it is
// written under its name followed by the body's offset. One of an enclosing lambda's own between
// the defining scope and this body would hide what is read through that object, and refuses it.
fn read_in_place(
    body: &tree::Function,
    given: &[Given],
    chains: &Chains<'_>,
) -> Option<tree::Function> {
    const RECEIVER: Var = Var::Param(0);
    let mut f = body.clone();
    // The fields read through one or more enclosing lambda objects, each with the names of
    // intermediate enclosing lambdas' own variables that would shadow it.
    let mut through: Vec<Chained> = Vec::new();
    let mut all_hiding: BTreeSet<String> = BTreeSet::new();
    type ChainFrame = (Vec<u32>, u32, BTreeSet<String>, BTreeSet<u32>);
    let mut chain_stack: Vec<ChainFrame> = Vec::new();
    for one in given {
        if let Some(lambda) = one.chain {
            let mut visited = BTreeSet::new();
            visited.insert(f.head.at);
            chain_stack.push((vec![one.offset], lambda, BTreeSet::new(), visited));
        }
    }
    while let Some((path, lambda, hiding_here, mut visited)) = chain_stack.pop() {
        if path.len() > CHAIN_DEPTH || !visited.insert(lambda) {
            return None;
        }
        // The enclosing lambda as it is written: its own variables but those it is given.
        let written = match chains.bodies.get(&lambda) {
            Some(body) => body,
            None => &(chains.binders.get(&lambda))?.0.function,
        };
        let head = &written.head;
        let own_names: BTreeSet<String> = own_vars(written)
            .into_iter()
            .filter(|var| !matches!(var, Var::Param(n) if *n >= head.params))
            .map(|var| label(head, var))
            .collect();
        all_hiding.extend(own_names.iter().cloned());
        let outer_given = relabeled(chains.given.get(&lambda)?, chains.bodies);
        for outer in outer_given {
            if let Some(next_lambda) = outer.chain {
                let mut next_path = path.clone();
                next_path.push(outer.offset);
                let mut next_hiding = hiding_here.clone();
                next_hiding.extend(own_names.iter().cloned());
                chain_stack.push((next_path, next_lambda, next_hiding, visited.clone()));
            } else {
                let mut hidden_by = hiding_here.clone();
                // A variable defined by `lambda` itself is not hidden by `lambda`'s own variables;
                // one from further out is.
                if !outer.from.is_some_and(|(from_at, _)| from_at == lambda) {
                    hidden_by.extend(own_names.iter().cloned());
                }
                through.push(Chained {
                    key: (path.clone(), outer.offset),
                    given: outer,
                    hidden_by,
                });
            }
        }
    }
    let mut held: BTreeMap<u32, Var> = BTreeMap::new();
    // ⚠ Only a field that is a variable of its own may be written: one read as the variable it
    // was given keeps the value it was given.
    let mut hoisted: BTreeMap<u32, Var> = BTreeMap::new();
    let mut read_through: BTreeMap<ChainKey, ChainEntry> = BTreeMap::new();
    let mut shaped: BTreeMap<u32, (Var, Shape)> = BTreeMap::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut by_name: BTreeMap<String, (Var, Given)> = BTreeMap::new();
    let mut next = f.head.params;
    let direct = given.iter().filter(|one| one.chain.is_none());
    let chained = through
        .iter()
        .map(|ch| (Some((&ch.key, &ch.hidden_by)), &ch.given));
    for (at, one) in direct.map(|one| (None, one)).chain(chained) {
        if let Some((_, hidden_by)) = at {
            if hidden_by.contains(&one.name) {
                return None;
            }
        }
        let var = match by_name.get(&one.name) {
            Some((existing, prev))
                if prev.info == one.info
                    && prev.shape == one.shape
                    && prev.hoisted == one.hoisted
                    && prev.from == one.from =>
            {
                *existing
            }
            Some(_) => return None,
            None => {
                let var = Var::Param(next);
                next = next.checked_add(1)?;
                let taken = f.head.vars.contains_key(&var) || mentioned(&f.body, var);
                if taken {
                    return None;
                }
                names.insert(one.name.clone());
                by_name.insert(one.name.clone(), (var, one.clone()));
                let info = VarInfo {
                    name: Some(one.name.clone()),
                    ..one.info.clone()
                };
                f.head.vars.insert(var, info);
                var
            }
        };
        match at {
            Some((key, _)) => {
                read_through.insert(key.clone(), (var, one.shape, one.hoisted));
            }
            None => match one.shape {
                Some(shape) => {
                    shaped.insert(one.offset, (var, shape));
                }
                None => {
                    held.insert(one.offset, var);
                    if one.hoisted {
                        hoisted.insert(one.offset, var);
                    }
                }
            },
        }
    }
    let mut values: BTreeSet<Var> = held.values().copied().collect();
    values.extend(read_through.values().map(|(var, ..)| *var));
    values.extend(shaped.values().map(|(var, _)| *var));
    let head = f.head.clone();
    {
        // An explicit stack: a body nests as deep as its listing does.
        let mut work: Vec<&mut Vec<tree::Stmt>> = vec![&mut f.body];
        while let Some(list) = work.pop() {
            for stmt in list {
                assign_chained(stmt, RECEIVER, &read_through);
                assign_fields(stmt, RECEIVER, &hoisted);
                widths::assign(stmt, RECEIVER, &shaped);
                tree::own_exprs_mut(stmt, &mut |top| {
                    through::hand_variables(top, RECEIVER, &hoisted, &head, chains.project);
                    read_chained(top, RECEIVER, &read_through);
                    read_fields(top, RECEIVER, &held, &values);
                    widths::read(top, RECEIVER, &shaped);
                    widths::unwrapped(top, &values);
                });
                work.extend(tree::nested_mut(stmt));
            }
        }
    }
    if mentioned(&f.body, RECEIVER) {
        return None;
    }
    let own: BTreeSet<Var> = own_vars(&f)
        .into_iter()
        .filter(|var| !values.contains(var))
        .collect();
    let spoken: BTreeSet<String> = own.iter().map(|var| label(&f.head, *var)).collect();
    for var in own {
        let name = label(&f.head, var);
        if !names.contains(&name) {
            continue;
        }
        let renamed = format!("{name}_{:06X}", f.head.at);
        if names.contains(&renamed) || spoken.contains(&renamed) || all_hiding.contains(&renamed) {
            return None;
        }
        let info = f
            .head
            .vars
            .entry(var)
            .or_insert_with(|| VarInfo::new(Width::Cell));
        info.name = Some(renamed);
    }
    closures::inline(&f)?;
    Some(f)
}

/// The non-empty chain of pointer field offsets walked from `object` to reach `addr`, outermost first.
fn chain_path(mut addr: &Expr, object: Var) -> Option<Vec<u32>> {
    let mut rev = Vec::new();
    for _ in 0..=CHAIN_DEPTH {
        match underneath(addr) {
            Expr::Var(var) if *var == object => {
                if rev.is_empty() {
                    return None;
                }
                rev.reverse();
                return Some(rev);
            }
            Expr::Load {
                ty: Scalar::U64 | Scalar::I64,
                addr: inner,
                offset,
            } => {
                rev.push(*offset);
                addr = inner;
            }
            _ => return None,
        }
    }
    None
}

/// Rewrites stores, steps and whole clears through a chain of enclosing closure objects onto
/// hoisted (mutable) outer variables as direct assignments of those variables.
fn assign_chained(stmt: &mut tree::Stmt, object: Var, through: &BTreeMap<ChainKey, ChainEntry>) {
    if !through.values().any(|(_, _, hoisted)| *hoisted) {
        return;
    }
    let target_of = |s: &Stmt| -> Option<(Var, Option<Shape>)> {
        match s {
            Stmt::Store {
                kind, addr, offset, ..
            } => {
                let path = chain_path(addr, object)?;
                let (var, shape, hoisted) = through.get(&(path, *offset))?;
                if !*hoisted {
                    return None;
                }
                match shape {
                    None if matches!(kind, StoreKind::U64 | StoreKind::Ref) => Some((*var, None)),
                    Some(shape) if shape.bytes() == kind.bytes() => Some((*var, Some(*shape))),
                    _ => None,
                }
            }
            Stmt::StoreBytes {
                addr,
                offset,
                bytes,
                ..
            } if *bytes == 12 || bytes.is_multiple_of(8) => {
                let path = chain_path(addr, object)?;
                let (var, shape, hoisted) = through.get(&(path, *offset))?;
                let shape = (*hoisted).then_some(*shape).flatten()?;
                (shape.bytes() == *bytes).then_some((*var, Some(shape)))
            }
            Stmt::StepI32 { addr, offset, down } => {
                let path = chain_path(addr, object)?;
                let (var, shape, hoisted) = through.get(&(path, *offset))?;
                let shape = (*hoisted).then_some(*shape).flatten()?;
                shape.stepped(*var, *down)?;
                Some((*var, Some(shape)))
            }
            _ => None,
        }
    };
    through::assign_where(stmt, &target_of);
    let zero_one = |s: &mut Stmt| {
        let Stmt::ZeroBytes { addr, bytes } = s else {
            return;
        };
        let Expr::ByteOffset { addr: base, offset } = underneath(addr) else {
            return;
        };
        let Expr::Const(c) = &**offset else {
            return;
        };
        let Ok(off) = u32::try_from(c.bits) else {
            return;
        };
        let Some(path) = chain_path(base, object) else {
            return;
        };
        let Some((var, Some(shape @ (Shape::Bytes12 | Shape::Cells(_))), true)) =
            through.get(&(path, off))
        else {
            return;
        };
        if shape.bytes() == *bytes {
            *s = Stmt::Assign {
                target: *var,
                value: Expr::ZeroSlots(shape.slots()),
            };
        }
    };
    match stmt {
        tree::Stmt::Simple(s) => zero_one(s),
        tree::Stmt::For { init, step, .. } => {
            for s in [init, step].into_iter().flatten() {
                zero_one(s);
            }
        }
        tree::Stmt::Sugar(sugar) => {
            for s in sugar.parts_mut().simples {
                zero_one(s);
            }
        }
        _ => {}
    }
    let lone = match stmt {
        tree::Stmt::Sugar(sugar) => match &mut **sugar {
            tree::Sugar::Group {
                kind: tree::Group::Field { .. },
                parts,
            } if matches!(parts.as_slice(), [Stmt::Assign { .. }]) => parts.pop(),
            _ => None,
        },
        _ => None,
    };
    if let Some(s) = lone {
        *stmt = tree::Stmt::Simple(s);
    }
}

/// Reads each load of a field reached through one or more enclosing closure objects in `through` as that variable, within the field's shape where it has one.
fn read_chained(top: &mut Expr, object: Var, through: &BTreeMap<ChainKey, ChainEntry>) {
    if through.is_empty() {
        return;
    }
    top.walk_mut(&mut |e| {
        let read = match &*e {
            Expr::Load { ty, addr, offset } => chain_path(addr, object).and_then(|path| {
                let shaped: BTreeMap<u32, (Var, Shape)> = through
                    .iter()
                    .filter(|((p, _), _)| *p == path)
                    .filter_map(|((_, at), (var, shape, _))| {
                        shape.map(|shape| (*at, (*var, shape)))
                    })
                    .collect();
                match through.get(&(path, *offset)) {
                    Some((var, None, _)) if matches!(ty, Scalar::U64 | Scalar::I64) => {
                        Some(Expr::Var(*var))
                    }
                    Some((_, None, _)) => None,
                    _ => widths::part(&shaped, *ty, *offset),
                }
            }),
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } => chain_path(addr, object).and_then(|path| match through.get(&(path, *offset)) {
                Some((var, Some(shape @ (Shape::Bytes12 | Shape::Cells(_))), _))
                    if *bytes == shape.bytes() =>
                {
                    Some(Expr::Var(*var))
                }
                _ => None,
            }),
            _ => None,
        };
        if let Some(read) = read {
            *e = read;
        }
    });
}

/// `e` under its source readings and its casts to a whole cell, which change no bit of what it holds.
pub(super) fn underneath(e: &Expr) -> &Expr {
    let mut e = e;
    while let Expr::Sugar { e: inner, .. }
    | Expr::Cast {
        to: Scalar::I64 | Scalar::U64,
        e: inner,
    } = e
    {
        e = &**inner;
    }
    e
}

/// What a delegate is bound to and the offset of the function bound, where `parts` are a delegate made and bound to a function of `program` that is read as a lambda's body.
pub(super) fn bound_lambda(parts: &[Stmt], program: u32) -> Option<(&Expr, u32)> {
    let [Stmt::Assign { target, value }, Stmt::Eval(call)] = parts else {
        return None;
    };
    if !matches!(underneath(value), Expr::NewObject(_)) {
        return None;
    }
    let Expr::Call { args, .. } = underneath(call) else {
        return None;
    };
    let [object, held, Expr::Sugar {
        kind: ExprSugar::Lambda,
        e: function,
    }] = args.as_slice()
    else {
        return None;
    };
    let Expr::FunctionRef { program: of, at } = &**function else {
        return None;
    };
    let made = *underneath(object) == Expr::Var(*target);
    (made && *of == program).then_some((held, *at))
}

/// The name a variable of a function is written under where no class gives it a word of its own.
pub(super) fn label(head: &Head, var: Var) -> String {
    match head.vars.get(&var).and_then(|info| info.name.as_deref()) {
        Some(name) => name.to_owned(),
        None => var.to_string(),
    }
}

/// Whether `body`, written as a lambda in `binder` where it is bound to `held`, reads the object it was bound to and no other.
// ⚠ In place the body names the binder's variable where it named its own first parameter. That
// variable must hold one object for as long as the function runs, and nothing of the body may
// go by its name.
pub(super) fn reads_as_bound(binder: &tree::Function, held: &Expr, body: &tree::Function) -> bool {
    let mut mentioned: BTreeSet<Var> = (1..body.head.params).map(Var::Param).collect();
    tree::each_simple(&body.body, &mut |s| {
        mentioned.extend(s.targets().iter().copied())
    });
    tree::each_expr(&body.body, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                mentioned.insert(*var);
            }
        });
    });
    let reads = mentioned.remove(&Var::Param(0));
    let object = match underneath(held) {
        Expr::Var(object @ (Var::Local(_) | Var::Value { .. } | Var::Stack { .. })) => Some(object),
        _ => None,
    };
    // A body that never reads its object says nothing of what it was bound to: only its own
    // variables must not go by the name of the variable it is given to.
    if !reads {
        let text = object.map(|object| label(&binder.head, *object));
        return mentioned
            .iter()
            .all(|var| Some(label(&body.head, *var)) != text);
    }
    let Some(object) = object else {
        return false;
    };
    let (mut assigned, mut addressed) = (0usize, false);
    tree::each_simple(&binder.body, &mut |s| {
        assigned += s
            .targets()
            .iter()
            .filter(|target| *target == object)
            .count();
    });
    tree::each_expr(&binder.body, &mut |top| {
        top.walk(&mut |e| {
            addressed |= matches!(e, Expr::AddrOf { var, .. } if var == object);
        });
    });
    let text = label(&binder.head, *object);
    let own = |var: &Var| label(&body.head, *var) != text;
    assigned == 1 && !addressed && mentioned.iter().all(own)
}

/// The lambdas of `bodies` that `binder` binds and whose bodies are written where it binds them, by offset.
// ⚠ Only a statement every setting of the passes writes is read: a construct may leave some of
// what it holds unwritten, and a body counted here is written nowhere else.
pub(crate) fn bound_in_place(
    binder: &tree::Function,
    bodies: &Lambdas<'_>,
    cx: &Context<'_>,
) -> BTreeSet<u32> {
    bound_in_place_by(binder, bodies, cx, true)
}

/// The lambdas of a unit whose bodies are written where they are bound and left out of their closure class, by offset: each bound, at every place the unit names it, by a binder that writes it in place there.
// ⚠ A body written in place is written nowhere else, so every mention of it must be such a
// binding; a helper the compiler copied into two places binds its lambda at each. Another program
// names a function of a program it imports: in a program the project holds and another imports, a
// body the project says another program may reach stays a member.
pub(crate) fn in_place_of<'u>(unit: &'u Unit, cx: &Context<'_>) -> Lambdas<'u> {
    let mut bodies = Lambdas::new();
    if !(cx.options.on(Pass::Lambdas) && cx.options.on(Pass::Delegates)) {
        return bodies;
    }
    let mut all: Vec<&'u Method> = unit.functions.iter().collect();
    let mut made: Vec<&'u Method> = Vec::new();
    let mut open: Vec<&'u Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        all.extend(&class.methods);
        if class.kind == ClassKind::Closure {
            made.extend(class.methods.iter().filter(|m| m.role == Role::Lambda));
        }
        open.extend(&class.nested);
    }
    if made.is_empty() {
        return bodies;
    }
    // How often the unit names each of its functions: a call, or a reference bound or kept.
    let mut named: BTreeMap<u32, u32> = BTreeMap::new();
    for method in &all {
        tree::each_expr(&method.function.body, &mut |top| {
            top.walk(&mut |e| match e {
                Expr::FunctionRef { program, at } if *program == unit.program => {
                    *named
                        .entry(*at & crate::gta6::script::ir::FUNCTION_OFFSET)
                        .or_default() += 1;
                }
                Expr::Call {
                    callee: Callee::Local { at, .. },
                    ..
                } => *named.entry(*at).or_default() += 1,
                _ => {}
            });
        });
    }
    let imported =
        cx.project.programs.contains_key(&unit.program) && !unimported(unit.program, cx.project);
    let mut candidates = Lambdas::new();
    for method in made {
        let body = &method.function;
        let at = body.head.at;
        let outside = imported
            && cx
                .project
                .reached_from_outside(FunctionKey::new(unit.program, at));
        if !method.is_async && !outside && closures::inline(body).is_some() {
            candidates.insert(at, body);
        }
    }
    // Each body with the binding sites that write it in place.
    let mut sites: BTreeMap<u32, u32> = BTreeMap::new();
    for binder in &all {
        for (at, count) in bound_in_place_counts(&binder.function, &candidates, cx) {
            *sites.entry(at).or_default() += count;
        }
    }
    let copied_cap = if cx.options.on(Pass::ClosureBodies) {
        COPIED
    } else {
        2
    };
    // ⚠ A block written at each place would be the copy the compiler made of its helper: only a
    // body of one value, or of `copied_cap` statements at most, is written at more than one.
    for (at, times) in sites {
        let Some(body) = candidates.get(&at).copied() else {
            continue;
        };
        let fits = match closures::inline(body) {
            Some(closures::Inline::Value(_)) => true,
            Some(closures::Inline::Block(stmts)) => written_statements(stmts) <= copied_cap,
            None => false,
        };
        if named.get(&at) == Some(&times) && (times == 1 || fits) {
            bodies.insert(at, body);
        }
    }
    bodies
}

/// The statements a block is written with: each of its own, a branch, a loop and a `return` among them, and each nested in one.
fn written_statements(body: &[tree::Stmt]) -> usize {
    let mut count = 0usize;
    // An explicit stack: a body nests as deep as its listing does.
    let mut work: Vec<&[tree::Stmt]> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            count = count.saturating_add(1);
            match stmt {
                tree::Stmt::If { then, els, .. } => work.extend([then.as_slice(), els.as_slice()]),
                tree::Stmt::While { body, .. }
                | tree::Stmt::DoWhile { body, .. }
                | tree::Stmt::For { body, .. } => work.push(body.as_slice()),
                tree::Stmt::Switch { cases, .. } => {
                    work.extend(cases.iter().map(|case| case.body.as_slice()));
                }
                tree::Stmt::Sugar(sugar) => {
                    let parts = sugar.parts();
                    count = count.saturating_add(parts.simples.len().saturating_sub(1));
                    work.extend(parts.bodies);
                }
                _ => {}
            }
        }
    }
    count
}

/// [`bound_in_place`] where only the options are at hand: no list and no project decides it.
pub(crate) fn bound_in_place_with(
    binder: &tree::Function,
    bodies: &Lambdas<'_>,
    options: Options,
) -> BTreeSet<u32> {
    let names = Names::default();
    bound_in_place(
        binder,
        bodies,
        &Context::new(&names, Project::empty(), options),
    )
}

/// [`bound_in_place`], returning how many binding sites in `binder` bind each in-place lambda.
fn bound_in_place_counts(
    binder: &tree::Function,
    bodies: &Lambdas<'_>,
    cx: &Context<'_>,
) -> BTreeMap<u32, u32> {
    bound_in_place_counts_by(binder, bodies, cx, true)
}

/// [`bound_in_place`], asking where `named` that the body reads its object by the name of the binder's variable, and no own variable of it goes by that name.
// ⚠ Unasked only for a body whose class is hidden: there it names no object at all.
fn bound_in_place_by(
    binder: &tree::Function,
    bodies: &Lambdas<'_>,
    cx: &Context<'_>,
    named: bool,
) -> BTreeSet<u32> {
    bound_in_place_counts_by(binder, bodies, cx, named)
        .into_keys()
        .collect()
}

/// [`bound_in_place_counts`], optionally skipping the receiver-name check when `named` is false.
fn bound_in_place_counts_by(
    binder: &tree::Function,
    bodies: &Lambdas<'_>,
    cx: &Context<'_>,
    named: bool,
) -> BTreeMap<u32, u32> {
    let mut counts: BTreeMap<u32, u32> = BTreeMap::new();
    let on =
        true_csharp(&cx.options) && cx.options.on(Pass::Delegates) && cx.options.on(Pass::Lambdas);
    if !on || bodies.is_empty() || binder.head.incomplete.is_some() {
        return counts;
    }
    let closure_bodies = cx.options.on(Pass::ClosureBodies);
    let steady = closures::inlinable_sites(binder, closure_bodies, closure_bodies);
    if steady.is_empty() {
        return counts;
    }
    // An explicit stack: a body nests as deep as its listing does.
    let mut work: Vec<&[tree::Stmt]> = vec![binder.body.as_slice()];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                tree::Stmt::If { then, els, .. } => {
                    work.extend([then.as_slice(), els.as_slice()]);
                }
                tree::Stmt::While { body, .. }
                | tree::Stmt::DoWhile { body, .. }
                | tree::Stmt::For { body, .. } => work.push(body.as_slice()),
                tree::Stmt::Switch { cases, .. } => {
                    work.extend(cases.iter().map(|case| case.body.as_slice()));
                }
                tree::Stmt::Sugar(sugar) => {
                    let tree::Sugar::Group {
                        kind: tree::Group::Delegate,
                        parts,
                    } = &**sugar
                    else {
                        work.extend(written_bodies(sugar));
                        continue;
                    };
                    let Some((held, at)) = bound_lambda(parts, binder.head.program) else {
                        continue;
                    };
                    let Some(body) = bodies.get(&at).copied() else {
                        continue;
                    };
                    if steady.contains_key(&at) && (!named || reads_as_bound(binder, held, body)) {
                        *counts.entry(at).or_default() += 1;
                    }
                }
                _ => {}
            }
        }
    }
    counts
}

/// The bodies of a construct that every form of it writes as statements: written as itself where its pass is on, as the statements it stands for where it is not.
// ⚠ None of what is left out where a construct is written as itself: an `await`'s suspension,
// the arms of a kept delegate, the exit of a `using`, and what is hidden; nor the handlers of a
// `try`, which the statements it stands for drop.
fn written_bodies(sugar: &tree::Sugar) -> Vec<&[tree::Stmt]> {
    match sugar {
        tree::Sugar::Foreach { body, after, .. } => vec![body.as_slice(), after.as_slice()],
        tree::Sugar::InlinedForeach { body, .. } => vec![body.as_slice()],
        tree::Sugar::Inlined { helper, rest, .. } => vec![helper.as_slice(), rest.as_slice()],
        tree::Sugar::Tail { tail, .. } => vec![tail.as_slice()],
        tree::Sugar::Guarded { body, .. } => vec![body.as_slice()],
        tree::Sugar::Try { body, finally, .. } => vec![body.as_slice(), finally.as_slice()],
        tree::Sugar::SwitchOn { arms, default } => {
            let mut all: Vec<&[tree::Stmt]> = arms.iter().map(|arm| arm.body.as_slice()).collect();
            all.push(default.as_slice());
            all
        }
        _ => Vec::new(),
    }
}

/// Whether evaluating `e` calls or makes anything.
fn effects(e: &Expr) -> bool {
    let mut found = false;
    e.walk(&mut |node| {
        found |= matches!(
            node,
            Expr::Call { .. } | Expr::NewObject(_) | Expr::NewArray { .. }
        );
    });
    found
}

/// Whether the function of `program` at `at` is a member its program writes as `func_X` in a class, which the code of `here` names by that name alone: `here` imports `program`, the project proves it a member that takes a receiver, no list names it, and no other function of `here` or of a program it imports stands at that offset.
// ⚠ `x.func_X` names a member of what `x` holds: a function its program writes free is none. The
// name is all a method group says of the function, and one this program could mean otherwise
// reads as that other function.
pub(crate) fn bare_elsewhere(
    project: &Project,
    names: &Names,
    options: &Options,
    here: u32,
    program: u32,
    at: u32,
) -> bool {
    let at = at & crate::gta6::script::ir::FUNCTION_OFFSET;
    let Some(info) = project.programs.get(&here) else {
        return false;
    };
    let key = FunctionKey::new(program, at);
    let member = (project.members.get(&key)).is_some_and(|member| {
        member.owner != TypeKey(0) && !member.is_static && member.role != Role::Constructor
    });
    let imports = info.imports.iter().map(|import| import.program);
    let imported = imports.clone().any(|of| of == program);
    let mut others = std::iter::once(here)
        .chain(imports)
        .filter(|of| *of != program);
    let alone = others.all(|of| !project.signatures.contains_key(&FunctionKey::new(of, at)));
    let classes = options.on(Pass::Classes) && options.on(Pass::ClosureBodies);
    classes && member && imported && alone && names.function(key).is_none()
}

impl Writer<'_> {
    /// The method group a delegate made of `function` and bound to `bound` reads as: `x.Name` for a slot of what it is bound to; a function of another program alone where it is bound to nothing.
    // `None` for a function of this program, which the delegate's own form writes, and for
    // anything else. ⚠ The code reads a slot's receiver once for the target and once for the
    // slot, and the group once: the two must be one value, read with nothing called.
    pub(super) fn method_group(&mut self, bound: &Expr, function: &Expr) -> Option<String> {
        if !(self.sharp && self.options.on(Pass::Delegates)) {
            return None;
        }
        match underneath(function) {
            Expr::VirtualFunctionRef { receiver, ty, slot } => {
                let held = underneath(bound);
                if held != underneath(receiver) || is_zero(held) || effects(held) {
                    return None;
                }
                let named = TypeKey::of(ty).and_then(|key| self.method_name(key, *slot));
                let name = named.map_or_else(|| format!("Method_{slot}"), str::to_owned);
                Some(format!("{}.{name}", self.expr(bits(bound), POSTFIX)))
            }
            // ⚠ Another program's function bound to an object reads as `x.func_X` only where its
            // program writes it a member and no other function this program sees goes by that
            // name: else the delegate stays a `new`.
            Expr::FunctionRef { program, at } if *program != self.head.program => {
                if is_zero(bound) {
                    return Some(self.function_ref(*program, *at));
                }
                let here = self.head.program;
                if !bare_elsewhere(self.project, self.names, &self.options, here, *program, *at) {
                    return None;
                }
                let name = format!("func_{:06X}", at & crate::gta6::script::ir::FUNCTION_OFFSET);
                Some(format!("{}.{name}", self.expr(bits(bound), POSTFIX)))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "print_lambda_tests.rs"]
mod tests;

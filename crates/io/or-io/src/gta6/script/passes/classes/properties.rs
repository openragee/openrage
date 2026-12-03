//! Properties: the accessors `get_X` and `set_X` of the runtime's types, of a slot and of a
//! script's method, used as `receiver.X` and `receiver.X = value`, and `get_Item` and `set_Item`
//! as `receiver[i]` and `receiver[i] = value`.

// ⚠ A name is the whole proof: a function of any other name is a method, whatever it does.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::class::{Class, Method, Role};
use crate::gta6::script::ir::{
    self, Callee, Expr, ExprSugar, FunctionKey, Head, Kind, Returns, TypeKey, Var, Width,
};
use crate::gta6::script::tree::{self, Stmt};
use crate::gta6::script::{Context, Names, Pass, Project};

use super::{slot_name, whole};
use crate::gta6::script::passes::closures;

/// What the accessor of a property does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accessor {
    Get,
    Set,
}

/// The accessor a function's name says it is and the name of its property: `get_X` gets `X` and `set_X` sets it; the one rule a property is declared and used by.
pub fn accessor(name: &str) -> Option<(Accessor, &str)> {
    let (accessor, property) = match (name.strip_prefix("get_"), name.strip_prefix("set_")) {
        (Some(property), _) => (Accessor::Get, property),
        (_, Some(property)) => (Accessor::Set, property),
        _ => return None,
    };
    let mut chars = property.chars();
    let first = chars.next()?;
    let word = (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    word.then_some((accessor, property))
}

/// Whether the function `head` heads may be written as a setter, whose value is `value`: the name it is declared under is a setter's.
pub(crate) fn may_set(head: &Head, cx: &Context<'_>) -> bool {
    let key = FunctionKey::new(head.program, head.at);
    let slotted = || {
        let member = cx.project.members.get(&key).filter(|m| !m.is_static)?;
        slot_name(cx, member.owner, member.slot?)
    };
    let named = (cx.names.function(key))
        .or_else(slotted)
        .unwrap_or(&head.name);
    accessor(named).is_some_and(|(accessor, _)| accessor == Accessor::Set)
}

/// The types followed up from a slot's type to the one a list names the slot on: no line is that long, and a ring of bases must end.
const MAX_BASES: usize = 64;

/// The accessor and the property a call read as a property's use is written under: a slot by the list's name for it, else the listing's; a script's function by the user's name, else by the listing's where that is an accessor's, else by the list's name for the slot it fills; the runtime's by its own.
// ⚠ The one naming the printer writes a property's use by and the reader reads it by; a direct
// call is read as one by the name its member is declared under, which is the slot's.
pub(crate) fn called_accessor<'a>(
    callee: &'a Callee,
    program: u32,
    names: &'a Names,
    project: &'a Project,
) -> Option<(Accessor, &'a str)> {
    let slot_named = |ty: TypeKey, slot: u32| {
        let mut ty = ty;
        for _ in 0..MAX_BASES {
            if let Some(name) = names.method(ty, slot) {
                return Some(name);
            }
            ty = project.types.get(&ty)?.base?;
        }
        None
    };
    let (key, listed) = match callee {
        Callee::Virtual {
            ty, method, slot, ..
        } => {
            let named = TypeKey::of_name(ty).and_then(|key| slot_named(key, *slot));
            return accessor(named.unwrap_or(method));
        }
        Callee::Builtin { path, .. } => return accessor(path.rsplit('.').next().unwrap_or(path)),
        Callee::Local { at, name } => (FunctionKey::new(program, *at), name.as_str()),
        Callee::Import {
            program, at, name, ..
        } => (FunctionKey::new(*program, *at), name.as_str()),
        Callee::Native { .. } | Callee::Intrinsic { .. } => return None,
    };
    if let Some(named) = names.function(key) {
        return accessor(named);
    }
    let listed = listed.rsplit('.').next().unwrap_or(listed);
    if let Some(found) = accessor(listed) {
        return Some(found);
    }
    let member = project
        .members
        .get(&key)
        .filter(|member| !member.is_static)?;
    accessor(slot_named(member.owner, member.slot?)?)
}

/// Where an expression stands in its statement, as far as a property's use asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stands {
    /// Its value is taken.
    Inside,
    /// It is the whole of a statement that only runs it.
    Alone,
    /// The statement does not say which.
    Unsaid,
}

/// Whether a call of an accessor named `name` is the use of its property or its indexer on the receiver: a getter's whose value is taken or dropped, or a setter's that is a statement of its own.
// ⚠ An accessor takes its receiver first wherever it takes one: no property of the runtime is
// static and takes a value, and a slot is called on its receiver.
// ⚠ `Item` is the one name C# gives an indexer: `get_Item(i)` reads `x[i]`, any other getter
// that takes more than its receiver stays a call.
pub(super) fn shaped(name: &str, args: &[Expr], returns: Option<u32>, stands: Stands) -> bool {
    let Some((accessor, property)) = accessor(name) else {
        return false;
    };
    let indexed = usize::from(property == "Item");
    let shaped = match accessor {
        // A value dropped is given to the discard: `_ = x.P;`. A value taken is one, whatever
        // the call says of its cells.
        Accessor::Get => {
            let yields = match stands {
                Stands::Inside => returns != Some(0),
                Stands::Alone => returns.is_some_and(|n| n > 0),
                Stands::Unsaid => false,
            };
            yields && args.len() == 1 + indexed
        }
        Accessor::Set => stands == Stands::Alone && args.len() == 2 + indexed && returns == Some(0),
    };
    shaped
        && !args
            .first()
            .is_some_and(|receiver| address(receiver) && !value_place(receiver))
}

/// Whether `e` is the address of a whole variable or of a field: the value whose accessor is handed it is that place, `x.P` and `x.f_10.P` as C# writes it.
// ⚠ As the printer writes the place of an address: a field at byte 0 is its base's address.
fn value_place(e: &Expr) -> bool {
    match whole(e) {
        Expr::AddrOf { cell: 0, .. } => true,
        Expr::ByteOffset { offset, .. } => {
            matches!(&**offset, Expr::Const(c) if c.bits > 0 && c.bits <= u64::from(u32::MAX))
        }
        _ => false,
    }
}

/// Whether a call is the use of a runtime type's property on its receiver, by [`shaped`].
pub(super) fn accessed(
    callee: &Callee,
    args: &[Expr],
    returns: Option<u32>,
    stands: Stands,
) -> bool {
    let Callee::Builtin { path, .. } = callee else {
        return false;
    };
    shaped(
        path.rsplit('.').next().unwrap_or(path),
        args,
        returns,
        stands,
    )
}

/// Whether `e` is the address of a place, which is how a value type's accessor is handed its value.
// ⚠ `x.P` of a value would need the printer to write the place and not its address.
fn address(e: &Expr) -> bool {
    match whole(e) {
        Expr::AddrOf { .. } | Expr::ByteOffset { .. } => true,
        Expr::Call {
            callee: Callee::Intrinsic { name, .. },
            ..
        } => name == "array_element_address",
        _ => false,
    }
}

/// Hands `f` each expression at the top of `stmt` with where it stands: in a construct, a value one of its simple statements assigns or stores is taken, and the rest says neither.
pub(super) fn each_standing_mut(stmt: &mut Stmt, f: &mut impl FnMut(&mut Expr, Stands)) {
    let Stmt::Sugar(sugar) = stmt else {
        let root = standing(stmt);
        return tree::own_exprs_mut(stmt, &mut |top| f(top, root));
    };
    let parts = sugar.parts_mut();
    for s in parts.simples {
        let stands = match s {
            ir::Stmt::Eval(_) => Stands::Unsaid,
            _ => Stands::Inside,
        };
        s.each_expr_mut(&mut |top| f(top, stands));
    }
    for e in parts.exprs {
        f(e, Stands::Unsaid);
    }
}

/// Where the expressions at the top of a statement stand: a call that is the whole statement stands alone, a test and a value stored are taken.
// ⚠ A construct's parts and a loop's head may be either, so they say neither.
pub(super) fn standing(stmt: &Stmt) -> Stands {
    match stmt {
        Stmt::Simple(ir::Stmt::Eval(_)) => Stands::Alone,
        Stmt::Simple(ir::Stmt::Assign { .. } | ir::Stmt::Store { .. })
        | Stmt::If { .. }
        | Stmt::While { .. }
        | Stmt::DoWhile { .. }
        | Stmt::Switch { .. }
        | Stmt::Return(_) => Stands::Inside,
        _ => Stands::Unsaid,
    }
}

/// The name a member is declared under: the user's name for the function; else, for a method of a slot, the name the slot goes by; else the listing's.
// ⚠ As the printer names a member (`as_member`): a member made a property here is declared
// under the property this name says.
fn declared_name<'a>(method: &'a Method, owner: ir::TypeKey, cx: &Context<'a>) -> Option<&'a str> {
    let head = &method.function.head;
    if let Some(name) = cx.names.function(FunctionKey::new(head.program, head.at)) {
        return Some(name);
    }
    match (method.slot, method.is_static) {
        (Some(slot), false) => slot_name(cx, owner, slot),
        _ => Some(&head.name),
    }
}

/// What the printer writes the type of a value as, by what a function states of it: its kind, else its cells of no proved kind (`None` for a value of cells the function does not count).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Written {
    Kind(Kind),
    Cells(Option<u32>),
}

/// The type the printer writes a parameter of `head` as.
// ⚠ As the printer's `declared_type`: a parameter is never a handle a native names.
fn written_param(head: &Head, n: u32) -> Written {
    match head.vars.get(&Var::Param(n)) {
        Some(info) if info.kind == Kind::Unknown && info.width == Width::Cells => {
            Written::Cells(None)
        }
        Some(info) if info.kind != Kind::Unknown => Written::Kind(info.kind.clone()),
        _ => Written::Cells(Some(1)),
    }
}

/// The type the printer writes the value `head` returns as, by what the calls of the function agree it yields.
// ⚠ As the printer's `returned`, for a function that is no `async` method.
fn written_return(head: &Head, project: &Project) -> Written {
    let proved = project
        .signatures
        .get(&FunctionKey::new(head.program, head.at));
    match (head.returns, proved) {
        (Returns::Cell, Some(sig)) if sig.returns == 1 && sig.result != Kind::Unknown => {
            Written::Kind(sig.result.clone())
        }
        (Returns::Cells, Some(sig)) if sig.returns >= 2 => match &sig.result {
            Kind::Unknown => Written::Cells(Some(sig.returns)),
            kind => Written::Kind(kind.clone()),
        },
        (Returns::Cells, _) => Written::Cells(None),
        _ => Written::Cells(Some(1)),
    }
}

/// An indexer's index as its head writes it: its type and the name a pass gave it.
type Index = (Written, Option<String>);

/// `written` as far as an indexer's two accessors must agree on it: a pointer and a cell of no proved kind are one cell of no named type, and either is written alike for the other.
// ⚠ One cell either way, which a dot reads through: `p.f_8` says the same of both.
fn unnamed(written: Written) -> Written {
    match written {
        Written::Kind(Kind::Pointer) => Written::Cells(Some(1)),
        other => other,
    }
}

/// The cells a parameter declared at `Var::Param(n)` spans, where `head.vars` states a multi-cell value.
fn param_cells(head: &Head, n: u32) -> Option<u32> {
    let info = head.vars.get(&Var::Param(n))?;
    if info.width != Width::Cells {
        return None;
    }
    match info.kind {
        Kind::Vector | Kind::Handle => Some(2),
        Kind::Aggregate(cells) | Kind::Value { cells, .. } if cells >= 2 => Some(cells),
        _ => None,
    }
}

/// The parameter cell indices named anywhere in `body`.
fn body_named_params(body: &[Stmt]) -> BTreeSet<u32> {
    let mut named = BTreeSet::new();
    tree::each_simple(body, &mut |stmt| {
        for var in stmt.targets() {
            if let Var::Param(n) = var {
                named.insert(*n);
            }
        }
    });
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| match e {
            Expr::Var(Var::Param(n))
            | Expr::AddrOf {
                var: Var::Param(n), ..
            } => {
                named.insert(*n);
            }
            _ => {}
        });
    });
    named
}

/// The starting cell indices of the logical parameters of `head` from cell `start` onward,
/// collapsing multi-cell aggregate/value parameters the way the printer does.
fn logical_param_starts(head: &Head, body: &[Stmt], project: &Project, start: u32) -> Vec<u32> {
    let mut starts = Vec::new();
    let mut named: Option<BTreeSet<u32>> = None;
    let mut n = start;
    while n < head.params {
        starts.push(n);
        let cells = param_cells(head, n).or_else(|| {
            let key = FunctionKey::new(head.program, head.at);
            let sig = project.signatures.get(&key)?;
            let total: Option<u32> = sig
                .params
                .iter()
                .try_fold(0u32, |sum, p| sum.checked_add(p.cells));
            if total != Some(head.params) {
                return None;
            }
            let mut at = 0u32;
            for p in &sig.params {
                if at == n {
                    return (p.cells >= 2).then_some(p.cells);
                }
                at = at.saturating_add(p.cells);
            }
            None
        });
        n += 1;
        let Some(cells) = cells else {
            continue;
        };
        let named = named.get_or_insert_with(|| body_named_params(body));
        let end = (n - 1).saturating_add(cells).min(head.params);
        while n < end && !head.vars.contains_key(&Var::Param(n)) && !named.contains(&n) {
            n += 1;
        }
    }
    starts
}

/// The index and the value an indexer's accessor is written with: a getter's index and what it returns, a setter's index and the value it is given.
// ⚠ One head declares the index of both accessors, so the two must write it alike.
fn indexed(method: &Method, project: &Project) -> Option<(Accessor, Index, Written)> {
    let head = &method.function.head;
    if head.params < 2 {
        return None;
    }
    let starts = logical_param_starts(head, &method.function.body, project, 1);
    let index = || {
        let name = head
            .vars
            .get(&Var::Param(1))
            .and_then(|info| info.name.clone());
        (written_param(head, 1), name)
    };
    match (method.role, starts.as_slice()) {
        (Role::Getter, [1]) => Some((Accessor::Get, index(), written_return(head, project))),
        (Role::Setter, [1, value_param]) => {
            Some((Accessor::Set, index(), written_param(head, *value_param)))
        }
        _ => None,
    }
}

/// Makes each member of `class` declared under an accessor's name a property's accessor where it has that accessor's shape and is the one accessor of its property in its class: a getter takes nothing and yields a value, a setter takes one value and yields none. An indexer's, of `Item`, take one index more: a getter is declared where no other getter of the class is written with its index and its type, a setter where it is the one setter written with a getter's.
// ⚠ A getter and the setter of a property but an indexer would be two members of one name:
// nothing pairs them, so both stay methods; two getters of one property, as a type and an
// interface it implements each have, would be two members of one name too. An accessor that
// makes a closure object stays a method, which may write the closure's lambdas where it binds
// them.
/// The written parameter types of a non-static method (excluding `this`).
fn written_params(head: &Head) -> Vec<Written> {
    (1..head.params).map(|n| written_param(head, n)).collect()
}

/// Whether `iface` is emitted as a C# `interface` (never a `class` or undefined generic instantiation), and whether qualifying `name` with it is a valid explicit interface member.
fn valid_explicit_target(iface: TypeKey, name: &str, method: &Method, cx: &Context<'_>) -> bool {
    // Reject accessor-method names (`get_*`/`set_*`) unless rewritten into a property, because C# interfaces declare properties rather than `get_*` methods.
    if method.role == Role::Method && accessor(name).is_some() {
        return false;
    }
    let display = crate::gta6::script::project::types::display(cx.project, cx.names, iface);
    // For known .NET BCL interfaces, only qualify exact zero-arg members whose C# signatures match.
    if let Some(short) = display
        .strip_prefix("System.Collections.")
        .or_else(|| display.strip_prefix("System."))
    {
        let arity = method.function.head.params.saturating_sub(1);
        return matches!(
            (short, name, arity, method.function.head.returns),
            ("IDisposable", "Dispose", 0, Returns::Void)
                | ("IEnumerator", "Reset", 0, Returns::Void)
                | ("IDictionary" | "IList", "Clear", 0, Returns::Void)
        );
    }
    // Otherwise require a non-generic script interface that is actually declared as `interface`.
    let Some(facts) = cx.project.types.get(&iface) else {
        return false;
    };
    !facts.is_value()
        && facts.base.is_none()
        && facts.flags & 0x2_0000 != 0
        && facts.generic.is_none()
}

/// The interface `method` should be written as an explicit interface implementation of, when `class` has two or more non-static methods sharing the same declared name and written parameter types and `iface` is a valid explicit interface target.
pub(crate) fn explicit_interface(
    class: &Class,
    method: &Method,
    cx: &Context<'_>,
) -> Option<TypeKey> {
    if !cx.options.on(Pass::Accessors)
        || class.kind == crate::gta6::script::class::ClassKind::Interface
        || method.is_static
    {
        return None;
    }
    let slot = method.slot?;
    let iface = cx.project.interface_of(class.key, slot)?;
    let my_name = declared_name(method, class.key, cx)?;
    if !valid_explicit_target(iface, my_name, method, cx) {
        return None;
    }
    let my_params = written_params(&method.function.head);
    let mut earlier_same = false;
    let mut earlier_same_iface = false;
    for other in &class.methods {
        if other.is_static || other.function.head.params != method.function.head.params {
            continue;
        }
        if declared_name(other, class.key, cx) != Some(my_name) {
            continue;
        }
        if other.function.head.at == method.function.head.at {
            continue;
        }
        if written_params(&other.function.head) != my_params {
            continue;
        }
        let other_slot = other.slot.unwrap_or(u32::MAX);
        if other_slot < slot
            || (other_slot == slot && other.function.head.at < method.function.head.at)
        {
            earlier_same = true;
            if other
                .slot
                .and_then(|s| cx.project.interface_of(class.key, s))
                == Some(iface)
            {
                earlier_same_iface = true;
            }
        }
    }
    (earlier_same && !earlier_same_iface).then_some(iface)
}

pub(super) fn declared(class: &mut Class, cx: &Context<'_>) {
    let owner = class.key;
    let accessors: Vec<Option<(Accessor, String)>> = (class.methods.iter())
        .map(|method| {
            let (accessor, property) = accessor(declared_name(method, owner, cx)?)?;
            Some((accessor, property.to_owned()))
        })
        .collect();
    let mut roles = Vec::with_capacity(accessors.len());
    for (method, found) in class.methods.iter().zip(&accessors) {
        let Some((accessor, property)) = found else {
            roles.push(None);
            continue;
        };
        let indexer = property == "Item";
        let same_prop: Vec<&Method> = class
            .methods
            .iter()
            .zip(&accessors)
            .filter_map(|(m, a)| a.as_ref().filter(|(_, p)| p == property).map(|_| m))
            .collect();
        let all_getters_distinct_explicit = same_prop.len() > 1
            && same_prop.iter().all(|m| {
                *accessor == Accessor::Get
                    && (m.function.head.at == same_prop[0].function.head.at
                        || explicit_interface(class, m, cx).is_some())
            });
        let alone = indexer || same_prop.len() == 1 || all_getters_distinct_explicit;
        let head = &method.function.head;
        let received = u32::from(!method.is_static && head.params > 0);
        let passed = match indexer {
            true => {
                logical_param_starts(head, &method.function.body, cx.project, received).len() as u32
            }
            false => head.params - received,
        };
        let void = head.returns == Returns::Void;
        let index = u32::from(indexer);
        let shaped = match accessor {
            Accessor::Get => passed == index && !void,
            Accessor::Set => passed == index + 1 && void,
        };
        let plain = method.role == Role::Method && !method.is_async;
        let binds = !closures::closures(&method.function.body).is_empty();
        let role = match accessor {
            Accessor::Get => Role::Getter,
            Accessor::Set => Role::Setter,
        };
        let declared = shaped && plain && alone && !binds && (!indexer || received == 1);
        roles.push(declared.then_some(role));
    }
    for (method, role) in class.methods.iter_mut().zip(roles) {
        if let Some(role) = role {
            method.role = role;
        }
    }
    // An indexer's accessor that the pairs leave out stays a method.
    let pairs = indexer_pairs(&class.methods, cx.project);
    let kept: BTreeSet<usize> = (pairs.iter())
        .flat_map(|(getter, setter)| std::iter::once(*getter).chain(*setter))
        .collect();
    for (n, method) in class.methods.iter_mut().enumerate() {
        if indexed(method, cx.project).is_some() && !kept.contains(&n) {
            method.role = Role::Method;
        }
    }
}

/// The indexers of a class's members: each getter of `Item` no other getter is written with the index type of, with the one setter written with its index and its type that fits no other such getter, else, among those such pairs leave, the one written with them but for a pointer written for a cell of no proved kind.
// ⚠ C# tells two indexers of a type apart by their index, as a type's own and an interface's
// are: two getters of one index would be one member twice, and neither is an indexer.
pub(crate) fn indexer_pairs(methods: &[Method], project: &Project) -> Vec<(usize, Option<usize>)> {
    type Entry = (usize, Accessor, Index, Written);
    let found: Vec<Entry> = (methods.iter().enumerate())
        .filter(|(_, method)| !method.is_static)
        .filter_map(|(n, method)| {
            let (accessor, index, ty) = indexed(method, project)?;
            Some((n, accessor, index, ty))
        })
        .collect();
    let iface_of = |idx: usize| -> Option<TypeKey> {
        let method = &methods[idx];
        let slot = method.slot?;
        let head = &method.function.head;
        let owner = project
            .members
            .get(&FunctionKey::new(head.program, head.at))?
            .owner;
        project.interface_of(owner, slot)
    };
    let of = |accessor: Accessor| found.iter().filter(move |(_, a, ..)| *a == accessor);
    // When multiple getters share an index type because the class implements both a primary
    // indexer and an explicit interface indexer (e.g. `IList<T>` + `IList`, or `IDictionary<K,V>`
    // + `IDictionary`), keep the primary (non-interface, or first interface slot) getter as
    // `this[...]` and let the duplicate interface getter stay an explicit interface method.
    // Two non-interface getters of the same index type still reject both.
    let primary_for = |index: &Written| -> Option<usize> {
        let group: Vec<usize> = of(Accessor::Get)
            .filter(|(_, _, i, _)| i.0 == *index)
            .map(|(n, ..)| *n)
            .collect();
        if group.len() == 1 {
            return Some(group[0]);
        }
        let plain: Vec<usize> = group
            .iter()
            .copied()
            .filter(|n| iface_of(*n).is_none())
            .collect();
        if plain.len() == 1 {
            return Some(plain[0]);
        }
        if plain.is_empty() {
            return group.into_iter().min_by_key(|&n| {
                (
                    methods[n].slot.unwrap_or(u32::MAX),
                    methods[n].function.head.at,
                )
            });
        }
        None
    };
    let getters: Vec<&(usize, Accessor, Index, Written)> = of(Accessor::Get)
        .filter(|(n, _, index, _)| primary_for(&index.0) == Some(*n))
        .collect();
    // A setter fits a getter written with its index, its index's name and its type, or, loosely,
    // with them but for a pointer for a cell of no proved kind.
    let fits = |getter: &Entry, setter: &Entry, loose: bool| {
        let same = |a: &Written, b: &Written| match loose {
            true => unnamed(a.clone()) == unnamed(b.clone()),
            false => a == b,
        };
        let ((_, _, (gi, gn), gt), (_, _, (si, sn), st)) = (getter, setter);
        gn == sn && same(gi, si) && same(gt, st)
    };
    // The pairs written exactly first, then the loose ones among what they leave, each where the
    // getter has one setter and the setter one getter.
    let setters: Vec<&Entry> = of(Accessor::Set).collect();
    let mut paired: BTreeMap<usize, usize> = BTreeMap::new();
    for loose in [false, true] {
        let taken: BTreeSet<usize> = paired.values().copied().collect();
        let open_getters: Vec<&Entry> = (getters.iter().copied())
            .filter(|getter| !paired.contains_key(&getter.0))
            .collect();
        let open_setters: Vec<&Entry> = (setters.iter().copied())
            .filter(|setter| !taken.contains(&setter.0))
            .collect();
        for getter in open_getters.iter().copied() {
            let mut fitting: Vec<&Entry> = (open_setters.iter().copied())
                .filter(|setter| fits(getter, setter, loose))
                .collect();
            if fitting.len() > 1 {
                let g_iface = iface_of(getter.0);
                let same_iface: Vec<&Entry> = fitting
                    .iter()
                    .copied()
                    .filter(|setter| iface_of(setter.0) == g_iface)
                    .collect();
                if same_iface.len() == 1 {
                    fitting = same_iface;
                }
            }
            let [setter] = fitting.as_slice() else {
                continue;
            };
            let rivals = (open_getters.iter().copied()).filter(|other| fits(other, setter, loose));
            if rivals.count() == 1 {
                paired.insert(getter.0, setter.0);
            }
        }
    }
    (getters.iter())
        .map(|getter| (getter.0, paired.get(&getter.0).copied()))
        .collect()
}

/// Reads each call of `functions` that runs a member `classes` declares a property's accessor directly, by its offset, as the use of that property, where the call is shaped as one and runs it on a receiver.
// ⚠ A direct call of a slot's method is the call through the slot that the compiler proved
// reaches it, but for a base's method run on `this`, which C# writes `base.P`: that stays a call.
pub(super) fn called_directly(
    classes: &mut BTreeMap<TypeKey, Class>,
    free: &mut [Method],
    cx: &Context<'_>,
) {
    let mut declared: BTreeMap<FunctionKey, (String, TypeKey)> = BTreeMap::new();
    for class in classes.values() {
        for method in &class.methods {
            let prefix = match method.role {
                Role::Getter => "get_",
                Role::Setter => "set_",
                _ => continue,
            };
            let Some((_, property)) = declared_name(method, class.key, cx).and_then(accessor)
            else {
                continue;
            };
            let head = &method.function.head;
            let key = FunctionKey::new(head.program, head.at);
            declared.insert(key, (format!("{prefix}{property}"), class.key));
        }
    }
    if declared.is_empty() {
        return;
    }
    let each = |method: &mut Method, owner: Option<TypeKey>| {
        let head = method.function.head.clone();
        let this = (!method.is_static && head.params > 0).then_some(Var::Param(0));
        // An explicit stack: a body nests as deep as its listing does.
        let mut work: Vec<&mut Vec<Stmt>> = vec![&mut method.function.body];
        while let Some(list) = work.pop() {
            for stmt in list {
                each_standing_mut(stmt, &mut |top, root| {
                    let whole: *const Expr = &*top;
                    // The calls a reading holds already, which the walk reaches before it.
                    let mut read: BTreeSet<*const Expr> = BTreeSet::new();
                    top.walk(&mut |e| {
                        if let Expr::Sugar { e: inner, .. } = e {
                            read.insert(std::ptr::from_ref(&**inner));
                        }
                    });
                    top.walk_mut(&mut |e| {
                        // The walk reaches the whole expression last, at the place it was handed.
                        let stands = match std::ptr::eq(&*e, whole) {
                            true => root,
                            false => Stands::Inside,
                        };
                        let bare = !read.contains(&std::ptr::from_ref(&*e));
                        direct(e, (stands, bare), &head, (this, owner), &declared);
                    });
                });
                work.extend(tree::nested_mut(stmt));
            }
        }
    };
    for method in free.iter_mut() {
        each(method, None);
    }
    for class in classes.values_mut() {
        let owner = class.key;
        for method in &mut class.methods {
            each(method, Some(owner));
        }
    }
}

/// Reads `e` as the use of the property `declared` says its callee is an accessor of, by [`called_directly`]: a call read as a method's, or, where `bare` says no reading holds it, one run on `this` by a member of the same class, as a struct's method is.
fn direct(
    e: &mut Expr,
    (stands, bare): (Stands, bool),
    head: &Head,
    (this, owner): (Option<Var>, Option<TypeKey>),
    declared: &BTreeMap<FunctionKey, (String, TypeKey)>,
) {
    let (method, call) = match e {
        Expr::Sugar {
            kind: ExprSugar::Method,
            e: inner,
        } => (true, &**inner),
        Expr::Call { .. } if bare => (false, &*e),
        _ => return,
    };
    let Expr::Call {
        callee,
        args,
        returns,
    } = call
    else {
        return;
    };
    let key = match callee {
        Callee::Local { at, .. } => FunctionKey::new(head.program, *at),
        Callee::Import { program, at, .. } => FunctionKey::new(*program, *at),
        _ => return,
    };
    let Some((name, of)) = declared.get(&key) else {
        return;
    };
    let on_this = this
        .is_some_and(|this| matches!(args.first().map(whole), Some(Expr::Var(v)) if *v == this));
    let own = owner == Some(*of);
    if (on_this && !own) || (!method && !(on_this && own)) {
        return;
    }
    if !shaped(name, args, *returns, stands) {
        return;
    }
    let read = match &mut *e {
        Expr::Sugar { e: inner, .. } => std::mem::replace(&mut **inner, Expr::GuidEmpty),
        other => std::mem::replace(other, Expr::GuidEmpty),
    };
    *e = Expr::sugar(ExprSugar::Property, read);
}

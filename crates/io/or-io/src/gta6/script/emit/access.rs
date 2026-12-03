//! Who may reach a member:

// C# keeps a member of a class to the class unless it says otherwise, so a member that code of
// another class or of another program reaches is written `internal`, and one that fills a virtual
// slot `public`, as a slot's every filler and an interface's members are.
//
//
// ⚠ Counted over every way in the unit shows (a call, a delegate made of a function, a field read,
// stored or given in an initialiser, a global named) and over what the project says other
// programs may reach; where the project does not close a program, everything another program
// could name is reached.

use std::collections::{BTreeMap, BTreeSet};

use super::super::class::{Class, Method, Role, Unit};
use super::super::ir::{
    Callee, Expr, ExprSugar, FunctionKey, Head, Kind, Stmt, TypeKey, Var, FUNCTION_OFFSET,
};
use super::super::print::Lambdas;
use super::super::tree::{self, Group, Sugar};
use super::super::Context;

/// What code outside a member's own class reaches of the unit.
#[derive(Default)]
pub(super) struct Access {
    /// The functions, by offset.
    functions: BTreeSet<u32>,
    /// The fields, by the type that declares them and their offset.
    fields: BTreeSet<(TypeKey, u32)>,
    /// Whether code of a class reads or writes a global or a static of the program's own.
    globals: bool,
}

/// The class each function of the unit is a member of, `None` for the program's own, and the class each class is nested in.
struct Owners {
    functions: BTreeMap<u32, Option<TypeKey>>,
    parents: BTreeMap<TypeKey, TypeKey>,
    bases: BTreeMap<TypeKey, TypeKey>,
    default_ctors: BTreeMap<TypeKey, Vec<u32>>,
}

impl Owners {
    fn of(unit: &Unit) -> Owners {
        let mut owners = Owners {
            functions: BTreeMap::new(),
            parents: BTreeMap::new(),
            bases: BTreeMap::new(),
            default_ctors: BTreeMap::new(),
        };
        for method in &unit.functions {
            owners.functions.insert(method.function.head.at, None);
        }
        let mut open: Vec<&Class> = unit.classes.iter().collect();
        while let Some(class) = open.pop() {
            if let Some(base) = class.base {
                owners.bases.insert(class.key, base);
            }
            for method in &class.methods {
                let at = method.function.head.at;
                owners.functions.insert(at, Some(class.key));
                if method.role == Role::Constructor
                    && !method.is_static
                    && method.function.head.params <= 1
                {
                    owners.default_ctors.entry(class.key).or_default().push(at);
                }
            }
            for nested in &class.nested {
                owners.parents.insert(nested.key, class.key);
                open.push(nested);
            }
        }
        owners
    }

    /// Whether code of `caller` may reach what is private to `owner`: the class itself, or one nested in it.
    fn within(&self, caller: Option<TypeKey>, owner: Option<TypeKey>) -> bool {
        let Some(owner) = owner else {
            return caller.is_none();
        };
        let mut at = caller;
        while let Some(key) = at {
            if key == owner {
                return true;
            }
            at = self.parents.get(&key).copied();
        }
        false
    }
}

impl Access {
    /// What code outside a member's own class reaches of `unit`, by every body of it.
    pub(super) fn of(unit: &Unit, lambdas: &Lambdas<'_>, cx: &Context<'_>) -> Access {
        let owners = Owners::of(unit);
        let mut access = Access::default();
        let mut bodies: Vec<(Option<TypeKey>, &Method)> =
            unit.functions.iter().map(|method| (None, method)).collect();
        let mut open: Vec<&Class> = unit.classes.iter().collect();
        while let Some(class) = open.pop() {
            bodies.extend(class.methods.iter().map(|method| (Some(class.key), method)));
            open.extend(&class.nested);
        }
        // An in-place lambda's body is emitted inside the method that binds it, not inside its
        // closure class, so resolve its effective caller to that enclosing binder.
        let mut raw_binder: BTreeMap<u32, (Option<TypeKey>, u32)> = BTreeMap::new();
        if !lambdas.is_empty() {
            for &(caller, method) in &bodies {
                let binder_at = method.function.head.at;
                tree::each_expr(&method.function.body, &mut |top| {
                    top.walk(&mut |e| {
                        if let Expr::FunctionRef { program, at } = e {
                            if *program == unit.program {
                                let target = *at & FUNCTION_OFFSET;
                                if lambdas.contains_key(&target) {
                                    raw_binder.entry(target).or_insert((caller, binder_at));
                                }
                            }
                        }
                    });
                });
            }
        }
        for (caller, method) in bodies {
            let mut effective = caller;
            let mut cur = method.function.head.at;
            if method.role == Role::Lambda && lambdas.contains_key(&cur) {
                for _ in 0..16 {
                    let Some(&(binder_caller, binder_at)) = raw_binder.get(&cur) else {
                        break;
                    };
                    effective = binder_caller;
                    if !lambdas.contains_key(&binder_at) || binder_at == cur {
                        break;
                    }
                    cur = binder_at;
                }
            }
            access.read(
                &owners,
                effective,
                caller.filter(|_| !method.is_static),
                &method.function.head,
                &method.function.body,
                unit.program,
                cx,
            );
        }
        access
    }

    #[allow(clippy::too_many_arguments)]
    fn read(
        &mut self,
        owners: &Owners,
        caller: Option<TypeKey>,
        this_type: Option<TypeKey>,
        head: &Head,
        body: &[tree::Stmt],
        program: u32,
        cx: &Context<'_>,
    ) {
        let reached = |access: &mut Access, at: u32| {
            let owner = owners.functions.get(&at).copied().flatten();
            if owners.functions.contains_key(&at) && !owners.within(caller, owner) {
                access.functions.insert(at);
            }
        };
        let field = |access: &mut Access, owner: TypeKey, offset: u32| {
            // ⚠ A field reached through a type is declared by it or by a base of it.
            // Check `within` for each class in the hierarchy so a derived class accessing an
            // inherited base-class field marks the base class's field `internal`.
            let mut ty = Some(owner);
            let mut steps = 0;
            while let (Some(key), true) = (ty, steps < 64) {
                if !owners.within(caller, Some(key)) {
                    access.fields.insert((key, offset));
                }
                ty = cx
                    .project
                    .types
                    .get(&key)
                    .and_then(|facts| facts.base)
                    .or_else(|| owners.bases.get(&key).copied());
                steps += 1;
            }
        };
        let record_addr = |access: &mut Access, addr: &Expr, offset: u32| {
            let mut offsets = vec![offset];
            let mut base = strip_wrappers(addr);
            while let Expr::ByteOffset {
                addr: inner,
                offset: inner_off,
            } = base
            {
                let Some(off) = const_u32(inner_off) else {
                    break;
                };
                offsets.push(off);
                base = strip_wrappers(inner);
            }
            let mut ty = expr_type(base, head, this_type, program, cx, 0);
            for &off in offsets.iter().rev() {
                let Some(owner) = ty else {
                    break;
                };
                field(access, owner, off);
                ty = cx
                    .project
                    .field(owner, off)
                    .and_then(|f| kind_type(&f.kind));
            }
        };
        let own_global = |var: &Var| matches!(var, Var::Global { program: p, .. } if *p == program);
        tree::each_expr(body, &mut |top| {
            top.walk(&mut |e| match e {
                Expr::Call {
                    callee: Callee::Local { at, .. },
                    ..
                } => reached(self, *at),
                Expr::FunctionRef { program: p, at } if *p == program => {
                    reached(self, *at & FUNCTION_OFFSET);
                }
                Expr::NewObject(ty) => {
                    if let Some(owner) = TypeKey::of(ty) {
                        if !owners.within(caller, Some(owner)) {
                            if let Some(ctors) = owners.default_ctors.get(&owner) {
                                for &at in ctors {
                                    self.functions.insert(at);
                                }
                            }
                        }
                    }
                }
                Expr::Sugar {
                    kind: ExprSugar::Field { owner },
                    e,
                } => match &**e {
                    Expr::Load { offset, .. } | Expr::LoadBytes { offset, .. } => {
                        field(self, *owner, *offset);
                    }
                    Expr::ByteOffset { offset, .. } => {
                        if let Some(off) = const_u32(offset) {
                            field(self, *owner, off);
                        }
                    }
                    _ => {}
                },
                Expr::Load { addr, offset, .. } | Expr::LoadBytes { addr, offset, .. } => {
                    record_addr(self, addr, *offset);
                }
                Expr::ByteOffset { addr, offset } => {
                    if let Some(off) = const_u32(offset) {
                        record_addr(self, addr, off);
                    }
                }
                Expr::ExtractBytes { value, offset, .. } => {
                    let target = match strip_wrappers(value) {
                        Expr::Cells(items) if items.len() == 1 => {
                            Some((strip_wrappers(&items[0]), *offset))
                        }
                        Expr::Cells(items) => items
                            .get((*offset / 8) as usize)
                            .map(|item| (strip_wrappers(item), *offset % 8)),
                        other => Some((other, *offset)),
                    };
                    if let Some((base, off)) = target {
                        if let Some(owner) = expr_type(base, head, this_type, program, cx, 0) {
                            field(self, owner, off);
                        }
                    }
                }
                Expr::Var(var) | Expr::AddrOf { var, .. }
                    if caller.is_some() && own_global(var) =>
                {
                    self.globals = true;
                }
                _ => {}
            })
        });
        tree::each_simple(body, &mut |s| {
            if caller.is_some() && s.targets().iter().any(own_global) {
                self.globals = true;
            }
            match s {
                Stmt::Store { addr, offset, .. }
                | Stmt::StoreBytes { addr, offset, .. }
                | Stmt::StoreF32Slots { addr, offset, .. }
                | Stmt::StepI32 { addr, offset, .. } => {
                    record_addr(self, addr, *offset);
                }
                Stmt::ZeroBytes { addr, .. } => {
                    if let Expr::ByteOffset {
                        addr: inner,
                        offset,
                    } = strip_wrappers(addr)
                    {
                        if let Some(off) = const_u32(offset) {
                            record_addr(self, inner, off);
                        }
                    }
                }
                _ => {}
            }
        });
        tree::each_sugar(body, &mut |sugar| {
            let Sugar::Group { kind, parts } = sugar else {
                return;
            };
            match kind {
                Group::Field { owner } => {
                    for s in parts {
                        match s {
                            Stmt::Store { offset, .. }
                            | Stmt::StoreBytes { offset, .. }
                            | Stmt::StoreF32Slots { offset, .. }
                            | Stmt::StepI32 { offset, .. } => {
                                field(self, *owner, *offset);
                            }
                            Stmt::ZeroBytes { addr, .. } => {
                                let off = match strip_wrappers(addr) {
                                    Expr::ByteOffset { offset, .. } => {
                                        const_u32(offset).unwrap_or(0)
                                    }
                                    _ => 0,
                                };
                                field(self, *owner, off);
                            }
                            _ => {}
                        }
                    }
                }
                // The fields an initialiser gives values are the made object's (including any
                // nested objects constructed inside the same group).
                Group::Construct => {
                    let mut made_vars: BTreeMap<Var, TypeKey> = BTreeMap::new();
                    let mut first_owner: Option<TypeKey> = None;
                    for s in parts {
                        if let Some((var, key)) = made_var_type(s) {
                            made_vars.insert(var, key);
                            if first_owner.is_none() {
                                first_owner = Some(key);
                            }
                        }
                    }
                    let target_owner = |addr: &Expr| -> Option<TypeKey> {
                        if let Expr::Var(v) = strip_wrappers(addr) {
                            if let Some(&key) = made_vars.get(v) {
                                return Some(key);
                            }
                        }
                        first_owner
                    };
                    for s in parts {
                        match s {
                            Stmt::Store { addr, offset, .. }
                            | Stmt::StoreBytes { addr, offset, .. }
                            | Stmt::StoreF32Slots { addr, offset, .. }
                            | Stmt::StepI32 { addr, offset, .. } => {
                                if let Some(owner) = target_owner(addr) {
                                    field(self, owner, *offset);
                                }
                            }
                            Stmt::ZeroBytes { addr, .. } => {
                                if let Expr::ByteOffset { addr: base, offset } =
                                    strip_wrappers(addr)
                                {
                                    if let (Some(owner), Some(off)) =
                                        (target_owner(base), const_u32(offset))
                                    {
                                        field(self, owner, off);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        });
    }

    /// Whether the function at `at` of `program` is reached from outside its class: by code of the unit, or by another program.
    pub(super) fn function(&self, program: u32, at: u32, cx: &Context<'_>) -> bool {
        let key = FunctionKey::new(program, at);
        self.functions.contains(&at) || cx.project.outside.function_reached(key)
    }

    /// Whether the field at `offset` of `class` is reached from outside the class: by code of the unit, or, where another program names the type, by that program.
    pub(super) fn field(&self, class: TypeKey, offset: u32, cx: &Context<'_>) -> bool {
        self.fields.contains(&(class, offset)) || cx.project.type_named_outside(class)
    }

    /// Whether the program's globals and statics are reached from outside its class.
    pub(super) fn globals(&self, program: u32, cx: &Context<'_>) -> bool {
        self.globals
            || cx
                .project
                .outside
                .shared_cells
                .binary_search(&program)
                .is_ok()
    }
}

/// The variable and type of the object a statement of an initialiser makes, where it makes one.
fn made_var_type(s: &Stmt) -> Option<(Var, TypeKey)> {
    let Stmt::Assign { target, value } = s else {
        return None;
    };
    match strip_wrappers(value) {
        Expr::NewObject(ty) => TypeKey::of(ty).map(|key| (*target, key)),
        _ => None,
    }
}

/// Strips outer `Cast` and `Sugar` wrappers from an expression.
fn strip_wrappers(mut e: &Expr) -> &Expr {
    loop {
        match e {
            Expr::Cast { e: inner, .. } | Expr::Sugar { e: inner, .. } => e = inner,
            _ => return e,
        }
    }
}

/// Extracts a `u32` byte offset from a constant expression.
fn const_u32(e: &Expr) -> Option<u32> {
    match strip_wrappers(e) {
        Expr::Const(c) => u32::try_from(c.bits).ok(),
        _ => None,
    }
}

/// Extracts the `TypeKey` from a `Kind::Object` or `Kind::Value`.
fn kind_type(kind: &Kind) -> Option<TypeKey> {
    match kind {
        Kind::Object(name) | Kind::Value { ty: name, .. } => TypeKey::of_name(name),
        _ => None,
    }
}

/// Looks up the `Kind` of a program global or static from project facts.
fn global_kind(program: u32, offset: u32, statics: bool, cx: &Context<'_>) -> Option<Kind> {
    if let Some(info) = cx.project.programs.get(&program) {
        let stated = match statics {
            true => info.statics.get(&offset),
            false => info.globals.get(&offset),
        };
        if let Some(kind) = stated {
            return Some(kind.clone());
        }
    }
    cx.project
        .cell(program, offset, statics)
        .map(|cell| cell.kind.clone())
}

/// Infers the `TypeKey` of an address or value expression when its type is known.
fn expr_type(
    e: &Expr,
    head: &Head,
    this_type: Option<TypeKey>,
    program: u32,
    cx: &Context<'_>,
    depth: u8,
) -> Option<TypeKey> {
    let kind = expr_kind(e, head, this_type, program, cx, depth)?;
    kind_type(&kind)
}

/// Infers the `Kind` of an expression from `head.vars`, globals, field layouts, and call signatures.
fn expr_kind(
    e: &Expr,
    head: &Head,
    this_type: Option<TypeKey>,
    program: u32,
    cx: &Context<'_>,
    depth: u8,
) -> Option<Kind> {
    if depth >= 8 {
        return None;
    }
    match e {
        Expr::Cast { e, .. } => expr_kind(e, head, this_type, program, cx, depth + 1),
        Expr::Sugar {
            kind: ExprSugar::Field { owner },
            e,
        } => {
            let off = match &**e {
                Expr::Load { offset, .. } | Expr::LoadBytes { offset, .. } => Some(*offset),
                Expr::ByteOffset { offset, .. } => const_u32(offset),
                _ => None,
            }?;
            cx.project.field(*owner, off).map(|f| f.kind.clone())
        }
        Expr::Sugar { e, .. } => expr_kind(e, head, this_type, program, cx, depth + 1),
        Expr::Var(Var::Global {
            program: p,
            offset,
            statics,
        })
        | Expr::AddrOf {
            var:
                Var::Global {
                    program: p,
                    offset,
                    statics,
                },
            cell: 0,
        } => global_kind(*p, *offset, *statics, cx),
        Expr::Var(var) | Expr::AddrOf { var, cell: 0 } => {
            if let Some(info) = head.vars.get(var) {
                if !matches!(info.kind, Kind::Unknown) {
                    return Some(info.kind.clone());
                }
            }
            if *var == Var::Param(0) {
                return this_type.map(|key| Kind::Object(key.to_string()));
            }
            None
        }
        Expr::NewObject(ty) => TypeKey::of(ty).map(|key| Kind::Object(key.to_string())),
        Expr::Call {
            callee: Callee::Intrinsic { name, ty, .. },
            args,
            ..
        } => {
            if name == "array_element_address" || name == "array_get_u64" {
                let arr = args.first()?;
                return match expr_kind(arr, head, this_type, program, cx, depth + 1)? {
                    Kind::Array(elem) => Some(*elem),
                    _ => None,
                };
            }
            if let Some(vm_ty) = ty {
                if name.starts_with("cast<")
                    || name.starts_with("try_cast<")
                    || name.starts_with("box<")
                {
                    return TypeKey::of(vm_ty).map(|key| Kind::Object(key.to_string()));
                }
            }
            None
        }
        Expr::Call {
            callee: Callee::Local { at, .. },
            ..
        } => cx
            .project
            .signatures
            .get(&FunctionKey::new(program, *at))
            .map(|sig| sig.result.clone()),
        Expr::Call {
            callee: Callee::Import { program: p, at, .. },
            ..
        } => cx
            .project
            .signatures
            .get(&FunctionKey::new(*p, *at))
            .map(|sig| sig.result.clone()),
        Expr::Load { addr, offset, .. } | Expr::LoadBytes { addr, offset, .. } => {
            let owner = expr_type(addr, head, this_type, program, cx, depth + 1)?;
            cx.project.field(owner, *offset).map(|f| f.kind.clone())
        }
        Expr::ByteOffset { addr, offset } => {
            let off = const_u32(offset)?;
            let owner = expr_type(addr, head, this_type, program, cx, depth + 1)?;
            cx.project.field(owner, off).map(|f| f.kind.clone())
        }
        _ => None,
    }
}

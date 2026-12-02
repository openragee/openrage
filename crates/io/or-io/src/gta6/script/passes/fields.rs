//! Fields: a load or a store through a reference of known type is an access of that type's field.
//!
//! Works on the structured form. A load becomes `ExprSugar::Field` and a store `Group::Field`,
//! each naming the type that declares the field: where the project's layout of that type has a
//! field at the offset as wide as the access, or has none that the access overlaps, inside the
//! bytes the type holds. A reference is of known type where it is a base of one, a variable the
//! kinds pass proves holds one, a parameter the project's signature types and the function
//! leaves as it was passed, or a field the layouts give a type, loaded through such a reference.
//! A member's receiver is one too, and of a value type it points at the value, whose first field
//! lies at its first byte. So does the address of an element of an array of values of a script
//! value type, in a variable the kinds pass types so: an access of a part of the element, and
//! not all of it, is a field of that type.

use std::collections::BTreeMap;

use crate::gta6::script::ir::{
    self, Expr, ExprSugar, FunctionKey, Kind, Scalar, StoreKind, TypeKey, Var,
};
use crate::gta6::script::project::{layouts, FieldFacts, Project};
use crate::gta6::script::tree::{self, Group, Sugar};
use crate::gta6::script::{Context, Pass, Stats};

/// The names this file's rewrites are switched by.
pub const PASSES: &[Pass] = &[Pass::Fields];

/// The base types a field is looked for on before the access is left as it is.
const BASES: usize = 64;
/// The fields an address may be loaded through, one after another, below a base of known type.
const CHAIN: usize = 8;
/// The bytes of an object's header: its fields start after them.
const HEADER: u32 = 8;

/// Calls `f` on each simple statement `stmt` holds itself: its own, a loop head's, a source construct's.
fn own_simples<'a>(stmt: &'a tree::Stmt, f: &mut impl FnMut(&'a ir::Stmt)) {
    match stmt {
        tree::Stmt::Simple(s) => f(s),
        tree::Stmt::For { init, step, .. } => {
            for s in init.iter().chain(step) {
                f(s);
            }
        }
        tree::Stmt::Sugar(sugar) => {
            for s in sugar.parts().simples {
                f(s);
            }
        }
        _ => {}
    }
}

/// The variables an access through which may be read as a field.
struct Bases {
    /// The program holding this function, for resolving local calls.
    program: u32,
    /// Each variable that holds an object of one known type wherever the function reads it.
    objects: BTreeMap<Var, TypeKey>,
    /// Each variable that holds a script value type in place.
    values: BTreeMap<Var, TypeKey>,
    /// Each variable that holds an array of values of one script value type wherever the function reads it.
    elements: BTreeMap<Var, TypeKey>,
    /// Each variable that holds an array of references to one script object type wherever the function reads it.
    object_arrays: BTreeMap<Var, TypeKey>,
}

/// The variables that hold an object of one known type, or an array of values of one, wherever the function reads them, with that type.
// A variable only ever assigned objects the function makes of one type, the receiver of a
// function the project proves a member of a type, and a variable the kinds pass types.
// ⚠ A variable an address the function takes may reach may be written through that address: an
// address the function only loads or stores its own cell through reaches no other, and one
// handed whole to a function reaches what the project's reach table says that function touches.
fn objects(f: &mut tree::Function, project: &Project) -> Bases {
    let tree::Function { head, body } = f;
    let head = &*head;
    let mut made: BTreeMap<Var, Option<TypeKey>> = BTreeMap::new();
    let mut reached = layouts::Reached::default();
    // An explicit stack: a body nests as deep as its listing does.
    let mut work: Vec<&mut Vec<tree::Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            own_simples(stmt, &mut |s| {
                let ty = match s {
                    ir::Stmt::Assign {
                        value: Expr::NewObject(ty),
                        ..
                    } => TypeKey::of(ty),
                    _ => None,
                };
                for target in s.targets() {
                    let held = made.entry(*target).or_insert(ty);
                    if *held != ty {
                        *held = None;
                    }
                }
                // A store through the variable's own address writes it as an assignment does.
                if let Some(var) = layouts::own_cell_store(s) {
                    made.insert(var, None);
                }
                reached.own_store(s);
            });
            tree::own_exprs_mut(stmt, &mut |top| reached.expr(top, head, Some(project)));
            work.extend(tree::nested_mut(stmt));
        }
    }
    let frame = reached.finish();

    let mut bases = BTreeMap::new();
    for (var, ty) in &made {
        let reached = match var {
            Var::Local(_) | Var::Value { .. } | Var::Stack { .. } => frame.reaches(*var),
            // A caller sets a parameter, and any code a global.
            Var::Param(_) | Var::Global { .. } => true,
        };
        if let (false, Some(ty)) = (reached, ty) {
            bases.insert(*var, *ty);
        }
    }

    // The receiver is its type's object only while the function leaves it as it was passed. A
    // value type's method takes a pointer to the value, whose fields lie from its first byte.
    let this = Var::Param(0);
    let member = project
        .members
        .get(&FunctionKey::new(head.program, head.at));
    let receiver = member
        .filter(|member| !member.is_static && head.params > 0)
        .map(|member| member.owner)
        .filter(|owner| project.types.contains_key(owner))
        .filter(|_| !made.contains_key(&this) && !frame.reaches(this));
    if let Some(owner) = receiver {
        bases.insert(this, owner);
    }

    // A variable the kinds pass declares a reference to an object of a script type is one, as
    // far as no address of the frame reaches it.
    for (var, info) in &head.vars {
        let Some(ty) = layouts::object_of(project, &info.kind) else {
            continue;
        };
        if !frame.reaches(*var) {
            bases.entry(*var).or_insert(ty);
        }
    }

    // A variable the kinds pass declares a value of a script value type in place holds its fields
    // from byte 0; its address is taken to reach those fields, so `frame.reaches` is not checked.
    let mut values = BTreeMap::new();
    for (var, info) in &head.vars {
        let Kind::Value { ty, .. } = &info.kind else {
            continue;
        };
        let Some(key) = TypeKey::of_name(ty).filter(|key| key.builtin().is_none()) else {
            continue;
        };
        if project
            .types
            .get(&key)
            .is_some_and(|facts| facts.is_value())
        {
            values.insert(*var, key);
        }
    }

    // ⚠ Only the kinds pass says what an array holds: no assignment the function makes does.
    let mut elements = BTreeMap::new();
    let mut object_arrays = BTreeMap::new();
    for (var, info) in &head.vars {
        if frame.reaches(*var) {
            continue;
        }
        if let Some(ty) = layouts::element_of(project, &info.kind) {
            elements.insert(*var, ty);
        } else if let Kind::Array(inner) = &info.kind {
            if let Some(ty) = layouts::object_of(project, inner) {
                object_arrays.insert(*var, ty);
            }
        }
    }
    Bases {
        program: head.program,
        objects: bases,
        values,
        elements,
        object_arrays,
    }
}

/// The type that declares the field of `bytes` bytes at `offset` of an object of type `ty`, and the field.
// ⚠ `None` where the nearest type that has rows at the offset has one of another width: the
// evidence disagrees, and the access keeps the form it has.
fn field_of(
    project: &Project,
    ty: TypeKey,
    offset: u32,
    bytes: u32,
) -> Option<(TypeKey, &FieldFacts)> {
    let mut ty = ty;
    for _ in 0..BASES {
        let rows = project.fields.get(&ty).into_iter().flatten();
        let mut here = rows.filter(|field| field.offset == offset);
        if let Some(first) = here.next() {
            let agree = first.bytes == bytes && here.all(|field| field.bytes == bytes);
            return agree.then_some((ty, first));
        }
        // ⚠ The builtin a value type derives from holds none of its bytes.
        let facts = project.types.get(&ty)?;
        if facts.is_value() {
            return None;
        }
        ty = facts.base?;
    }
    None
}

/// The script type the reference at `offset` of an object of type `ty` refers to, where the layouts give that field one.
// ⚠ The type is the one the source gives the field or a type above it. The object may be of a
// type below it, whose fields past the type's own are not looked for.
fn referred(project: &Project, ty: TypeKey, offset: u32) -> Option<TypeKey> {
    let (_, field) = field_of(project, ty, offset, 8)?;
    match &field.kind {
        Kind::Object(name) => TypeKey::of_name(name).filter(|key| key.builtin().is_none()),
        _ => None,
    }
}

/// The script value type embedded in place at `offset` of `ty`, where the layouts give that field one.
fn embedded_value(project: &Project, ty: TypeKey, offset: u32) -> Option<TypeKey> {
    let mut at = ty;
    for _ in 0..BASES {
        let rows = project.fields.get(&at).into_iter().flatten();
        let mut here = rows.filter(|field| field.offset == offset);
        if let Some(first) = here.next() {
            let Kind::Value { ty: name, .. } = &first.kind else {
                return None;
            };
            if !here.all(|field| field.kind == first.kind) {
                return None;
            }
            let key = TypeKey::of_name(name).filter(|key| key.builtin().is_none())?;
            return project
                .types
                .get(&key)
                .is_some_and(|facts| facts.is_value())
                .then_some(key);
        }
        let facts = project.types.get(&at)?;
        if facts.is_value() {
            return None;
        }
        at = facts.base?;
    }
    None
}

/// The nearest common script class that both `a` and `b` derive from, where `project.types` states it.
fn common_class(project: &Project, a: TypeKey, b: TypeKey) -> Option<TypeKey> {
    if a == b {
        return Some(a);
    }
    let mut above = Vec::new();
    let mut ty = a;
    for _ in 0..BASES {
        above.push(ty);
        match project.types.get(&ty).and_then(|facts| facts.base) {
            Some(base) => ty = base,
            None => break,
        }
    }
    let mut ty = b;
    for _ in 0..BASES {
        if above.contains(&ty) {
            let class = ty.builtin().is_none()
                && project
                    .types
                    .get(&ty)
                    .is_some_and(|facts| !facts.is_value());
            return class.then_some(ty);
        }
        ty = project.types.get(&ty)?.base?;
    }
    None
}

/// `e` without the 64-bit integer casts around it, which change no bit of a cell.
fn uncast64(mut e: &Expr) -> &Expr {
    while let Expr::Cast {
        to: Scalar::I64 | Scalar::U64,
        e: inner,
    } = e
    {
        e = &**inner;
    }
    e
}

/// `e` without 64-bit integer casts or transparent call/null-op sugars around it.
fn unwrap_transparent(mut e: &Expr) -> &Expr {
    loop {
        match e {
            Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            }
            | Expr::Sugar {
                kind:
                    ExprSugar::Method
                    | ExprSugar::Property
                    | ExprSugar::Coalesce
                    | ExprSugar::NullConditional,
                e: inner,
            } => e = &**inner,
            _ => return e,
        }
    }
}

/// Whether `e` is a zero/null constant, bare or under 64-bit integer casts.
fn is_null(e: &Expr) -> bool {
    matches!(uncast64(e), Expr::Const(c) if c.bits == 0 && !c.kind.is_float())
}

/// The kind the project records for a global or static variable, from its typed map or settled cell table.
fn global_kind(project: &Project, var: Var) -> Option<&Kind> {
    let Var::Global {
        program,
        offset,
        statics,
    } = var
    else {
        return None;
    };
    let info = project.programs.get(&program)?;
    let map = match statics {
        true => &info.statics,
        false => &info.globals,
    };
    let from_map = map.get(&offset);
    let from_cell = project
        .cell(program, offset, statics)
        .map(|cell| &cell.kind);
    match (from_map, from_cell) {
        (Some(k), _) if !matches!(k, Kind::Unknown | Kind::Pointer) => Some(k),
        (_, Some(k)) if !matches!(k, Kind::Unknown) => Some(k),
        (Some(k), _) => Some(k),
        _ => None,
    }
}

/// The settled one-cell result kind of a local, imported, or virtual call.
fn call_result<'a>(
    project: &'a Project,
    bases: &Bases,
    callee: &ir::Callee,
    args: &[Expr],
    depth: usize,
) -> Option<&'a Kind> {
    match callee {
        ir::Callee::Local { at, .. } => project
            .signatures
            .get(&FunctionKey::new(bases.program, *at))
            .filter(|sig| sig.returns == 1)
            .map(|sig| &sig.result),
        ir::Callee::Import { program, at, .. } => project
            .signatures
            .get(&FunctionKey::new(*program, *at))
            .filter(|sig| sig.returns == 1)
            .map(|sig| &sig.result),
        ir::Callee::Virtual { ty, slot, .. } => {
            let declared = TypeKey::of_name(ty);
            let direct = declared.and_then(|t| project.slot_result(t, *slot));
            direct.or_else(|| {
                if depth >= CHAIN {
                    return None;
                }
                let recv = pointee_at(project, bases, args.first()?, true, depth + 1)?;
                let declared = declared?;
                let is_interface = project
                    .types
                    .get(&declared)
                    .is_some_and(|facts| facts.base.is_none() && !facts.is_value());
                if is_interface {
                    let mut at = recv;
                    for _ in 0..BASES {
                        if let Some((first, _)) = project
                            .interface_slots
                            .get(&at)
                            .and_then(|list| list.iter().find(|(_, iface)| *iface == declared))
                        {
                            if let Some(result) = first
                                .checked_add(*slot)
                                .and_then(|s| project.slot_result(recv, s))
                            {
                                return Some(result);
                            }
                        }
                        at = project.types.get(&at)?.base?;
                    }
                    None
                } else {
                    project.slot_result(recv, *slot)
                }
            })
        }
        _ => None,
    }
}

/// The script object type held by an array expression (`array_get_u64` base), whether a variable, a global, a typed field, or a call returning an array.
fn array_object_type(
    project: &Project,
    bases: &Bases,
    array: &Expr,
    depth: usize,
) -> Option<TypeKey> {
    match unwrap_transparent(array) {
        Expr::Var(var) => bases.object_arrays.get(var).copied().or_else(|| {
            let Kind::Array(inner) = global_kind(project, *var)? else {
                return None;
            };
            layouts::object_of(project, inner)
        }),
        Expr::Sugar {
            kind: ExprSugar::Field { owner },
            e,
        } => {
            let Expr::Load { offset, .. } = &**e else {
                return None;
            };
            let Kind::Array(inner) = &project.field(*owner, *offset)?.kind else {
                return None;
            };
            layouts::object_of(project, inner)
        }
        Expr::Load {
            ty: Scalar::U64,
            addr,
            offset,
        } if depth < CHAIN => {
            let ty = pointee_at(project, bases, addr, true, depth + 1)?;
            let Kind::Array(inner) = &project.field(ty, *offset)?.kind else {
                return None;
            };
            layouts::object_of(project, inner)
        }
        Expr::Call {
            callee,
            args,
            returns: None | Some(1),
        } if depth < CHAIN => {
            let Kind::Array(inner) = call_result(project, bases, callee, args, depth + 1)? else {
                return None;
            };
            layouts::object_of(project, inner)
        }
        _ => None,
    }
}

/// The script object type produced by a root expression that is not a local/parameter variable: an object-array element, an object-returning call, a cast, `new T`, or a select of one class.
fn root_object_type(
    project: &Project,
    bases: &Bases,
    expr: &Expr,
    depth: usize,
) -> Option<TypeKey> {
    match unwrap_transparent(expr) {
        Expr::NewObject(ty) => {
            let key = TypeKey::of(ty)?;
            (key.builtin().is_none()
                && project
                    .types
                    .get(&key)
                    .is_some_and(|facts| !facts.is_value()))
            .then_some(key)
        }
        Expr::Call {
            callee: ir::Callee::Intrinsic { name, .. },
            args,
            ..
        } => {
            if name == "array_get_u64" {
                let [array, _] = args.as_slice() else {
                    return None;
                };
                return array_object_type(project, bases, array, depth);
            }
            let target = name
                .strip_prefix("cast<")
                .or_else(|| name.strip_prefix("try_cast<"))
                .and_then(|s| s.strip_suffix('>'))?;
            let key = TypeKey::of_name(target)?;
            (key.builtin().is_none()
                && project
                    .types
                    .get(&key)
                    .is_some_and(|facts| !facts.is_value()))
            .then_some(key)
        }
        Expr::Call {
            callee,
            args,
            returns: None | Some(1),
        } => {
            let result = call_result(project, bases, callee, args, depth)?;
            layouts::object_of(project, result)
        }
        Expr::Select { then, els, .. } if depth < CHAIN => {
            let next = depth + 1;
            let resolve = |arm: &Expr| {
                let ty = pointee_at(project, bases, arm, true, next)?;
                let facts = project.types.get(&ty)?;
                (!facts.is_value()).then_some(ty)
            };
            match (is_null(then), is_null(els)) {
                (true, false) => resolve(els),
                (false, true) => resolve(then),
                (false, false) => {
                    let a = resolve(then)?;
                    let b = resolve(els)?;
                    common_class(project, a, b)
                }
                (true, true) => None,
            }
        }
        _ => None,
    }
}

/// One step traversed upward from a field access base to its root object or value.
#[derive(Clone, Copy)]
enum Step {
    Load(u32),
    ByteOffset(u32),
}

/// The type of the object `addr` points at: a base of known type, or what a field loaded or addressed through such a reference refers to.
fn pointee(project: &Project, bases: &Bases, addr: &Expr, layouts: bool) -> Option<TypeKey> {
    pointee_at(project, bases, addr, layouts, 0)
}

fn pointee_at(
    project: &Project,
    bases: &Bases,
    addr: &Expr,
    layouts: bool,
    depth: usize,
) -> Option<TypeKey> {
    // The steps `addr` goes through, outermost first.
    let mut through: Vec<Step> = Vec::new();
    let mut at = addr;
    let mut ty = loop {
        match at {
            Expr::Var(var) => {
                if let Some(ty) = bases.objects.get(var) {
                    break *ty;
                }
                break global_kind(project, *var)
                    .and_then(|kind| layouts::object_of(project, kind))?;
            }
            Expr::AddrOf { var, cell: 0 } => {
                if let Some(ty) = bases.values.get(var) {
                    break *ty;
                }
                let Some(Kind::Value { ty, .. }) = global_kind(project, *var) else {
                    return None;
                };
                let key = TypeKey::of_name(ty).filter(|key| key.builtin().is_none())?;
                break project
                    .types
                    .get(&key)
                    .is_some_and(|facts| facts.is_value())
                    .then_some(key)?;
            }
            Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e,
            } => at = &**e,
            Expr::Sugar {
                kind:
                    ExprSugar::Field { .. }
                    | ExprSugar::Method
                    | ExprSugar::Property
                    | ExprSugar::Coalesce
                    | ExprSugar::NullConditional,
                e,
            } => at = &**e,
            Expr::Load {
                ty: Scalar::U64,
                addr: under,
                offset,
            } if through.len() < CHAIN => {
                through.push(Step::Load(*offset));
                at = &**under;
            }
            Expr::ByteOffset {
                addr: under,
                offset,
            } if layouts && through.len() < CHAIN => {
                let Expr::Const(c) = uncast64(offset) else {
                    return None;
                };
                let off = u32::try_from(c.bits).ok()?;
                if off > 0 {
                    through.push(Step::ByteOffset(off));
                }
                at = &**under;
            }
            other if layouts => {
                if !through.is_empty() {
                    if let Some(elem) = element_value_type(project, bases, other) {
                        break elem;
                    }
                }
                break root_object_type(project, bases, other, depth)?;
            }
            other if !through.is_empty() => break element_value_type(project, bases, other)?,
            _ => return None,
        }
    };
    for step in through.iter().rev() {
        ty = match step {
            Step::Load(offset) => referred(project, ty, *offset)?,
            Step::ByteOffset(offset) => embedded_value(project, ty, *offset)?,
        };
    }
    Some(ty)
}

/// The type an access of `bytes` bytes at `offset` of an object of type `ty` lies in, where no row of `ty` or of its bases says anything at those bytes.
// ⚠ Past the bytes `ty` holds the object may be of a type below it, whose field no row of `ty`
// states: the access keeps the form it has, as it does at the object's header. A value held in
// place has no header.
fn unrowed(project: &Project, ty: TypeKey, offset: u32, bytes: u32) -> Option<TypeKey> {
    let end = u64::from(offset) + u64::from(bytes);
    let value = (project.types.get(&ty)).is_some_and(|facts| facts.is_value());
    let header = if value { 0 } else { HEADER };
    if offset < header || bytes == 0 {
        return None;
    }
    let mut at = ty;
    for _ in 0..BASES {
        let rows = project.fields.get(&at).into_iter().flatten();
        let overlaps = |row: &FieldFacts| {
            u64::from(row.offset) < end
                && u64::from(offset) < u64::from(row.offset) + u64::from(row.bytes)
        };
        if rows.into_iter().any(overlaps) {
            return None;
        }
        let facts = project.types.get(&at)?;
        match facts.base.filter(|_| !facts.is_value()) {
            Some(base) => at = base,
            None => break,
        }
    }
    let row = FieldFacts {
        offset,
        bytes,
        kind: Kind::Unknown,
    };
    layouts::declarer(&project.types, ty, &row)
}

/// The type that declares the field starting at `offset` of an object of type `ty`, regardless of width.
fn field_at(project: &Project, ty: TypeKey, offset: u32) -> Option<TypeKey> {
    let mut ty = ty;
    for _ in 0..BASES {
        let rows = project.fields.get(&ty).into_iter().flatten();
        if rows.into_iter().any(|field| field.offset == offset) {
            return Some(ty);
        }
        let facts = project.types.get(&ty)?;
        if facts.is_value() {
            return None;
        }
        ty = facts.base?;
    }
    None
}

/// The script value type held in place by an array element address `addr`, whether the array is a local variable, a global, or a field load.
fn element_value_type(project: &Project, bases: &Bases, addr: &Expr) -> Option<TypeKey> {
    let Expr::Call {
        callee: ir::Callee::Intrinsic { name, .. },
        args,
        ..
    } = uncast64(addr)
    else {
        return None;
    };
    let [array, _] = args.as_slice() else {
        return None;
    };
    if name != "array_element_address" {
        return None;
    }
    match uncast64(array) {
        Expr::Var(var) => bases.elements.get(var).copied().or_else(|| {
            let kind = global_kind(project, *var)?;
            layouts::element_of(project, kind)
        }),
        Expr::Sugar {
            kind: ExprSugar::Field { owner },
            e,
        } => {
            let Expr::Load { offset, .. } = &**e else {
                return None;
            };
            let field = project.field(*owner, *offset)?;
            layouts::element_of(project, &field.kind)
        }
        _ => None,
    }
}

/// The type that declares the field an access of `bytes` bytes at `offset` through `addr` is of, where `addr` points at an object of known type or at an element of an array of values of one.
fn declared(
    project: &Project,
    bases: &Bases,
    addr: &Expr,
    offset: u32,
    bytes: u32,
    layouts: bool,
) -> Option<TypeKey> {
    let element = element_value_type(project, bases, addr);
    let ty = match element {
        // ⚠ All of an element is the element, which is no field of it: an enum's value is one.
        Some(ty) if layouts::within_element(project, ty, offset, bytes) => ty,
        Some(_) => return None,
        None => pointee(project, bases, addr, layouts)?,
    };
    match field_of(project, ty, offset, bytes) {
        Some((owner, _)) => Some(owner),
        None => unrowed(project, ty, offset, bytes),
    }
}

/// Whether `addr` (under 64-bit casts and field sugar) is a `ByteOffset` expression.
// ⚠ `print::field_base` formats a `ByteOffset` as `addr(ref ...)` or `(&...)`, which cannot take
// `.field` in C#; leaving a load/store whose direct base is `ByteOffset` unwrapped lets
// `print::place_of` peel the offset chain into `base.f_off1.f_off2`.
fn is_byte_offset(mut addr: &Expr) -> bool {
    loop {
        match addr {
            Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e,
            }
            | Expr::Sugar {
                kind: ExprSugar::Field { .. },
                e,
            } => addr = &**e,
            Expr::ByteOffset { .. } => return true,
            _ => return false,
        }
    }
}

/// Whether `addr` is a base expression `print::field_store_addr` accepts for `Group::Field`.
fn store_addr_accepted(addr: &Expr) -> bool {
    if is_byte_offset(addr) {
        return false;
    }
    match uncast64(addr) {
        Expr::Var(_)
        | Expr::AddrOf { cell: 0, .. }
        | Expr::NewObject(_)
        | Expr::Sugar {
            kind: ExprSugar::Field { .. } | ExprSugar::Method | ExprSugar::Property,
            ..
        } => true,
        Expr::Call { callee, .. } => match callee {
            ir::Callee::Local { .. } | ir::Callee::Import { .. } | ir::Callee::Virtual { .. } => {
                true
            }
            ir::Callee::Intrinsic { name, .. } => {
                name == "array_get_u64"
                    || name == "array_element_address"
                    || name.starts_with("try_cast<")
                    || name.starts_with("cast<")
            }
            _ => false,
        },
        _ => false,
    }
}

/// The type that declares the field a store writes, where it writes one whole and the printer accepts its base.
fn stored(project: &Project, bases: &Bases, s: &ir::Stmt, layouts: bool) -> Option<TypeKey> {
    match s {
        ir::Stmt::Store {
            kind, addr, offset, ..
        } if store_addr_accepted(addr) => {
            declared(project, bases, addr, *offset, kind.bytes(), layouts)
        }
        ir::Stmt::StoreBytes {
            addr,
            offset,
            bytes,
            ..
        } if store_addr_accepted(addr) => declared(project, bases, addr, *offset, *bytes, layouts),
        _ => None,
    }
}

/// Gives an integer constant that a store writes to a field the layouts prove a float's the kind of a float; its bits stay.
// ⚠ By the field's kind alone, which every access the layouts saw of it agrees on, never by the
// look of the bits.
fn float_constant(project: &Project, owner: TypeKey, s: &mut ir::Stmt) {
    let ir::Stmt::Store {
        kind: StoreKind::I32,
        offset,
        value: Expr::Const(c),
        ..
    } = s
    else {
        return;
    };
    let field = project.field(owner, *offset);
    let float = field.is_some_and(|field| field.bytes == 4 && field.kind == Kind::F32);
    // A 32-bit value, widened with its sign or without.
    let half = c.bits >> 32;
    if float && c.kind.is_integer() && (half == 0 || half == 0xFFFF_FFFF) {
        c.kind = Kind::F32;
    }
}

/// Gives the zero that a store writes whole to a field the layouts prove a reference's the kind of a reference, which is `null`; its bits stay.
// ⚠ By the field's kind alone: every access the layouts saw of it holds a reference, and eight
// zero bytes are a number only to a field that ever holds one.
fn null_constant(project: &Project, owner: TypeKey, s: &mut ir::Stmt) {
    let ir::Stmt::Store {
        kind: StoreKind::U64 | StoreKind::Ref,
        offset,
        value: Expr::Const(c),
        ..
    } = s
    else {
        return;
    };
    let field = project.field(owner, *offset);
    let reference = field.is_some_and(|field| {
        let held = matches!(
            field.kind,
            Kind::Object(_) | Kind::String | Kind::Array(_) | Kind::Pointer
        );
        field.bytes == 8 && held
    });
    if reference && c.bits == 0 {
        c.kind = Kind::Pointer;
    }
}

/// Moves the constant `byte_offset`s under an access of `bytes` bytes at `offset` from `addr` into the offset, where the access so moved is of a field the layouts have: the same bytes, reached as that field.
// ⚠ Only where it is a field: a place in a value held in place keeps the offsets it is reached by.
fn folded(project: &Project, bases: &Bases, addr: &mut Expr, offset: &mut u32, bytes: u32) {
    for _ in 0..CHAIN {
        let Expr::ByteOffset {
            addr: inner,
            offset: by,
        } = &*addr
        else {
            return;
        };
        let Expr::Const(c) = &**by else {
            return;
        };
        let at = u32::try_from(c.bits)
            .ok()
            .and_then(|by| offset.checked_add(by));
        let Some(at) = at.filter(|at| declared(project, bases, inner, *at, bytes, true).is_some())
        else {
            return;
        };
        if let Expr::ByteOffset { addr: inner, .. } = std::mem::replace(addr, Expr::GuidEmpty) {
            *addr = *inner;
            *offset = at;
        }
    }
}

/// [`folded`] over every access `stmt` makes itself.
fn fold(stmt: &mut tree::Stmt, project: &Project, bases: &Bases) {
    tree::own_exprs_mut(stmt, &mut |top| {
        top.walk_mut(&mut |e| match e {
            Expr::Load { ty, addr, offset } => folded(project, bases, addr, offset, ty.bytes()),
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } => folded(project, bases, addr, offset, *bytes),
            _ => {}
        });
    });
    match stmt {
        tree::Stmt::Simple(ir::Stmt::Store {
            kind, addr, offset, ..
        }) => folded(project, bases, addr, offset, kind.bytes()),
        tree::Stmt::Simple(ir::Stmt::StoreBytes {
            addr,
            offset,
            bytes,
            ..
        }) => folded(project, bases, addr, offset, *bytes),
        _ => {}
    }
}

/// Reads each load in `top` of a field the layouts have as the field, and standing field addresses `&f_X.f_Y` through a typed reference field; returns how many.
fn loads(top: &mut Expr, project: &Project, bases: &Bases, layouts: bool) -> usize {
    loads_in(top, false, project, bases, layouts)
}

/// Recursive implementation of [`loads`]; `in_place` is `true` when `e` is the address base of a `Load`/`LoadBytes`/`Store`/`ByteOffset`, where wrapping a `ByteOffset` in `ExprSugar::Field` would prevent `print::place_of` from peeling it cleanly.
fn loads_in(
    e: &mut Expr,
    in_place: bool,
    project: &Project,
    bases: &Bases,
    layouts: bool,
) -> usize {
    let mut read = 0;
    match e {
        Expr::Const(_)
        | Expr::Var(_)
        | Expr::GuidEmpty
        | Expr::AddrOf { .. }
        | Expr::ZeroSlots(_)
        | Expr::NewObject(_)
        | Expr::FunctionRef { .. }
        | Expr::BuiltinFunctionRef { .. }
        | Expr::StringConstant { .. }
        | Expr::BuiltinGlobal(_) => return 0,
        Expr::Sugar {
            kind: ExprSugar::Field { .. },
            e: inner,
        } => {
            match &mut **inner {
                Expr::Load { addr, .. } | Expr::LoadBytes { addr, .. } => {
                    read += loads_in(addr, true, project, bases, layouts);
                }
                Expr::ByteOffset { addr, offset } => {
                    read += loads_in(addr, true, project, bases, layouts);
                    read += loads_in(offset, false, project, bases, layouts);
                }
                other => {
                    read += loads_in(other, false, project, bases, layouts);
                }
            }
            return read;
        }
        Expr::Cast { to, e: inner } => {
            let propagate = in_place && matches!(to, Scalar::I64 | Scalar::U64);
            return loads_in(inner, propagate, project, bases, layouts);
        }
        Expr::Sugar { e: inner, .. }
        | Expr::Cell { base: inner, .. }
        | Expr::Truth(inner)
        | Expr::Unary { e: inner, .. }
        | Expr::ExtractBytes { value: inner, .. }
        | Expr::NewArray { len: inner, .. }
        | Expr::VirtualFunctionRef {
            receiver: inner, ..
        } => return loads_in(inner, false, project, bases, layouts),
        Expr::Binary { l, r, .. } => {
            read += loads_in(l, false, project, bases, layouts);
            read += loads_in(r, false, project, bases, layouts);
            return read;
        }
        Expr::Select { cond, then, els } => {
            read += loads_in(cond, false, project, bases, layouts);
            read += loads_in(then, false, project, bases, layouts);
            read += loads_in(els, false, project, bases, layouts);
            return read;
        }
        Expr::Cells(items) | Expr::Call { args: items, .. } => {
            for item in items {
                read += loads_in(item, false, project, bases, layouts);
            }
            return read;
        }
        Expr::Vector3(items) => {
            for item in items.iter_mut() {
                read += loads_in(item, false, project, bases, layouts);
            }
            return read;
        }
        Expr::Load { addr, .. } | Expr::LoadBytes { addr, .. } => {
            read += loads_in(addr, true, project, bases, layouts);
        }
        Expr::ByteOffset { addr, offset } => {
            read += loads_in(addr, true, project, bases, layouts);
            read += loads_in(offset, false, project, bases, layouts);
        }
    }
    let owner = match &*e {
        Expr::Load { ty, addr, offset } if !is_byte_offset(addr) => {
            declared(project, bases, addr, *offset, ty.bytes(), layouts)
        }
        Expr::LoadBytes {
            addr,
            offset,
            bytes,
        } if !is_byte_offset(addr) => declared(project, bases, addr, *offset, *bytes, layouts),
        Expr::ByteOffset { addr, offset }
            if !in_place
                && layouts
                && !is_byte_offset(addr)
                && !matches!(&**addr, Expr::Var(_) | Expr::AddrOf { .. }) =>
        {
            let off = match &**offset {
                Expr::Const(c) => u32::try_from(c.bits).ok(),
                _ => None,
            };
            off.and_then(|off| {
                let ty = pointee(project, bases, addr, true)?;
                field_at(project, ty, off)
            })
        }
        _ => None,
    };
    if let Some(owner) = owner {
        let load = std::mem::replace(e, Expr::GuidEmpty);
        *e = Expr::sugar(ExprSugar::Field { owner }, load);
        read += 1;
    }
    read
}

/// What one run did, each a count of accesses read as a field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    pub loads: usize,
    pub stores: usize,
}

/// Reads each access of a field the project's layouts prove as that field.
// `Stats` has no count of readings: what was read is traced.
pub fn run(f: &mut tree::Function, cx: &Context<'_>, _stats: &mut Stats) {
    if !cx.options.on(Pass::Fields) || f.head.incomplete.is_some() {
        return;
    }
    let done = apply_with(f, cx.project, cx.options.on(Pass::FieldLayouts));
    tracing::trace!(
        function = %f.head.name,
        loads = done.loads,
        stores = done.stores,
        "fields"
    );
}

fn apply_with(f: &mut tree::Function, project: &Project, layouts: bool) -> Found {
    let mut done = Found::default();
    if project.fields.is_empty() {
        return done;
    }
    let bases = objects(f, project);
    if !layouts
        && bases.objects.is_empty()
        && bases.values.is_empty()
        && bases.elements.is_empty()
        && project.programs.is_empty()
    {
        return done;
    }
    let mut work: Vec<&mut Vec<tree::Stmt>> = vec![&mut f.body];
    while let Some(list) = work.pop() {
        for stmt in list {
            if layouts {
                fold(stmt, project, &bases);
            }
            match &mut *stmt {
                tree::Stmt::Simple(
                    ir::Stmt::Store { addr, value, .. }
                    | ir::Stmt::StoreBytes { addr, value, .. }
                    | ir::Stmt::StoreF32Slots { addr, value, .. },
                ) => {
                    done.loads += loads_in(addr, true, project, &bases, layouts);
                    done.loads += loads_in(value, false, project, &bases, layouts);
                }
                tree::Stmt::Simple(ir::Stmt::StepI32 { addr, .. }) => {
                    done.loads += loads_in(addr, true, project, &bases, layouts);
                }
                other => {
                    tree::own_exprs_mut(other, &mut |top| {
                        done.loads += loads(top, project, &bases, layouts)
                    });
                }
            }
            let owner = match &*stmt {
                tree::Stmt::Simple(s) => stored(project, &bases, s, layouts),
                _ => None,
            };
            if let Some(owner) = owner {
                let kind = Group::Field { owner };
                let taken = std::mem::replace(stmt, tree::Stmt::Break);
                if let tree::Stmt::Simple(mut store) = taken {
                    float_constant(project, owner, &mut store);
                    null_constant(project, owner, &mut store);
                    let parts = vec![store];
                    *stmt = tree::Stmt::Sugar(Box::new(Sugar::Group { kind, parts }));
                    done.stores += 1;
                }
            }
            work.extend(tree::nested_mut(stmt));
        }
    }
    done
}

#[cfg(test)]
#[path = "fields_tests.rs"]
mod tests;

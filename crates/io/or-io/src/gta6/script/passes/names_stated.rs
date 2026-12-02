//! Roles from the types a natives list states: the handle a native's result is, and the parameters
//! a variable is passed as.

// ⚠ A stated type is the list's claim for another title's build, read where the cells agree, as
// the printer reads it to declare a local `Vehicle`: the name follows the same ways in, so a local
// declared `Vehicle` is named `vehicle`.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::ir::{Callee, Expr, Head, Kind, Scalar, Stmt, Var, Width};
use crate::gta6::script::names::{Names, NativeType};
use crate::gta6::script::{print, tree};

/// The handles of the world a list may name: a variable given two of them holds an `Entity`.
const ENTITIES: [&str; 5] = ["Entity", "Ped", "Vehicle", "Object", "Pickup"];

/// Whether `word` is the role word of any engine handle type a natives list names.
pub(super) fn is_handle_word(word: &str) -> bool {
    matches!(
        word,
        "entity"
            | "ped"
            | "vehicle"
            | "prop"
            | "object"
            | "pickup"
            | "persChar"
            | "propSet"
            | "player"
            | "cam"
            | "blip"
            | "interior"
            | "scrHandle"
            | "prompt"
            | "itemSet"
    )
}

/// The rounds a role is carried from one variable to another it is copied to.
const ROUNDS: usize = 8;

/// What one way a variable is given a value says it is.
#[derive(Clone, PartialEq, Eq)]
enum Way {
    /// A handle of the type the list names.
    Named(String),
    /// The value of another variable.
    Copy(Var),
    /// Nothing: zero cells, which any handle may be.
    Zero,
    Other,
}

/// The handle type a natives list states of each local of `body` whose every value comes from a native stating that type, copied or not, or zero; when `two_cell_only` is set, only two-cell `Kind::Handle` locals are included.
// ⚠ Every way in is counted: an assignment, what a handler catches, and an address taken, which
// may be written through and so is any value but where a native's stated pointer to a handle of
// one type is handed the address of a local as wide as that handle. A parameter also holds what
// its callers pass, and is never typed here.
pub(crate) fn handle_types(
    body: &[tree::Stmt],
    head: &Head,
    names: &Names,
    two_cell_only: bool,
) -> BTreeMap<Var, String> {
    let eligible = |var: &Var| {
        let own = matches!(var, Var::Local(_) | Var::Value { .. } | Var::Stack { .. });
        if !own {
            return false;
        }
        if !two_cell_only {
            return true;
        }
        head.vars
            .get(var)
            .is_some_and(|info| info.width == Width::Cells && info.kind == Kind::Handle)
    };
    let mut ways: BTreeMap<Var, Vec<Way>> = BTreeMap::new();
    tree::each_simple(body, &mut |s| match s {
        Stmt::Assign { target, value } if eligible(target) => {
            let way = way_in(value, names, two_cell_only);
            ways.entry(*target).or_default().push(way);
        }
        s => {
            for target in s.targets().iter().filter(|target| eligible(target)) {
                ways.entry(*target).or_default().push(Way::Other);
            }
        }
    });
    // The addresses a native's call hands, which its parameter's type says what of.
    let mut handed: BTreeSet<*const Expr> = BTreeSet::new();
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| match e {
            Expr::Call {
                callee: Callee::Native { hash, .. },
                args,
                ..
            } => {
                for (n, arg) in args.iter().enumerate() {
                    if let Expr::AddrOf { var, cell: 0 } = arg {
                        // Only an own variable as wide as the handle: a parameter holds what its
                        // callers pass, and one cell of a two-cell handle is half of one.
                        let wide = |cells: u32| {
                            (!two_cell_only || cells == 2)
                                && print::cells_of(&Expr::Var(*var), head) == Some(cells)
                        };
                        let way = (pointed(*hash, args, n, head, names))
                            .filter(|(_, cells)| eligible(var) && wide(*cells))
                            .map_or(Way::Other, |(ty, _)| Way::Named(ty));
                        ways.entry(*var).or_default().push(way);
                        handed.insert(std::ptr::from_ref(arg));
                    }
                }
            }
            Expr::AddrOf { var, .. } if !handed.contains(&std::ptr::from_ref(e)) => {
                ways.entry(*var).or_default().push(Way::Other);
            }
            _ => {}
        })
    });
    caught(body, &mut |var| {
        ways.entry(var).or_default().push(Way::Other)
    });
    let mut named: BTreeMap<Var, String> = BTreeMap::new();
    for _ in 0..ROUNDS {
        let mut grew = false;
        for (var, ways) in &ways {
            if !eligible(var) || named.contains_key(var) {
                continue;
            }
            if let Some(ty) = agreed(ways, &named) {
                named.insert(*var, ty);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    named
}

/// The role each local of `body` takes from the handle type a natives list states of every value it is given, copied or not, or zero: `vehicle` for a `Vehicle`, `entity` where two of the world's kinds.
pub(super) fn handles(body: &[tree::Stmt], head: &Head, names: &Names) -> BTreeMap<Var, String> {
    handle_types(body, head, names, false)
        .into_iter()
        .filter_map(|(var, ty)| Some((var, type_word(&ty)?)))
        .collect()
}

/// The handle type a native's stated pointer parameter `n` points at, with its cells, where every argument of the call fills the cells of its parameter.
fn pointed(
    hash: u64,
    args: &[Expr],
    n: usize,
    head: &Head,
    names: &Names,
) -> Option<(String, u32)> {
    let params = names.native_signature(hash)?.params.as_ref()?;
    let fits = params.len() == args.len()
        && (params.iter().zip(args)).all(|(p, arg)| print::cells_of(arg, head) == Some(p.ty.cells));
    let under = params.get(n)?.ty.ty.strip_suffix('*')?;
    let ty = NativeType::of(under.trim());
    let handle = ty.handle().filter(|_| fits)?;
    Some((handle.to_owned(), ty.cells))
}

/// Calls `f` on each variable a handler of `body` catches into.
fn caught(body: &[tree::Stmt], f: &mut impl FnMut(Var)) {
    tree::each_sugar(body, &mut |sugar| {
        if let tree::Sugar::Try { catches, .. } = sugar {
            catches
                .iter()
                .filter_map(|catch| catch.var)
                .for_each(&mut *f);
        }
    });
}

/// What a value given to a variable says it is: the handle a list states a native's whole result is, zero cells, or a copy.
fn way_in(value: &Expr, names: &Names, two_cell_only: bool) -> Way {
    match whole(value) {
        Expr::ZeroSlots(_) | Expr::GuidEmpty => Way::Zero,
        Expr::Var(var) => Way::Copy(*var),
        Expr::Call {
            callee: Callee::Native { hash, .. },
            returns: Some(cells),
            ..
        } if !two_cell_only || *cells == 2 => {
            let result = (names.native_signature(*hash)).and_then(|sig| sig.result.as_ref());
            match result
                .filter(|ty| ty.cells == *cells)
                .and_then(NativeType::handle)
            {
                Some(ty) => Way::Named(ty.to_owned()),
                None => Way::Other,
            }
        }
        _ => Way::Other,
    }
}

/// The role of the handle type a list states of the whole result of the native call `call`.
pub(super) fn result_type(call: &Expr, names: &Names) -> Option<String> {
    match way_in(call, names, false) {
        Way::Named(ty) => type_word(&ty),
        _ => None,
    }
}

/// `e` without the source readings and the 64-bit readings around it, which change no bit of a cell.
fn whole(e: &Expr) -> &Expr {
    let mut e = e;
    loop {
        match e {
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => e = &**inner,
            _ => return e,
        }
    }
}

/// The handle type every way says, a copy saying what its source was found to be; `None` where a way says another or nothing known.
fn agreed(ways: &[Way], named: &BTreeMap<Var, String>) -> Option<String> {
    let mut found: Option<&str> = None;
    for way in ways {
        let ty = match way {
            Way::Named(ty) => ty.as_str(),
            Way::Copy(var) => named.get(var)?.as_str(),
            Way::Zero => continue,
            Way::Other => return None,
        };
        found = match found {
            None => Some(ty),
            Some(held) if held == ty => Some(held),
            Some(held) if ENTITIES.contains(&held) && ENTITIES.contains(&ty) => Some("Entity"),
            Some(_) => return None,
        };
    }
    found.map(str::to_owned)
}

/// The one handle type the parameters a variable is passed as agree on, the narrowest where one is a kind of the world and the rest `Entity`; `None` where two say different things or one is no handle.
// ⚠ A value handed to an `Entity` and to a `Vehicle` is a vehicle: every vehicle is an entity, so
// the narrower parameter says more. Two narrower kinds, a `Ped` and a `Vehicle`, say nothing.
pub(super) fn narrowest(types: &BTreeSet<String>) -> Option<String> {
    let handles: Option<Vec<&str>> = (types.iter())
        .map(|ty| NativeType::of(ty).handle().map(|_| ty.as_str()))
        .collect();
    let handles = handles?;
    let narrow: BTreeSet<&str> = (handles.iter().copied())
        .filter(|ty| *ty != "Entity")
        .collect();
    let entity = handles.contains(&"Entity");
    let one = match (narrow.len(), entity) {
        (0, true) => "Entity",
        (1, false) => narrow.first().copied()?,
        (1, true) => narrow.first().copied().filter(|ty| ENTITIES.contains(ty))?,
        _ => return None,
    };
    type_word(one)
}

/// The name a variable holding a handle of the type a list spells takes: `vehicle` for `Vehicle`, `prop` for `Object`, whose own name is a word of C#.
pub(super) fn type_word(ty: &str) -> Option<String> {
    match ty {
        "Object" => Some("prop".to_owned()),
        ty => super::camel(ty),
    }
}

#[cfg(test)]
#[path = "names_stated_tests.rs"]
mod tests;

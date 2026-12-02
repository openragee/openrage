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

use super::super::class::{Class, Method, Unit};
use super::super::ir::{Callee, Expr, ExprSugar, FunctionKey, Stmt, TypeKey, Var};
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
}

impl Owners {
    fn of(unit: &Unit) -> Owners {
        let mut owners = Owners {
            functions: BTreeMap::new(),
            parents: BTreeMap::new(),
        };
        for method in &unit.functions {
            owners.functions.insert(method.function.head.at, None);
        }
        let mut open: Vec<&Class> = unit.classes.iter().collect();
        while let Some(class) = open.pop() {
            for method in &class.methods {
                owners
                    .functions
                    .insert(method.function.head.at, Some(class.key));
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
    pub(super) fn of(unit: &Unit, cx: &Context<'_>) -> Access {
        let owners = Owners::of(unit);
        let mut access = Access::default();
        let mut bodies: Vec<(Option<TypeKey>, &Method)> =
            unit.functions.iter().map(|method| (None, method)).collect();
        let mut open: Vec<&Class> = unit.classes.iter().collect();
        while let Some(class) = open.pop() {
            bodies.extend(class.methods.iter().map(|method| (Some(class.key), method)));
            open.extend(&class.nested);
        }
        for (caller, method) in bodies {
            access.read(&owners, caller, &method.function.body, unit.program, cx);
        }
        access
    }

    fn read(
        &mut self,
        owners: &Owners,
        caller: Option<TypeKey>,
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
            if !owners.within(caller, Some(owner)) {
                // ⚠ A field reached through a type is declared by it or by a base of it.
                let mut ty = Some(owner);
                let mut steps = 0;
                while let (Some(key), true) = (ty, steps < 64) {
                    access.fields.insert((key, offset));
                    ty = cx.project.types.get(&key).and_then(|facts| facts.base);
                    steps += 1;
                }
            }
        };
        let own_global = |var: &Var| matches!(var, Var::Global { program: p, .. } if *p == program);
        tree::each_expr(body, &mut |top| {
            top.walk(&mut |e| match e {
                Expr::Call {
                    callee: Callee::Local { at, .. },
                    ..
                } => reached(self, *at),
                Expr::FunctionRef { program: p, at } if *p == program => reached(self, *at),
                Expr::Sugar {
                    kind: ExprSugar::Field { owner },
                    e,
                } => {
                    if let Expr::Load { offset, .. } = &**e {
                        field(self, *owner, *offset);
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
        });
        tree::each_sugar(body, &mut |sugar| {
            let Sugar::Group { kind, parts } = sugar else {
                return;
            };
            let made = match kind {
                Group::Field { owner } => Some(*owner),
                // The fields an initialiser gives values are the made object's.
                Group::Construct => parts.iter().find_map(made_type),
                _ => None,
            };
            let Some(owner) = made else {
                return;
            };
            for s in parts {
                if let Stmt::Store { offset, .. } = s {
                    field(self, owner, *offset);
                }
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

/// The type of the object a statement of an initialiser makes, where it makes one.
fn made_type(s: &Stmt) -> Option<TypeKey> {
    let Stmt::Assign { value, .. } = s else {
        return None;
    };
    match value {
        Expr::NewObject(ty) => TypeKey::of_name(&ty.name),
        _ => None,
    }
}

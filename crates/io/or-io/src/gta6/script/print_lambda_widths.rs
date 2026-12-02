//! A field of a closure object that is no one whole cell: the low bytes of a cell, or several
//! whole cells. Read away as a variable of its own where each store writes the field whole and
//! each load reads within it: the variable then holds what the field's bytes did.

use super::*;

/// How a field that is no one whole cell is stored and read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// The low bytes of a cell, as `Scalar` reads them: each store writes that many, each load no more.
    Narrow(Scalar),
    /// This many whole cells, stored and read at once, and read one cell at a time.
    Cells(u32),
}

impl Shape {
    /// The shape of a field of `bytes` bytes of `kind`, where it is one: a narrow field held as its own kind reads its bytes where that kind is one of that width.
    // ⚠ The variable holds the bytes widened as its reading widens them, and a load of that
    // reading is the variable itself: a declaration of another reading would widen them otherwise.
    pub(super) fn of(bytes: u32, kind: &Kind) -> Option<Shape> {
        const OWN: [Scalar; 7] = [
            Scalar::I8,
            Scalar::U8,
            Scalar::I16,
            Scalar::U16,
            Scalar::I32,
            Scalar::U32,
            Scalar::F32,
        ];
        let own =
            (OWN.into_iter()).find(|scalar| scalar.bytes() == bytes && scalar.kind() == *kind);
        match bytes {
            1 => Some(Shape::Narrow(own.unwrap_or(Scalar::U8))),
            2 => Some(Shape::Narrow(own.unwrap_or(Scalar::U16))),
            4 => Some(Shape::Narrow(own.unwrap_or(Scalar::I32))),
            b if b >= 16 && b.is_multiple_of(8) => Some(Shape::Cells(b / 8)),
            _ => None,
        }
    }

    /// The variable a field of this shape is read as, of `kind`: a narrow one of its reading's kind where `kind` is a number of another.
    pub(super) fn info(self, kind: &Kind) -> VarInfo {
        let several = matches!(
            kind,
            Kind::Aggregate(_) | Kind::Value { .. } | Kind::Vector | Kind::Handle
        );
        match self {
            Shape::Narrow(scalar) => VarInfo {
                // A truth, a hash and an enum read alike under every reading of their width.
                kind: match matches!(kind, Kind::Bool | Kind::Hash | Kind::Value { .. }) {
                    true => kind.clone(),
                    false => scalar.kind(),
                },
                single: true,
                ..VarInfo::new(Width::Cell)
            },
            Shape::Cells(cells) => VarInfo {
                kind: match several {
                    true => kind.clone(),
                    false => Kind::Aggregate(cells),
                },
                ..VarInfo::new(Width::Cells)
            },
        }
    }

    /// The bytes a field of this shape takes.
    pub(super) fn bytes(self) -> u32 {
        match self {
            Shape::Narrow(scalar) => scalar.bytes(),
            Shape::Cells(cells) => cells * 8,
        }
    }

    /// The local slots a variable of this shape takes.
    pub(super) fn slots(self) -> u32 {
        match self {
            Shape::Narrow(_) => 1,
            Shape::Cells(cells) => cells,
        }
    }

    /// What a variable of this shape starts as: the zero a field starts as.
    pub(super) fn zero(self, kind: &Kind) -> Expr {
        match self {
            Shape::Narrow(_) => Expr::Const(Const {
                bits: 0,
                kind: kind.clone(),
            }),
            Shape::Cells(cells) => Expr::ZeroSlots(cells),
        }
    }

    /// The value a variable of this shape is assigned where the four bytes of its field were stepped one up, or one down where `down`: what a load of them reads after; `None` where the field is no integer of four bytes.
    // ⚠ The step works on the four bytes as an int: a field of a float's bits or of fewer bytes
    // is no variable a step can name.
    pub(super) fn stepped(self, var: Var, down: bool) -> Option<Expr> {
        let Shape::Narrow(at @ (Scalar::I32 | Scalar::U32)) = self else {
            return None;
        };
        Some(Expr::Binary {
            op: if down { BinOp::Sub } else { BinOp::Add },
            at: at.kind(),
            l: Box::new(Expr::Var(var)),
            r: Box::new(Expr::Const(Const::i32(1))),
        })
    }

    /// The value a variable of this shape is assigned where the field was stored `value`: the low bytes the store wrote.
    // A narrow load widens what it reads as a cast of the same scalar does: the variable holds
    // the bytes stored, widened as a load of them is.
    pub(super) fn stored(self, value: Expr) -> Expr {
        match self {
            Shape::Narrow(to) => match &value {
                Expr::Cast { to: was, .. } if *was == to => value,
                // The number itself, as its low bytes read back.
                Expr::Const(c) if c.bits == widened(to, c.bits) => value,
                _ => Expr::Cast {
                    to,
                    e: Box::new(value),
                },
            },
            Shape::Cells(_) => value,
        }
    }
}

/// The offset and the value of a store that writes a field of `object` of a shape of `shapes` whole.
pub(super) fn shaped_store<'s>(
    s: &'s Stmt,
    object: Var,
    shapes: &dyn Fn(u32) -> Option<Shape>,
) -> Option<(u32, &'s Expr)> {
    let (addr, offset, value, whole) = match s {
        Stmt::Store {
            kind,
            addr,
            offset,
            value,
        } => (addr, *offset, value, narrow_of(*kind)?),
        Stmt::StoreBytes {
            addr,
            offset,
            bytes,
            value,
        } if bytes.is_multiple_of(8) => (addr, *offset, value, *bytes),
        _ => return None,
    };
    // A narrow field is of four bytes at most and one of cells of sixteen at least.
    let fits = shapes(offset).is_some_and(|shape| shape.bytes() == whole)
        && *underneath(addr) == Expr::Var(object);
    fits.then_some((offset, value))
}

/// The bits a load of `to` gives of a cell that holds `bits`.
fn widened(to: Scalar, bits: u64) -> u64 {
    match to {
        Scalar::I8 => bits as i8 as i64 as u64,
        Scalar::U8 => u64::from(bits as u8),
        Scalar::I16 => bits as i16 as i64 as u64,
        Scalar::U16 => u64::from(bits as u16),
        Scalar::I32 => bits as i32 as i64 as u64,
        Scalar::U32 | Scalar::F32 => u64::from(bits as u32),
        Scalar::I64 | Scalar::U64 | Scalar::F64 => bits,
    }
}

/// The bytes a narrow store writes.
fn narrow_of(kind: StoreKind) -> Option<u32> {
    match kind {
        StoreKind::U8 | StoreKind::U16 | StoreKind::I32 => Some(kind.bytes()),
        StoreKind::U64 | StoreKind::Ref => None,
    }
}

/// Whether `offset` falls within a field of several cells of `shapes`, past its first byte or at it: a whole cell read there is one cell of the field.
pub(super) fn in_cells(shapes: &BTreeMap<u32, Shape>, offset: u32) -> bool {
    (shapes.range(..=offset).next_back())
        .is_some_and(|(at, shape)| matches!(shape, Shape::Cells(cells) if offset - at < cells * 8))
}

/// The offsets of the fields of `shapes` a statement or an expression of `body` stores or loads through `object`.
pub(super) fn touched(
    body: &[tree::Stmt],
    object: Var,
    shapes: &BTreeMap<u32, Shape>,
) -> BTreeSet<u32> {
    let mut found = BTreeSet::new();
    let within = |offset: u32, found: &mut BTreeSet<u32>| {
        for (at, shape) in shapes {
            if offset >= *at && offset - *at < shape.bytes() {
                found.insert(*at);
            }
        }
    };
    tree::each_simple(body, &mut |s| match s {
        Stmt::Store { addr, offset, .. }
        | Stmt::StoreBytes { addr, offset, .. }
        | Stmt::StepI32 { addr, offset, .. }
            if *underneath(addr) == Expr::Var(object) =>
        {
            within(*offset, &mut found);
        }
        _ => {}
    });
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| match e {
            Expr::Load { addr, offset, .. } | Expr::LoadBytes { addr, offset, .. }
                if *underneath(addr) == Expr::Var(object) =>
            {
                within(*offset, &mut found);
            }
            _ => {}
        });
    });
    found
}

/// Reads each store among what `stmt` holds itself that writes a field of `shaped` whole as the assignment of that field's variable, and each step of an int field as its variable's.
pub(super) fn assign(stmt: &mut tree::Stmt, object: Var, shaped: &BTreeMap<u32, (Var, Shape)>) {
    if shaped.is_empty() {
        return;
    }
    let shapes = |offset: u32| shaped.get(&offset).map(|(_, shape)| *shape);
    let target_of = |s: &Stmt| {
        let offset = match s {
            Stmt::StepI32 { addr, offset, down } if *underneath(addr) == Expr::Var(object) => {
                let (var, shape) = shaped.get(offset)?;
                shape.stepped(*var, *down)?;
                *offset
            }
            _ => shaped_store(s, object, &shapes)?.0,
        };
        shaped.get(&offset).map(|(var, shape)| (*var, Some(*shape)))
    };
    through::assign_where(stmt, &target_of);
}

/// Reads each load through `object` within a field of `shaped` as that field's variable: whole where it reads the field as it was stored, else the part it reads.
pub(super) fn read(top: &mut Expr, object: Var, shaped: &BTreeMap<u32, (Var, Shape)>) {
    if shaped.is_empty() {
        return;
    }
    top.walk_mut(&mut |e| {
        let read = match &*e {
            Expr::Load { ty, addr, offset } if *underneath(addr) == Expr::Var(object) => {
                part(shaped, *ty, *offset)
            }
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } if *underneath(addr) == Expr::Var(object) => match shaped.get(offset) {
                Some((var, Shape::Cells(cells))) if *bytes == cells * 8 => Some(Expr::Var(*var)),
                _ => None,
            },
            _ => None,
        };
        if let Some(read) = read {
            *e = read;
        }
    });
    let values: BTreeSet<Var> = shaped.values().map(|(var, _)| *var).collect();
    unwrapped(top, &values);
}

/// Takes a field's reading off what is now one of `values`, or a cast or a cell of one.
pub(super) fn unwrapped(top: &mut Expr, values: &BTreeSet<Var>) {
    top.walk_mut(&mut |e| {
        let alone = match &*e {
            Expr::Sugar {
                kind: ExprSugar::Field { .. },
                e: inner,
            } if var_of(inner).is_some_and(|var| values.contains(&var)) => Some((**inner).clone()),
            _ => None,
        };
        if let Some(alone) = alone {
            *e = alone;
        }
    });
}

/// The variable `e` is, or reads part of as a cast or one cell of it.
fn var_of(e: &Expr) -> Option<Var> {
    match e {
        Expr::Var(var) => Some(*var),
        Expr::Cast { e: inner, .. } | Expr::Cell { base: inner, .. } => match &**inner {
            Expr::Var(var) => Some(*var),
            _ => None,
        },
        _ => None,
    }
}

/// What a load of `ty` at `offset` reads of the variable of the field of `shaped` it falls within, where it reads within what was stored.
pub(super) fn part(shaped: &BTreeMap<u32, (Var, Shape)>, ty: Scalar, offset: u32) -> Option<Expr> {
    if let Some((var, Shape::Narrow(stored))) = shaped.get(&offset) {
        if ty.bytes() > stored.bytes() {
            return None;
        }
        let var = Expr::Var(*var);
        return Some(match ty == *stored {
            true => var,
            false => Expr::Cast {
                to: ty,
                e: Box::new(var),
            },
        });
    }
    if !matches!(ty, Scalar::U64 | Scalar::I64) {
        return None;
    }
    shaped.iter().find_map(|(at, (var, shape))| {
        let Shape::Cells(cells) = shape else {
            return None;
        };
        let into = offset.checked_sub(*at)?;
        (into.is_multiple_of(8) && into / 8 < *cells).then(|| Expr::Cell {
            base: Box::new(Expr::Var(*var)),
            index: into / 8,
        })
    })
}

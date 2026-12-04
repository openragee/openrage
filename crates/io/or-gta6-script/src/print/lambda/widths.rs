//! A field of a closure object that is no one whole cell: the low bytes of a cell, or several
//! whole cells. Read away as a variable of its own where each store writes the field whole and
//! each load reads within it: the variable then holds what the field's bytes did.

use super::*;

/// How a field that is no one whole cell is stored and read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// The low bytes of a cell, as `Scalar` reads them: each store writes that many, each load no more.
    Narrow(Scalar),
    /// Twelve bytes held in two cells, such as a `Vector3`: stored and read whole as 12 bytes, or read in parts within those 12 bytes.
    Bytes12,
    /// This many whole cells, stored and read at once, and read one cell or sub-cell part at a time.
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
            8 if matches!(kind, Kind::Value { cells: 1, .. } | Kind::Aggregate(1)) => {
                Some(Shape::Cells(1))
            }
            12 => Some(Shape::Bytes12),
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
            Shape::Bytes12 => VarInfo {
                kind: match several {
                    true => kind.clone(),
                    false => Kind::Aggregate(2),
                },
                ..VarInfo::new(Width::Cells)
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
            Shape::Bytes12 => 12,
            Shape::Cells(cells) => cells * 8,
        }
    }

    /// The local slots a variable of this shape takes.
    pub(super) fn slots(self) -> u32 {
        match self {
            Shape::Narrow(_) => 1,
            Shape::Bytes12 => 2,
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
            Shape::Bytes12 => Expr::ZeroSlots(2),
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
            Shape::Bytes12 | Shape::Cells(_) => value,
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
        } => (addr, *offset, value, kind.bytes()),
        Stmt::StoreBytes {
            addr,
            offset,
            bytes,
            value,
        } if *bytes == 12 || bytes.is_multiple_of(8) => (addr, *offset, value, *bytes),
        _ => return None,
    };
    let fits = shapes(offset).is_some_and(|shape| shape.bytes() == whole)
        && *underneath(addr) == Expr::Var(object);
    fits.then_some((offset, value))
}

/// The offset of the field of `object` whose address `addr` is: `object` at 0, or `byte_offset(object, offset)`.
pub(super) fn field_offset(addr: &Expr, object: Var) -> Option<u32> {
    match underneath(addr) {
        Expr::Var(var) if *var == object => Some(0),
        Expr::ByteOffset { addr, offset } if *underneath(addr) == Expr::Var(object) => {
            let Expr::Const(c) = &**offset else {
                return None;
            };
            u32::try_from(c.bits).ok()
        }
        _ => None,
    }
}

/// The offset and shape of a `ZeroBytes` statement that clears a multi-byte field of `object` whole.
pub(super) fn shaped_zero(
    s: &Stmt,
    object: Var,
    shapes: &dyn Fn(u32) -> Option<Shape>,
) -> Option<(u32, Shape)> {
    let Stmt::ZeroBytes { addr, bytes } = s else {
        return None;
    };
    let offset = field_offset(addr, object)?;
    let shape = shapes(offset)?;
    (matches!(shape, Shape::Bytes12 | Shape::Cells(_)) && shape.bytes() == *bytes)
        .then_some((offset, shape))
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

/// Whether `offset` falls within a field of several cells or 12 bytes of `shapes` at a cell boundary within it: a whole cell read there is one cell of the field.
pub(super) fn in_cells(shapes: &BTreeMap<u32, Shape>, offset: u32) -> bool {
    (shapes.range(..=offset).next_back()).is_some_and(|(at, shape)| match shape {
        Shape::Cells(cells) => offset - at < cells * 8,
        Shape::Bytes12 => offset == *at,
        Shape::Narrow(_) => false,
    })
}

/// The offsets of the fields of `shapes` a statement or an expression of `body` stores, clears or loads through `object`.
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
        Stmt::ZeroBytes { addr, .. } => {
            if let Some(offset) = field_offset(addr, object) {
                within(offset, &mut found);
            }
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

/// Reads each store or whole clear among what `stmt` holds itself that writes a field of `shaped` whole as the assignment of that field's variable, and each step of an int field as its variable's.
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
    let zero_one = |s: &mut Stmt| {
        let Some((offset, shape)) = shaped_zero(s, object, &shapes) else {
            return;
        };
        let Some((var, _)) = shaped.get(&offset) else {
            return;
        };
        *s = Stmt::Assign {
            target: *var,
            value: Expr::ZeroSlots(shape.slots()),
        };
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
                Some((var, shape @ (Shape::Bytes12 | Shape::Cells(_))))
                    if *bytes == shape.bytes() =>
                {
                    Some(Expr::Var(*var))
                }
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

/// Takes a field's reading off what is now one of `values`, or a cast, a cell or extracted bytes of one.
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

/// The variable `e` is, or reads part of as a cast, one cell or extracted bytes of it.
fn var_of(e: &Expr) -> Option<Var> {
    match e {
        Expr::Var(var) => Some(*var),
        Expr::Cell { base: inner, .. } | Expr::ExtractBytes { value: inner, .. } => {
            match &**inner {
                Expr::Var(var) => Some(*var),
                _ => None,
            }
        }
        Expr::Cast { e: inner, .. } => match &**inner {
            Expr::Var(var) => Some(*var),
            Expr::ExtractBytes { value, .. } | Expr::Cell { base: value, .. } => match &**value {
                Expr::Var(var) => Some(*var),
                _ => None,
            },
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
    let width = ty.bytes();
    shaped.iter().find_map(|(at, (var, shape))| {
        let into = offset.checked_sub(*at)?;
        let total = match shape {
            Shape::Narrow(_) => return None,
            Shape::Bytes12 => 12,
            Shape::Cells(cells) => cells.checked_mul(8)?,
        };
        let end = into.checked_add(width)?;
        if end > total {
            return None;
        }
        if width == 8 {
            if !into.is_multiple_of(8) {
                return None;
            }
            let cell = match shape {
                Shape::Cells(1) => Expr::Var(*var),
                _ => Expr::Cell {
                    base: Box::new(Expr::Var(*var)),
                    index: into / 8,
                },
            };
            return Some(match ty {
                Scalar::U64 | Scalar::I64 => cell,
                _ => Expr::Cast {
                    to: ty,
                    e: Box::new(cell),
                },
            });
        }
        if into / 8 != (end - 1) / 8 {
            return None;
        }
        let extracted = Expr::ExtractBytes {
            value: Box::new(Expr::Var(*var)),
            offset: into,
            bytes: width,
        };
        Some(match ty {
            Scalar::U8 | Scalar::U16 | Scalar::U32 => extracted,
            _ => Expr::Cast {
                to: ty,
                e: Box::new(extracted),
            },
        })
    })
}

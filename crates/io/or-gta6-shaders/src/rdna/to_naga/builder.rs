//! Expression and statement builder for lowering RDNA instructions into a naga function.

use naga::{
    BinaryOperator as Bo, Block, Expression as E, Handle, Literal, MathFunction as Mf,
    RelationalFunction, ScalarKind, Span, Statement, UnaryOperator as Uo,
};

use super::TAU;

/// A function's expressions and statements as they are built, with the `Emit` of those not yet covered.
#[derive(Default)]
pub(super) struct Builder {
    pub(super) fun: naga::Function,
    blocks: Vec<Block>,
    pending: Option<(Handle<E>, Handle<E>)>,
    /// How many operators deep each expression is written where it is used, by its index.
    depths: Vec<u8>,
}

/// The deepest tree of operators a statement is written with: a deeper one is given a name, so
/// it is written once on a line of its own. naga's writers recurse a frame for every operand.
const MAX_DEPTH: u8 = 12;

impl Builder {
    pub(super) fn new() -> Self {
        Self {
            blocks: vec![Block::new()],
            ..Self::default()
        }
    }

    pub(super) fn emit(&mut self, expression: E) -> Handle<E> {
        // naga refuses an `Emit` of an expression in scope from the start.
        let covered = !expression.needs_pre_emit();
        if !covered {
            self.flush();
        }
        let depths = &self.depths;
        let of = |operand: &Handle<E>| depths.get(operand.index()).copied().unwrap_or(0);
        // A load, a literal or an access is written as it stands or once: nothing is under it.
        let mut depth = match &expression {
            E::Binary { left, right, .. } => 1 + of(left).max(of(right)),
            E::Unary { expr, .. } | E::As { expr, .. } => 1 + of(expr),
            E::Select {
                condition,
                accept,
                reject,
            } => 1 + of(condition).max(of(accept)).max(of(reject)),
            E::Math {
                arg, arg1, arg2, ..
            } => 1 + (arg1.iter().chain(arg2)).fold(of(arg), |deep, operand| deep.max(of(operand))),
            _ => 0,
        };
        let handle = self.fun.expressions.append(expression, Span::UNDEFINED);
        if depth > MAX_DEPTH {
            (self.fun.named_expressions).insert(handle, format!("t{}", handle.index()));
            depth = 0;
        }
        self.depths.resize(handle.index() + 1, 0);
        self.depths[handle.index()] = depth;
        if covered {
            self.pending = Some((self.pending.map_or(handle, |(first, _)| first), handle));
        }
        handle
    }

    /// An expression a statement gives its value, which no `Emit` covers.
    pub(super) fn result(&mut self, expression: E) -> Handle<E> {
        self.flush();
        self.fun.expressions.append(expression, Span::UNDEFINED)
    }

    pub(super) fn flush(&mut self) {
        if let Some((first, last)) = self.pending.take() {
            if let Some(block) = self.blocks.last_mut() {
                block.push(
                    Statement::Emit(naga::Range::new_from_bounds(first, last)),
                    Span::UNDEFINED,
                );
            }
        }
    }

    pub(super) fn push(&mut self, statement: Statement) {
        self.flush();
        if let Some(block) = self.blocks.last_mut() {
            block.push(statement, Span::UNDEFINED);
        }
    }

    pub(super) fn open(&mut self) {
        self.flush();
        self.blocks.push(Block::new());
    }

    pub(super) fn close(&mut self) -> Block {
        self.flush();
        self.blocks.pop().unwrap_or_default()
    }

    /// How many statements the open block holds.
    pub(super) fn written(&self) -> usize {
        self.blocks.last().map_or(0, Block::len)
    }

    /// Closes the open block as a block of its own in the one around it.
    pub(super) fn close_run(&mut self) {
        let run = self.close();
        if !run.is_empty() {
            self.push(Statement::Block(run));
        }
    }

    pub(super) fn finish(mut self) -> naga::Function {
        self.flush();
        self.fun.body = self.blocks.drain(..).next().unwrap_or_default();
        self.fun
    }

    pub(super) fn u32(&mut self, word: u32) -> Handle<E> {
        self.emit(E::Literal(Literal::U32(word)))
    }

    pub(super) fn f32(&mut self, value: f32) -> Handle<E> {
        self.emit(E::Literal(Literal::F32(value)))
    }

    pub(super) fn cast(&mut self, expr: Handle<E>, kind: ScalarKind) -> Handle<E> {
        self.emit(E::As {
            expr,
            kind,
            convert: None,
        })
    }

    /// A value converted, not reread: an integer to the nearest float, a float truncated and clamped.
    pub(super) fn convert(&mut self, expr: Handle<E>, kind: ScalarKind) -> Handle<E> {
        self.emit(E::As {
            expr,
            kind,
            convert: Some(4),
        })
    }

    pub(super) fn float(&mut self, bits: Handle<E>) -> Handle<E> {
        self.cast(bits, ScalarKind::Float)
    }

    pub(super) fn bits(&mut self, value: Handle<E>) -> Handle<E> {
        self.cast(value, ScalarKind::Uint)
    }

    pub(super) fn sint(&mut self, bits: Handle<E>) -> Handle<E> {
        self.cast(bits, ScalarKind::Sint)
    }

    pub(super) fn bin(&mut self, op: Bo, left: Handle<E>, right: Handle<E>) -> Handle<E> {
        // ⚠ A shift by 32 or more is undefined on a device: a computed count is held to five
        // bits, as the hardware's own shifts hold theirs. A stated one is a 64-bit word's.
        let computed = !matches!(self.fun.expressions[right], E::Literal(_));
        let right = match op {
            Bo::ShiftLeft | Bo::ShiftRight if computed => {
                let mask = self.u32(31);
                self.emit(E::Binary {
                    op: Bo::And,
                    left: right,
                    right: mask,
                })
            }
            _ => right,
        };
        self.emit(E::Binary { op, left, right })
    }

    pub(super) fn un(&mut self, op: Uo, expr: Handle<E>) -> Handle<E> {
        self.emit(E::Unary { op, expr })
    }

    pub(super) fn math(&mut self, fun: Mf, args: &[Handle<E>]) -> Handle<E> {
        self.emit(E::Math {
            fun,
            arg: args[0],
            arg1: args.get(1).copied(),
            arg2: args.get(2).copied(),
            arg3: None,
        })
    }

    pub(super) fn select(
        &mut self,
        condition: Handle<E>,
        accept: Handle<E>,
        reject: Handle<E>,
    ) -> Handle<E> {
        self.emit(E::Select {
            condition,
            accept,
            reject,
        })
    }

    pub(super) fn index(&mut self, base: Handle<E>, index: u32) -> Handle<E> {
        self.emit(E::AccessIndex { base, index })
    }

    pub(super) fn load(&mut self, pointer: Handle<E>) -> Handle<E> {
        self.emit(E::Load { pointer })
    }

    pub(super) fn ne0(&mut self, value: Handle<E>) -> Handle<E> {
        let zero = self.u32(0);
        self.bin(Bo::NotEqual, value, zero)
    }

    /// A boolean as the dword 1 or 0.
    pub(super) fn flag(&mut self, condition: Handle<E>) -> Handle<E> {
        let (one, zero) = (self.u32(1), self.u32(0));
        self.select(condition, one, zero)
    }

    pub(super) fn not(&mut self, value: Handle<E>) -> Handle<E> {
        self.un(Uo::BitwiseNot, value)
    }

    pub(super) fn lnot(&mut self, condition: Handle<E>) -> Handle<E> {
        self.un(Uo::LogicalNot, condition)
    }

    /// `left` shifted by the low five bits of `by`; `left` is read signed for an arithmetic shift.
    pub(super) fn shift(
        &mut self,
        op: Bo,
        signed: bool,
        left: Handle<E>,
        by: Handle<E>,
    ) -> Handle<E> {
        let mask = self.u32(31);
        let by = self.bin(Bo::And, by, mask);
        if !signed {
            return self.bin(op, left, by);
        }
        let left = self.sint(left);
        let value = self.bin(op, left, by);
        self.bits(value)
    }

    /// The low `width` bits set, every bit for a width of 32 or more.
    pub(super) fn low_bits(&mut self, width: Handle<E>) -> Handle<E> {
        let (one, limit, all) = (self.u32(1), self.u32(32), self.u32(u32::MAX));
        let shifted = self.shift(Bo::ShiftLeft, false, one, width);
        let mask = self.bin(Bo::Subtract, shifted, one);
        let whole = self.bin(Bo::GreaterEqual, width, limit);
        self.select(whole, all, mask)
    }

    /// `op` over the float readings of two patterns, as a pattern.
    pub(super) fn fbin(&mut self, op: Bo, a: Handle<E>, b: Handle<E>) -> Handle<E> {
        let (a, b) = (self.float(a), self.float(b));
        let value = self.bin(op, a, b);
        self.bits(value)
    }

    /// `fun` over the float readings of `args`, as a pattern.
    pub(super) fn fmath(&mut self, fun: Mf, args: &[Handle<E>]) -> Handle<E> {
        let args: Vec<_> = args.iter().map(|&arg| self.float(arg)).collect();
        let value = self.math(fun, &args);
        self.bits(value)
    }

    /// `a * b` over floats, with the legacy rule that a zero operand gives zero whatever the other is.
    pub(super) fn mul_legacy(&mut self, a: Handle<E>, b: Handle<E>) -> Handle<E> {
        let zero = self.f32(0.0);
        let (za, zb) = (self.bin(Bo::Equal, a, zero), self.bin(Bo::Equal, b, zero));
        let either = self.bin(Bo::LogicalOr, za, zb);
        let product = self.bin(Bo::Multiply, a, b);
        self.select(either, zero, product)
    }

    /// `a * b + c` over float readings, the product rounded before the sum.
    pub(super) fn mad(
        &mut self,
        legacy: bool,
        a: Handle<E>,
        b: Handle<E>,
        c: Handle<E>,
    ) -> Handle<E> {
        let (a, b, c) = (self.float(a), self.float(b), self.float(c));
        let product = match legacy {
            true => self.mul_legacy(a, b),
            false => self.bin(Bo::Multiply, a, b),
        };
        let value = self.bin(Bo::Add, product, c);
        self.bits(value)
    }

    /// The high dword of the 64-bit product of two dwords, by 16-bit limbs.
    pub(super) fn mul_hi(&mut self, signed: bool, a: Handle<E>, b: Handle<E>) -> Handle<E> {
        let (sixteen, low) = (self.u32(16), self.u32(0xFFFF));
        let (al, ah) = (
            self.bin(Bo::And, a, low),
            self.bin(Bo::ShiftRight, a, sixteen),
        );
        let (bl, bh) = (
            self.bin(Bo::And, b, low),
            self.bin(Bo::ShiftRight, b, sixteen),
        );
        let (ll, lh) = (
            self.bin(Bo::Multiply, al, bl),
            self.bin(Bo::Multiply, al, bh),
        );
        let (hl, hh) = (
            self.bin(Bo::Multiply, ah, bl),
            self.bin(Bo::Multiply, ah, bh),
        );
        let carried = self.bin(Bo::ShiftRight, ll, sixteen);
        let (lh_low, hl_low) = (self.bin(Bo::And, lh, low), self.bin(Bo::And, hl, low));
        let cross = self.bin(Bo::Add, carried, lh_low);
        let cross = self.bin(Bo::Add, cross, hl_low);
        let carry = self.bin(Bo::ShiftRight, cross, sixteen);
        let (lh_high, hl_high) = (
            self.bin(Bo::ShiftRight, lh, sixteen),
            self.bin(Bo::ShiftRight, hl, sixteen),
        );
        let mut high = self.bin(Bo::Add, hh, lh_high);
        high = self.bin(Bo::Add, high, hl_high);
        high = self.bin(Bo::Add, high, carry);
        if signed {
            // Read unsigned, a negative operand counts the other one 2^32 times too many.
            let zero = self.u32(0);
            for (x, other) in [(a, b), (b, a)] {
                let top = self.u32(31);
                let sign = self.bin(Bo::ShiftRight, x, top);
                let negative = self.ne0(sign);
                let excess = self.select(negative, other, zero);
                high = self.bin(Bo::Subtract, high, excess);
            }
        }
        high
    }

    /// One of the ten bitwise functions the scalar group names, `None` for another word.
    pub(super) fn logic(&mut self, kind: &str, a: Handle<E>, b: Handle<E>) -> Option<Handle<E>> {
        let (op, invert_a, invert_b, invert) = match kind {
            "and" => (Bo::And, false, false, false),
            "or" => (Bo::InclusiveOr, false, false, false),
            "xor" => (Bo::ExclusiveOr, false, false, false),
            "andn1" => (Bo::And, true, false, false),
            "andn2" => (Bo::And, false, true, false),
            "orn1" => (Bo::InclusiveOr, true, false, false),
            "orn2" => (Bo::InclusiveOr, false, true, false),
            "nand" => (Bo::And, false, false, true),
            "nor" => (Bo::InclusiveOr, false, false, true),
            "xnor" => (Bo::ExclusiveOr, false, false, true),
            _ => return None,
        };
        let a = if invert_a { self.not(a) } else { a };
        let b = if invert_b { self.not(b) } else { b };
        let value = self.bin(op, a, b);
        Some(if invert { self.not(value) } else { value })
    }

    /// An integer comparison by its word in a mnemonic.
    pub(super) fn icmp(
        &mut self,
        rel: &str,
        signed: bool,
        a: Handle<E>,
        b: Handle<E>,
    ) -> Option<Handle<E>> {
        let op = match rel {
            "eq" => Bo::Equal,
            "lg" | "ne" => Bo::NotEqual,
            "gt" => Bo::Greater,
            "ge" => Bo::GreaterEqual,
            "lt" => Bo::Less,
            "le" => Bo::LessEqual,
            "f" => return Some(self.emit(E::Literal(Literal::Bool(false)))),
            "tru" | "t" => return Some(self.emit(E::Literal(Literal::Bool(true)))),
            _ => return None,
        };
        let (a, b) = match signed {
            true => (self.sint(a), self.sint(b)),
            false => (a, b),
        };
        Some(self.bin(op, a, b))
    }

    pub(super) fn is_nan(&mut self, argument: Handle<E>) -> Handle<E> {
        self.emit(E::Relational {
            fun: RelationalFunction::IsNan,
            argument,
        })
    }

    /// A float comparison by its word in a mnemonic, over two patterns; the `n` forms are true of a NaN.
    pub(super) fn fcmp(&mut self, rel: &str, a: Handle<E>, b: Handle<E>) -> Option<Handle<E>> {
        let (a, b) = (self.float(a), self.float(b));
        let (base, negate) = match rel.strip_prefix('n') {
            Some(base @ ("ge" | "lg" | "gt" | "le" | "eq" | "lt")) => (base, true),
            _ => (rel, false),
        };
        let value = match base {
            "lt" => self.bin(Bo::Less, a, b),
            "eq" => self.bin(Bo::Equal, a, b),
            "le" => self.bin(Bo::LessEqual, a, b),
            "gt" => self.bin(Bo::Greater, a, b),
            "ge" => self.bin(Bo::GreaterEqual, a, b),
            "lg" => {
                let (less, greater) = (self.bin(Bo::Less, a, b), self.bin(Bo::Greater, a, b));
                self.bin(Bo::LogicalOr, less, greater)
            }
            "o" | "u" => {
                let (na, nb) = (self.is_nan(a), self.is_nan(b));
                let unordered = self.bin(Bo::LogicalOr, na, nb);
                match base {
                    "u" => unordered,
                    _ => self.lnot(unordered),
                }
            }
            "f" => self.emit(E::Literal(Literal::Bool(false))),
            "tru" | "t" => self.emit(E::Literal(Literal::Bool(true))),
            _ => return None,
        };
        Some(if negate { self.lnot(value) } else { value })
    }

    /// Whether the float pattern `x` is of a class `mask` selects: bit 0 a signalling NaN, 1 a quiet
    /// one, 2 and 9 the infinities, 3 and 8 the normals, 4 and 7 the denormals, 5 and 6 the zeros.
    pub(super) fn class(&mut self, x: Handle<E>, mask: Handle<E>) -> Handle<E> {
        let (s31, s23, s22) = (self.u32(31), self.u32(23), self.u32(22));
        let (one, nil, byte) = (self.u32(1), self.u32(0), self.u32(0xFF));
        let sign = self.bin(Bo::ShiftRight, x, s31);
        let negative = self.ne0(sign);
        let shifted = self.bin(Bo::ShiftRight, x, s23);
        let exponent = self.bin(Bo::And, shifted, byte);
        let low = self.u32(0x7F_FFFF);
        let mantissa = self.bin(Bo::And, x, low);
        // The class by sign, the negative one first.
        let mut classes = [nil; 4];
        for (class, pair) in classes.iter_mut().zip([(2, 9), (3, 8), (4, 7), (5, 6)]) {
            let (n, p) = (self.u32(pair.0), self.u32(pair.1));
            *class = self.select(negative, n, p);
        }
        let [infinity, normal, denormal, zero] = classes;
        let quiet = self.bin(Bo::ShiftRight, mantissa, s22);
        let nan = self.bin(Bo::And, quiet, one);
        let no_mantissa = self.bin(Bo::Equal, mantissa, nil);
        let top = self.bin(Bo::Equal, exponent, byte);
        let bottom = self.bin(Bo::Equal, exponent, nil);
        let special = self.select(no_mantissa, infinity, nan);
        let small = self.select(no_mantissa, zero, denormal);
        let finite = self.select(bottom, small, normal);
        let class = self.select(top, special, finite);
        let bit = self.bin(Bo::ShiftRight, mask, class);
        let bit = self.bin(Bo::And, bit, one);
        self.ne0(bit)
    }

    /// One of the four values the hardware gives for a direction's face of a cube: the face's
    /// number, its two coordinates before the division, and twice the major axis.
    pub(super) fn cube(
        &mut self,
        name: &str,
        x: Handle<E>,
        y: Handle<E>,
        z: Handle<E>,
    ) -> Handle<E> {
        let (x, y, z) = (self.float(x), self.float(y), self.float(z));
        let (ax, ay, az) = (
            self.math(Mf::Abs, &[x]),
            self.math(Mf::Abs, &[y]),
            self.math(Mf::Abs, &[z]),
        );
        let (over_x, over_y) = (
            self.bin(Bo::GreaterEqual, az, ax),
            self.bin(Bo::GreaterEqual, az, ay),
        );
        let z_major = self.bin(Bo::LogicalAnd, over_x, over_y);
        let y_major = self.bin(Bo::GreaterEqual, ay, ax);
        let zero = self.f32(0.0);
        let (xn, yn, zn) = (
            self.bin(Bo::Less, x, zero),
            self.bin(Bo::Less, y, zero),
            self.bin(Bo::Less, z, zero),
        );
        let (on_z, on_y, on_x) = match name {
            "v_cubeid_f32" => {
                let faces = [5.0, 4.0, 3.0, 2.0, 1.0, 0.0].map(|face| self.f32(face));
                (
                    self.select(zn, faces[0], faces[1]),
                    self.select(yn, faces[2], faces[3]),
                    self.select(xn, faces[4], faces[5]),
                )
            }
            "v_cubesc_f32" => {
                let (nx, nz) = (self.un(Uo::Negate, x), self.un(Uo::Negate, z));
                (self.select(zn, nx, x), x, self.select(xn, z, nz))
            }
            "v_cubetc_f32" => {
                let (ny, nz) = (self.un(Uo::Negate, y), self.un(Uo::Negate, z));
                (ny, self.select(yn, nz, z), ny)
            }
            _ => {
                let two = self.f32(2.0);
                (
                    self.bin(Bo::Multiply, z, two),
                    self.bin(Bo::Multiply, y, two),
                    self.bin(Bo::Multiply, x, two),
                )
            }
        };
        let rest = self.select(y_major, on_y, on_x);
        let value = self.select(z_major, on_z, rest);
        self.bits(value)
    }

    /// `v_perm_b32`: each byte of the result is the byte of the two sources its selector byte
    /// numbers (the second source's four first), a source byte's sign spread for 8 to 11, zero
    /// for 12 and every bit for more.
    pub(super) fn perm(
        &mut self,
        high: Handle<E>,
        low: Handle<E>,
        selector: Handle<E>,
    ) -> Handle<E> {
        let (byte, three, one, zero) = (self.u32(0xFF), self.u32(3), self.u32(1), self.u32(0));
        let (four, eight, twelve, thirteen) =
            (self.u32(4), self.u32(8), self.u32(12), self.u32(13));
        let mut out = zero;
        for i in 0..4u32 {
            let at = self.u32(8 * i);
            let moved = self.bin(Bo::ShiftRight, selector, at);
            let sel = self.bin(Bo::And, moved, byte);
            let within = self.bin(Bo::And, sel, three);
            let by = self.bin(Bo::Multiply, within, eight);
            let (from_low, from_high) = (
                self.bin(Bo::ShiftRight, low, by),
                self.bin(Bo::ShiftRight, high, by),
            );
            let in_low = self.bin(Bo::Less, sel, four);
            let chosen = self.select(in_low, from_low, from_high);
            let data = self.bin(Bo::And, chosen, byte);
            // Selectors 8 to 11 spread the top bit of bytes 1, 3, 5 and 7.
            let two = self.u32(2);
            let (low_pair, upper) = (
                self.bin(Bo::Less, within, two),
                self.bin(Bo::And, within, one),
            );
            let word = self.select(low_pair, low, high);
            let (bit15, bit31) = (self.u32(15), self.u32(31));
            let odd = self.bin(Bo::NotEqual, upper, zero);
            let place = self.select(odd, bit31, bit15);
            let top = self.bin(Bo::ShiftRight, word, place);
            let sign = self.bin(Bo::And, top, one);
            let spread = self.bin(Bo::Multiply, sign, byte);
            let (is_sign, is_zero, is_ones) = (
                self.bin(Bo::GreaterEqual, sel, eight),
                self.bin(Bo::Equal, sel, twelve),
                self.bin(Bo::GreaterEqual, sel, thirteen),
            );
            let mut value = self.select(is_sign, spread, data);
            value = self.select(is_zero, zero, value);
            value = self.select(is_ones, byte, value);
            let placed = self.bin(Bo::ShiftLeft, value, at);
            out = self.bin(Bo::InclusiveOr, out, placed);
        }
        out
    }

    /// A sum or a difference of two dwords and a carry or borrow in, with the one out.
    pub(super) fn carried(
        &mut self,
        name: &str,
        a: Handle<E>,
        b: Handle<E>,
        carry: Option<Handle<E>>,
    ) -> Option<(Handle<E>, Handle<E>)> {
        let (x, y, subtract) = match name {
            "v_add_co_u32" | "v_addc_co_u32" => (a, b, false),
            "v_sub_co_u32" | "v_subb_co_u32" => (a, b, true),
            "v_subrev_co_u32" | "v_subbrev_co_u32" => (b, a, true),
            _ => return None,
        };
        let carry = match carry {
            Some(set) => self.flag(set),
            None => self.u32(0),
        };
        Some(match subtract {
            false => {
                let partial = self.bin(Bo::Add, x, y);
                let sum = self.bin(Bo::Add, partial, carry);
                let (first, second) = (
                    self.bin(Bo::Less, partial, x),
                    self.bin(Bo::Less, sum, partial),
                );
                (sum, self.bin(Bo::LogicalOr, first, second))
            }
            true => {
                let partial = self.bin(Bo::Subtract, x, y);
                let difference = self.bin(Bo::Subtract, partial, carry);
                let (first, second) = (
                    self.bin(Bo::Greater, y, x),
                    self.bin(Bo::Greater, carry, partial),
                );
                (difference, self.bin(Bo::LogicalOr, first, second))
            }
        })
    }

    /// The pattern an arithmetic instruction writes from its sources' patterns, `None` for one not lowered.
    pub(super) fn alu(&mut self, name: &str, s: &[Handle<E>]) -> Option<Handle<E>> {
        self.alu_float(name, s)
            .or_else(|| self.alu_int(name, s))
            .or_else(|| self.alu_bits(name, s))
            .or_else(|| self.alu_cvt(name, s))
    }

    /// Floating-point arithmetic, min/max/med, transcendentals, and cube-map helpers.
    fn alu_float(&mut self, name: &str, s: &[Handle<E>]) -> Option<Handle<E>> {
        Some(match (name, s) {
            ("v_add_f32", &[a, b]) => self.fbin(Bo::Add, a, b),
            ("v_sub_f32", &[a, b]) => self.fbin(Bo::Subtract, a, b),
            ("v_subrev_f32", &[a, b]) => self.fbin(Bo::Subtract, b, a),
            ("v_mul_f32", &[a, b]) => self.fbin(Bo::Multiply, a, b),
            ("v_mul_legacy_f32", &[a, b]) => {
                let (a, b) = (self.float(a), self.float(b));
                let value = self.mul_legacy(a, b);
                self.bits(value)
            }
            // A NaN operand gives the other ([`Builder::fminmax`]).
            ("v_min_f32", &[a, b]) => self.fminmax(Mf::Min, a, b),
            ("v_max_f32", &[a, b]) => self.fminmax(Mf::Max, a, b),
            ("v_min3_f32", &[a, b, c]) => {
                let first = self.fminmax(Mf::Min, a, b);
                self.fminmax(Mf::Min, first, c)
            }
            ("v_max3_f32", &[a, b, c]) => {
                let first = self.fminmax(Mf::Max, a, b);
                self.fminmax(Mf::Max, first, c)
            }
            ("v_med3_f32", &[a, b, c]) => {
                let (low, high) = (self.fmath(Mf::Min, &[a, b]), self.fmath(Mf::Max, &[a, b]));
                let capped = self.fmath(Mf::Min, &[high, c]);
                self.fmath(Mf::Max, &[low, capped])
            }
            ("v_mad_f32", &[a, b, c]) => self.mad(false, a, b, c),
            ("v_mad_legacy_f32", &[a, b, c]) => self.mad(true, a, b, c),
            ("v_fma_f32", &[a, b, c]) => self.fmath(Mf::Fma, &[a, b, c]),
            ("v_fract_f32", &[a]) => {
                // The hardware returns the largest float below one where the subtraction rounds to one.
                let (x, below_one) = (self.float(a), self.f32(f32::from_bits(0x3F7F_FFFF)));
                let fraction = self.math(Mf::Fract, &[x]);
                let value = self.math(Mf::Min, &[fraction, below_one]);
                self.bits(value)
            }
            ("v_trunc_f32", &[a]) => self.fmath(Mf::Trunc, &[a]),
            ("v_ceil_f32", &[a]) => self.fmath(Mf::Ceil, &[a]),
            ("v_floor_f32", &[a]) => self.fmath(Mf::Floor, &[a]),
            ("v_rndne_f32", &[a]) => self.fmath(Mf::Round, &[a]),
            ("v_sqrt_f32", &[a]) => self.fmath(Mf::Sqrt, &[a]),
            ("v_rsq_f32", &[a]) => self.fmath(Mf::InverseSqrt, &[a]),
            ("v_exp_f32", &[a]) => self.fmath(Mf::Exp2, &[a]),
            ("v_log_f32", &[a]) => self.fmath(Mf::Log2, &[a]),
            ("v_sin_f32" | "v_cos_f32", &[a]) => {
                // The operand is in turns: reduced to half a turn either way, then scaled.
                let x = self.float(a);
                let whole = self.math(Mf::Round, &[x]);
                let part = self.bin(Bo::Subtract, x, whole);
                let tau = self.f32(TAU);
                let angle = self.bin(Bo::Multiply, part, tau);
                let fun = if name == "v_sin_f32" {
                    Mf::Sin
                } else {
                    Mf::Cos
                };
                let value = self.math(fun, &[angle]);
                self.bits(value)
            }
            ("v_rcp_f32" | "v_rcp_iflag_f32", &[a]) => {
                let one = self.u32(1f32.to_bits());
                self.fbin(Bo::Divide, one, a)
            }
            ("v_cubeid_f32" | "v_cubesc_f32" | "v_cubetc_f32" | "v_cubema_f32", &[x, y, z]) => {
                self.cube(name, x, y, z)
            }
            _ => return None,
        })
    }

    /// Integer arithmetic, 16-bit/24-bit multiply-add, and integer min/max/med.
    fn alu_int(&mut self, name: &str, s: &[Handle<E>]) -> Option<Handle<E>> {
        Some(match (name, s) {
            ("v_add_u32", &[a, b]) => self.bin(Bo::Add, a, b),
            ("v_sub_u32", &[a, b]) => self.bin(Bo::Subtract, a, b),
            ("v_subrev_u32", &[a, b]) => self.bin(Bo::Subtract, b, a),
            ("v_mul_lo_u32" | "v_mul_lo_i32", &[a, b]) => self.bin(Bo::Multiply, a, b),
            // A 16-bit sum, difference or product is the low half of the 32-bit one.
            ("v_add_u16" | "v_sub_u16" | "v_subrev_u16" | "v_mul_lo_u16", &[a, b]) => {
                let whole = match name {
                    "v_add_u16" => self.bin(Bo::Add, a, b),
                    "v_sub_u16" => self.bin(Bo::Subtract, a, b),
                    "v_subrev_u16" => self.bin(Bo::Subtract, b, a),
                    _ => self.bin(Bo::Multiply, a, b),
                };
                let low = self.u32(0xFFFF);
                self.bin(Bo::And, whole, low)
            }
            ("v_mad_u32_u24", &[a, b, c]) => {
                let low = self.u32(0xFF_FFFF);
                let (a, b) = (self.bin(Bo::And, a, low), self.bin(Bo::And, b, low));
                let product = self.bin(Bo::Multiply, a, b);
                self.bin(Bo::Add, product, c)
            }
            ("v_mad_i32_i24", &[a, b, c]) => {
                let eight = self.u32(8);
                let mut wide = [a, b];
                for x in &mut wide {
                    let up = self.bin(Bo::ShiftLeft, *x, eight);
                    *x = self.shift(Bo::ShiftRight, true, up, eight);
                }
                let product = self.bin(Bo::Multiply, wide[0], wide[1]);
                self.bin(Bo::Add, product, c)
            }
            ("v_mul_hi_u32", &[a, b]) => self.mul_hi(false, a, b),
            ("v_mul_hi_i32", &[a, b]) => self.mul_hi(true, a, b),
            ("v_mul_u32_u24", &[a, b]) => {
                let low = self.u32(0xFF_FFFF);
                let (a, b) = (self.bin(Bo::And, a, low), self.bin(Bo::And, b, low));
                self.bin(Bo::Multiply, a, b)
            }
            ("v_mul_i32_i24", &[a, b]) => {
                let eight = self.u32(8);
                let mut wide = [a, b];
                for x in &mut wide {
                    let up = self.bin(Bo::ShiftLeft, *x, eight);
                    *x = self.shift(Bo::ShiftRight, true, up, eight);
                }
                self.bin(Bo::Multiply, wide[0], wide[1])
            }
            ("v_min_u32", &[a, b]) => self.math(Mf::Min, &[a, b]),
            ("v_max_u32", &[a, b]) => self.math(Mf::Max, &[a, b]),
            ("v_min_i32" | "v_max_i32", &[a, b]) => {
                let (a, b) = (self.sint(a), self.sint(b));
                let fun = if name == "v_min_i32" {
                    Mf::Min
                } else {
                    Mf::Max
                };
                let value = self.math(fun, &[a, b]);
                self.bits(value)
            }
            ("v_min3_u32", &[a, b, c]) => {
                let first = self.math(Mf::Min, &[a, b]);
                self.math(Mf::Min, &[first, c])
            }
            ("v_max3_u32", &[a, b, c]) => {
                let first = self.math(Mf::Max, &[a, b]);
                self.math(Mf::Max, &[first, c])
            }
            ("v_med3_u32", &[a, b, c]) => {
                let (low, high) = (self.math(Mf::Min, &[a, b]), self.math(Mf::Max, &[a, b]));
                let capped = self.math(Mf::Min, &[high, c]);
                self.math(Mf::Max, &[low, capped])
            }
            ("v_min3_i32" | "v_max3_i32" | "v_med3_i32", &[a, b, c]) => {
                let (a, b, c) = (self.sint(a), self.sint(b), self.sint(c));
                let value = match name {
                    "v_min3_i32" => {
                        let first = self.math(Mf::Min, &[a, b]);
                        self.math(Mf::Min, &[first, c])
                    }
                    "v_max3_i32" => {
                        let first = self.math(Mf::Max, &[a, b]);
                        self.math(Mf::Max, &[first, c])
                    }
                    _ => {
                        let (low, high) =
                            (self.math(Mf::Min, &[a, b]), self.math(Mf::Max, &[a, b]));
                        let capped = self.math(Mf::Min, &[high, c]);
                        self.math(Mf::Max, &[low, capped])
                    }
                };
                self.bits(value)
            }
            ("v_lshl_add_u32", &[a, b, c]) => {
                let shifted = self.shift(Bo::ShiftLeft, false, a, b);
                self.bin(Bo::Add, shifted, c)
            }
            ("v_add_lshl_u32", &[a, b, c]) => {
                let sum = self.bin(Bo::Add, a, b);
                self.shift(Bo::ShiftLeft, false, sum, c)
            }
            ("v_add3_u32", &[a, b, c]) => {
                let sum = self.bin(Bo::Add, a, b);
                self.bin(Bo::Add, sum, c)
            }
            ("v_xad_u32", &[a, b, c]) => {
                let either = self.bin(Bo::ExclusiveOr, a, b);
                self.bin(Bo::Add, either, c)
            }
            _ => return None,
        })
    }

    /// Bitwise logic, shifts, bitfield extract/insert, bit-count/find, align, and byte permute.
    fn alu_bits(&mut self, name: &str, s: &[Handle<E>]) -> Option<Handle<E>> {
        Some(match (name, s) {
            ("v_mov_b32", &[a]) => a,
            ("v_and_b32", &[a, b]) => self.bin(Bo::And, a, b),
            ("v_or_b32", &[a, b]) => self.bin(Bo::InclusiveOr, a, b),
            ("v_xor_b32", &[a, b]) => self.bin(Bo::ExclusiveOr, a, b),
            ("v_xnor_b32", &[a, b]) => {
                let value = self.bin(Bo::ExclusiveOr, a, b);
                self.not(value)
            }
            ("v_lshlrev_b32", &[a, b]) => self.shift(Bo::ShiftLeft, false, b, a),
            ("v_lshrrev_b32", &[a, b]) => self.shift(Bo::ShiftRight, false, b, a),
            ("v_ashrrev_i32", &[a, b]) => self.shift(Bo::ShiftRight, true, b, a),
            ("v_lshrrev_b16" | "v_lshlrev_b16", &[a, b]) => {
                // A 16-bit value in the low half of its register, moved by the low four bits of a count.
                let (low, most) = (self.u32(0xFFFF), self.u32(15));
                let (value, by) = (self.bin(Bo::And, b, low), self.bin(Bo::And, a, most));
                match name {
                    "v_lshrrev_b16" => self.bin(Bo::ShiftRight, value, by),
                    _ => {
                        let moved = self.bin(Bo::ShiftLeft, value, by);
                        self.bin(Bo::And, moved, low)
                    }
                }
            }
            ("v_not_b32", &[a]) => self.not(a),
            ("v_bfrev_b32", &[a]) => self.math(Mf::ReverseBits, &[a]),
            ("v_ffbl_b32", &[a]) => self.math(Mf::FirstTrailingBit, &[a]),
            ("v_bfe_u32", &[a, offset, width]) => {
                let low = self.u32(31);
                let width = self.bin(Bo::And, width, low);
                let mask = self.low_bits(width);
                let shifted = self.shift(Bo::ShiftRight, false, a, offset);
                self.bin(Bo::And, shifted, mask)
            }
            ("v_bfe_i32", &[a, offset, width]) => {
                // The field moved to the top of the dword and back down with its sign; no bits, no value.
                let (low, word, zero) = (self.u32(31), self.u32(32), self.u32(0));
                let width = self.bin(Bo::And, width, low);
                let spare = self.bin(Bo::Subtract, word, width);
                let field = self.shift(Bo::ShiftRight, false, a, offset);
                let top = self.shift(Bo::ShiftLeft, false, field, spare);
                let signed = self.shift(Bo::ShiftRight, true, top, spare);
                let none = self.bin(Bo::Equal, width, zero);
                self.select(none, zero, signed)
            }
            ("v_bfi_b32", &[mask, a, b]) => {
                let (kept, inverse) = (self.bin(Bo::And, mask, a), self.not(mask));
                let rest = self.bin(Bo::And, inverse, b);
                self.bin(Bo::InclusiveOr, kept, rest)
            }
            ("v_lshl_or_b32", &[a, b, c]) => {
                let shifted = self.shift(Bo::ShiftLeft, false, a, b);
                self.bin(Bo::InclusiveOr, shifted, c)
            }
            ("v_and_or_b32", &[a, b, c]) => {
                let both = self.bin(Bo::And, a, b);
                self.bin(Bo::InclusiveOr, both, c)
            }
            ("v_or3_b32", &[a, b, c]) => {
                let either = self.bin(Bo::InclusiveOr, a, b);
                self.bin(Bo::InclusiveOr, either, c)
            }
            ("v_xor3_b32", &[a, b, c]) => {
                let either = self.bin(Bo::ExclusiveOr, a, b);
                self.bin(Bo::ExclusiveOr, either, c)
            }
            ("v_bfm_b32", &[a, b]) => {
                let low = self.u32(31);
                let width = self.bin(Bo::And, a, low);
                let mask = self.low_bits(width);
                self.shift(Bo::ShiftLeft, false, mask, b)
            }
            ("v_alignbit_b32", &[a, b, c]) => {
                // The 64 bits of the first source over the second, moved right, low dword kept.
                let (low, word, zero) = (self.u32(31), self.u32(32), self.u32(0));
                let by = self.bin(Bo::And, c, low);
                let spare = self.bin(Bo::Subtract, word, by);
                let (kept, carried) = (
                    self.bin(Bo::ShiftRight, b, by),
                    self.shift(Bo::ShiftLeft, false, a, spare),
                );
                let joined = self.bin(Bo::InclusiveOr, kept, carried);
                let none = self.bin(Bo::Equal, by, zero);
                self.select(none, b, joined)
            }
            ("v_bcnt_u32_b32", &[a, b]) => {
                let count = self.math(Mf::CountOneBits, &[a]);
                self.bin(Bo::Add, count, b)
            }
            ("v_ffbh_u32", &[a]) => {
                // The first set bit counted from the top, and every bit set where there is none.
                let (zero, none) = (self.u32(0), self.u32(u32::MAX));
                let leading = self.math(Mf::CountLeadingZeros, &[a]);
                let empty = self.bin(Bo::Equal, a, zero);
                self.select(empty, none, leading)
            }
            ("v_ffbh_i32", &[a]) => {
                // The first bit unlike the sign counted from the top, and every bit set where none is.
                let (most, none, zero) = (self.u32(31), self.u32(u32::MAX), self.u32(0));
                let sign = self.shift(Bo::ShiftRight, true, a, most);
                let unlike = self.bin(Bo::ExclusiveOr, a, sign);
                let leading = self.math(Mf::CountLeadingZeros, &[unlike]);
                let empty = self.bin(Bo::Equal, unlike, zero);
                self.select(empty, none, leading)
            }
            ("v_alignbyte_b32", &[a, b, c]) => {
                // [`v_alignbit_b32`] by whole bytes, three at most.
                let (three, eight, word, zero) =
                    (self.u32(3), self.u32(8), self.u32(32), self.u32(0));
                let bytes = self.bin(Bo::And, c, three);
                let by = self.bin(Bo::Multiply, bytes, eight);
                let spare = self.bin(Bo::Subtract, word, by);
                let (kept, carried) = (
                    self.bin(Bo::ShiftRight, b, by),
                    self.shift(Bo::ShiftLeft, false, a, spare),
                );
                let joined = self.bin(Bo::InclusiveOr, kept, carried);
                let none = self.bin(Bo::Equal, by, zero);
                self.select(none, b, joined)
            }
            ("v_perm_b32", &[a, b, c]) => self.perm(a, b, c),
            _ => return None,
        })
    }

    /// Scalar and packed numeric conversions (`v_cvt_*`).
    fn alu_cvt(&mut self, name: &str, s: &[Handle<E>]) -> Option<Handle<E>> {
        Some(match (name, s) {
            ("v_cvt_f32_i32", &[a]) => {
                let a = self.sint(a);
                let value = self.convert(a, ScalarKind::Float);
                self.bits(value)
            }
            ("v_cvt_f32_u32", &[a]) => {
                let value = self.convert(a, ScalarKind::Float);
                self.bits(value)
            }
            (
                "v_cvt_f32_ubyte0" | "v_cvt_f32_ubyte1" | "v_cvt_f32_ubyte2" | "v_cvt_f32_ubyte3",
                &[a],
            ) => {
                let byte = u32::from(name.as_bytes()[name.len() - 1] - b'0');
                let (by, low) = (self.u32(8 * byte), self.u32(0xFF));
                let shifted = self.bin(Bo::ShiftRight, a, by);
                let byte = self.bin(Bo::And, shifted, low);
                let value = self.convert(byte, ScalarKind::Float);
                self.bits(value)
            }
            // naga's conversion truncates, clamps to the integer's range and reads a NaN as zero, as the hardware does.
            ("v_cvt_u32_f32", &[a]) => {
                let x = self.float(a);
                self.convert(x, ScalarKind::Uint)
            }
            ("v_cvt_i32_f32" | "v_cvt_flr_i32_f32" | "v_cvt_rpi_i32_f32", &[a]) => {
                let mut x = self.float(a);
                if name == "v_cvt_rpi_i32_f32" {
                    let half = self.f32(0.5);
                    x = self.bin(Bo::Add, x, half);
                }
                if name != "v_cvt_i32_f32" {
                    x = self.math(Mf::Floor, &[x]);
                }
                let value = self.convert(x, ScalarKind::Sint);
                self.bits(value)
            }
            ("v_cvt_f32_f16", &[a]) => self.float_of_half(a),
            ("v_cvt_pk_u8_f32", &[a, b, c]) => {
                // The float as a byte, into the byte of the third source the second one numbers.
                let (x, least, most) = (self.float(a), self.f32(0.0), self.f32(255.0));
                let clamped = self.math(Mf::Clamp, &[x, least, most]);
                let byte = self.convert(clamped, ScalarKind::Uint);
                let (three, eight, ones) = (self.u32(3), self.u32(8), self.u32(0xFF));
                let which = self.bin(Bo::And, b, three);
                let by = self.bin(Bo::Multiply, which, eight);
                let (mask, placed) = (
                    self.bin(Bo::ShiftLeft, ones, by),
                    self.bin(Bo::ShiftLeft, byte, by),
                );
                let hole = self.not(mask);
                let kept = self.bin(Bo::And, c, hole);
                self.bin(Bo::InclusiveOr, kept, placed)
            }
            _ => return None,
        })
    }
}

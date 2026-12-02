//! Vector ALU, comparison, lane/wave fold, interpolation, and export lowering (VOP1/2/3/3P/C, VINTRP, EXP).

use naga::{
    BinaryOperator as Bo, Block, DerivativeAxis, DerivativeControl, Expression as E, Handle,
    Literal, MathFunction as Mf, Scalar, ScalarKind, Span, Statement, TypeInner,
    UnaryOperator as Uo, VectorSize,
};

use super::super::halves::Rounding;
use super::super::wave;
use super::super::{
    form, half_function, half_word, is_half, refused, vector, Cx, Done, Inst, NotTranslated,
    Operand, Permuted, Quad, Reg, Value, Waved, MRTZ, MRT_COUNT, NULL_TARGET, PAIR_SWAP, PARAM0,
    POS0, POS1, PRIM, REBUILT, REGISTER_ARRAY, ROW_SHR_1, VCC, WAVE,
};
use crate::rdna::sym::{self, Sym};

/// Operands of a two-source vector instruction (VOP2).
#[derive(Clone, Copy)]
pub(super) struct Vop2Op {
    pub(super) dst: u8,
    pub(super) src0: Operand,
    pub(super) src1: u8,
    pub(super) extra: Option<u32>,
}

/// Operands and modifiers of a three-source vector instruction (VOP3).
#[derive(Clone, Copy)]
pub(super) struct Vop3Op {
    pub(super) dst: u8,
    pub(super) srcs: [Operand; 3],
    pub(super) abs: u8,
    pub(super) neg: u8,
    pub(super) opsel: u8,
    pub(super) clamp: bool,
    pub(super) omod: u8,
    pub(super) count: usize,
}

/// Operands and modifiers of a mixed-precision FMA instruction (VOP3P `v_fma_mix*`).
#[derive(Clone, Copy)]
pub(super) struct FmaMixOp {
    pub(super) dst: u8,
    pub(super) srcs: [Operand; 3],
    pub(super) half_high: u8,
    pub(super) halved: u8,
    pub(super) neg: u8,
    pub(super) abs: u8,
    pub(super) clamp: bool,
}

impl Cx<'_> {
    /// The register a fold's step accumulates in, where one operand is another lane's value of the other.
    fn fold_pair(&self, a: Operand, b: Operand) -> Option<u8> {
        let foreign = |operand: Operand| {
            let reg = match operand {
                Operand::Vgpr(n) => Reg::V(n),
                other => Reg::S(sym::register(other)?),
            };
            match self.wave.waved.get(&reg) {
                Some(Waved::Foreign(of)) => Some(*of),
                _ => None,
            }
        };
        [(a, b), (b, a)]
            .into_iter()
            .find_map(|(other, own)| match (foreign(other), own) {
                (Some(Reg::V(of)), Operand::Vgpr(n)) if of == n => Some(n),
                _ => None,
            })
    }

    /// Keeps the constants a choice between `a` and `b` is about to leave in `dst`, where
    /// both are constants the code wrote.
    // ponytail: a constant moved while some lanes ran counts as one in all (`sym`'s rule),
    // which holds where the choosing mask is within the lanes that ran at the move.
    fn choice(&mut self, dst: u8, a: Operand, b: Operand) {
        let constant = |operand: Operand| match operand {
            Operand::Int(n) => Some(n as u32),
            Operand::Float(word) | Operand::Literal(word) => Some(word),
            Operand::Vgpr(n) => match self.blk.state.moved(n) {
                Some(Sym::Const(word)) => Some(*word),
                _ => None,
            },
            _ => None,
        };
        if let (Some(a), Some(b)) = (constant(a), constant(b)) {
            let next = self.blk.versions.get(&dst).copied().unwrap_or(0) + 1;
            self.wave.chosen.insert(dst, (next, [a, b]));
        }
    }

    /// A step of a sum of 64-bit floats over the wave, in the pair from `acc`. The sum is made
    /// where each lane's float is shown to be nought or one, as a count of the ones, which
    /// a double holds exactly whatever the order the lanes are joined in.
    fn fold_doubles(&mut self, pc: u32, inst: &Inst, acc: u8) -> Done {
        let pair = [acc, acc.wrapping_add(1)];
        if self.wave.waved.get(&Reg::V(acc)) != Some(&Waved::Folded) {
            let among = |n: u8, allowed: [u32; 2]| {
                self.wave.chosen.get(&n).is_some_and(|(version, held)| {
                    self.blk.versions.get(&n) == Some(version)
                        && held.iter().all(|word| allowed.contains(word))
                })
            };
            let one = 1f64.to_bits();
            if !(among(pair[0], [0, one as u32]) && among(pair[1], [0, (one >> 32) as u32])) {
                return Err(form(
                    pc,
                    inst,
                    "a sum over the wave of 64-bit floats not shown to be each nought or one",
                ));
            }
            let high = self.vreg(pc, pair[1])?;
            let (top, bit) = (self.b.u32(29), self.b.u32(1));
            let is_one = self.b.bin(Bo::ShiftRight, high, top);
            let is_one = self.b.bin(Bo::And, is_one, bit);
            let count = self
                .collective("v_add_u32", naga::CollectiveOperation::Reduce, is_one)
                .ok_or_else(|| form(pc, inst, "a fold over the wave with no collective"))?;
            let words = self.b.double_of_count(count);
            for (n, word) in pair.into_iter().zip(words) {
                self.vput(n, word);
            }
        }
        for n in pair {
            self.wave.waved.insert(Reg::V(n), Waved::Folded);
        }
        Ok(())
    }

    /// A step of a fold that joins the accumulator `acc` with another lane's value of it: the
    /// fold itself where no earlier step made it, and nothing more after that.
    fn fold_join(&mut self, pc: u32, inst: &Inst, name: &str, dst: u8, acc: u8) -> Done {
        use naga::CollectiveOperation::Reduce;
        if name == "v_add_f64" && dst == acc {
            return self.fold_doubles(pc, inst, acc);
        }
        let held = self.vreg(pc, acc)?;
        let folded = self.wave.waved.get(&Reg::V(acc)) == Some(&Waved::Folded);
        let none = || form(pc, inst, "a fold over the wave with no collective");
        let value = match (name, folded) {
            (_, true) => held,
            // The low dword of a 64-bit sum: its 16-bit halves summed apart, so no carry is lost.
            ("v_add_co_u32", false) => {
                let (low, sixteen) = (self.b.u32(0xFFFF), self.b.u32(16));
                let (a, b) = (
                    self.b.bin(Bo::And, held, low),
                    self.b.bin(Bo::ShiftRight, held, sixteen),
                );
                let a = self.collective("v_add_u32", Reduce, a).ok_or_else(none)?;
                let b = self.collective("v_add_u32", Reduce, b).ok_or_else(none)?;
                let raised = self.b.bin(Bo::ShiftLeft, b, sixteen);
                let sum = self.b.bin(Bo::Add, a, raised);
                let over = self.b.bin(Bo::ShiftRight, a, sixteen);
                let upper = self.b.bin(Bo::Add, b, over);
                self.blk.carry = Some(self.b.bin(Bo::ShiftRight, upper, sixteen));
                sum
            }
            ("v_addc_co_u32", false) => {
                let carry = self.blk.carry.take().ok_or_else(none)?;
                let sum = (self.collective("v_add_u32", Reduce, held)).ok_or_else(none)?;
                self.b.bin(Bo::Add, sum, carry)
            }
            _ => self.collective(name, Reduce, held).ok_or_else(none)?,
        };
        self.vput(dst, value);
        self.wave.waved.insert(Reg::V(dst), Waved::Folded);
        Ok(())
    }

    /// A step of a fold over the wave: the instruction's first source is its second as another
    /// lane holds it, by a pattern that is no quad's. The first step is the whole fold.
    fn fold_step(&mut self, pc: u32, inst: &Inst, name: &str, op: Vop2Op, word: u32) -> Done {
        let Vop2Op {
            dst, src0, src1, ..
        } = op;
        if word as u8 != src1 {
            return Err(form(pc, inst, "a fold over the wave of two registers"));
        }
        let held = self.vreg(pc, src1)?;
        let value = match self.wave.waved.get(&Reg::V(src1)) {
            Some(Waved::Folded) => held,
            _ => {
                let how = match src0 {
                    Operand::Dpp if (word >> 8) & 0x1FF == ROW_SHR_1 => {
                        naga::CollectiveOperation::InclusiveScan
                    }
                    Operand::Dpp8 | Operand::Dpp8Fi if word >> 8 == PAIR_SWAP => {
                        naga::CollectiveOperation::Reduce
                    }
                    _ => {
                        return Err(form(
                            pc,
                            inst,
                            "a lane permutation that opens no fold over the wave",
                        ))
                    }
                };
                (self.collective(name, how, held))
                    .ok_or_else(|| form(pc, inst, "a fold over the wave with no collective"))?
            }
        };
        self.vput(dst, value);
        self.wave.waved.insert(Reg::V(dst), Waved::Folded);
        Ok(())
    }

    /// `bits` with the float modifiers a three-source encoding gives a source.
    fn modified(&mut self, bits: Handle<E>, abs: bool, neg: bool) -> Handle<E> {
        if !abs && !neg {
            return bits;
        }
        let mut x = self.b.float(bits);
        if abs {
            x = self.b.math(Mf::Abs, &[x]);
        }
        if neg {
            x = self.b.un(Uo::Negate, x);
        }
        self.b.bits(x)
    }

    /// A vector comparison's verdict by its mnemonic, `None` for one not lowered.
    fn compare(&mut self, name: &str, a: Handle<E>, b: Handle<E>) -> Option<Handle<E>> {
        let rest = (name.strip_prefix("v_cmpx_")).or_else(|| name.strip_prefix("v_cmp_"))?;
        let (rel, kind) = rest.rsplit_once('_')?;
        match (rel, kind) {
            ("class", "f32") => Some(self.b.class(a, b)),
            (_, "f32") => self.b.fcmp(rel, a, b),
            (_, "i32" | "u32") => self.b.icmp(rel, kind == "i32", a, b),
            // The low halves of the two patterns, read signed or not.
            (_, "i16" | "u16") => {
                let (sixteen, signed) = (self.b.u32(16), kind == "i16");
                let mut halves = [a, b];
                for half in &mut halves {
                    let up = self.b.bin(Bo::ShiftLeft, *half, sixteen);
                    *half = self.b.shift(Bo::ShiftRight, signed, up, sixteen);
                }
                self.b.icmp(rel, signed, halves[0], halves[1])
            }
            _ => None,
        }
    }

    /// A comparison's verdict where its operands may be 16-bit floats in the low halves of their
    /// patterns, which compare as the 32-bit floats they widen to.
    pub(super) fn compared(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        a: Handle<E>,
        b: Handle<E>,
    ) -> Value {
        let condition = match name.ends_with("_f16") && !name.contains("_class_") {
            true => {
                let (a, b) = (self.widen(a), self.widen(b));
                self.compare(&name.replace("_f16", "_f32"), a, b)
            }
            false => self.compare(name, a, b),
        };
        condition.ok_or_else(|| refused(pc, inst))
    }

    /// A 64-bit value in a register pair moved by the low six bits of a count.
    fn wide_shift(&mut self, pc: u32, name: &str, dst: u8, srcs: [Operand; 3]) -> Done {
        let by = self.sv(pc, srcs[0])?;
        let pair = self.vv64(pc, srcs[1])?;
        let value = self.shifted64(name, by, pair);
        self.vput(dst, value[0]);
        self.vput(dst.wrapping_add(1), value[1]);
        Ok(())
    }

    /// The two dwords of a 64-bit value moved by the low six bits of a count: left where the
    /// mnemonic says so, else right, with the sign kept for an arithmetic one.
    pub(in super::super) fn shifted64(
        &mut self,
        name: &str,
        by: Handle<E>,
        [low, high]: [Handle<E>; 2],
    ) -> [Handle<E>; 2] {
        let (most, within_word) = (self.b.u32(63), self.b.u32(31));
        let (word, zero) = (self.b.u32(32), self.b.u32(0));
        let by = self.b.bin(Bo::And, by, most);
        let within = self.b.bin(Bo::And, by, within_word);
        let spare = self.b.bin(Bo::Subtract, word, within);
        let far = self.b.bin(Bo::GreaterEqual, by, word);
        let none = self.b.bin(Bo::Equal, within, zero);
        match name.contains("lshl") {
            true => {
                // The bits the low dword hands up: none where the count is a whole word's.
                let handed = self.b.shift(Bo::ShiftRight, false, low, spare);
                let handed = self.b.select(none, zero, handed);
                let near_low = self.b.bin(Bo::ShiftLeft, low, within);
                let raised = self.b.bin(Bo::ShiftLeft, high, within);
                let near_high = self.b.bin(Bo::InclusiveOr, raised, handed);
                [
                    self.b.select(far, zero, near_low),
                    self.b.select(far, near_low, near_high),
                ]
            }
            false => {
                let signed = name.contains("ashr");
                let fill = match signed {
                    true => self.b.shift(Bo::ShiftRight, true, high, within_word),
                    false => zero,
                };
                let handed = self.b.shift(Bo::ShiftLeft, false, high, spare);
                let handed = self.b.select(none, zero, handed);
                let lowered = self.b.bin(Bo::ShiftRight, low, within);
                let near_low = self.b.bin(Bo::InclusiveOr, lowered, handed);
                let near_high = self.b.shift(Bo::ShiftRight, signed, high, within);
                [
                    self.b.select(far, near_high, near_low),
                    self.b.select(far, fill, near_high),
                ]
            }
        }
    }

    /// Writes a comparison where its encoding says: the lane mask for a `cmpx`, else `dst`.
    pub(super) fn put_compare(&mut self, name: &str, dst: u8, condition: Handle<E>) {
        match name.starts_with("v_cmpx") {
            true => self.narrow_exec(condition),
            false => self.put_mask(dst, condition),
        }
    }

    /// The derivative a subtraction of two neighbouring lanes' values is, `None` where neither operand is one.
    fn derivative(
        &mut self,
        pc: u32,
        _inst: &Inst,
        left: Operand,
        right: Operand,
    ) -> Result<Option<Handle<E>>, NotTranslated> {
        let tag = |cx: &Self, operand: Operand| match operand {
            Operand::Vgpr(n) => cx.blk.permuted.get(&n).copied(),
            _ => None,
        };
        // Any other pair subtracts the values the registers hold, rebuilt from this lane's derivatives.
        let (Some(a), Some(b)) = (tag(self, left), tag(self, right)) else {
            return Ok(None);
        };
        let current = self.blk.versions.get(&a.source).copied().unwrap_or(0);
        if a.source != b.source || a.version != b.version || a.version != current {
            return Ok(None);
        }
        let (axis, ctrl, negate) = match (a.quad, b.quad) {
            ([1, 1, 1, 1], [0, 0, 0, 0]) => (DerivativeAxis::X, DerivativeControl::Coarse, false),
            ([0, 0, 0, 0], [1, 1, 1, 1]) => (DerivativeAxis::X, DerivativeControl::Coarse, true),
            ([2, 2, 2, 2], [0, 0, 0, 0]) => (DerivativeAxis::Y, DerivativeControl::Coarse, false),
            ([0, 0, 0, 0], [2, 2, 2, 2]) => (DerivativeAxis::Y, DerivativeControl::Coarse, true),
            ([1, 1, 3, 3], [0, 0, 2, 2]) => (DerivativeAxis::X, DerivativeControl::Fine, false),
            ([0, 0, 2, 2], [1, 1, 3, 3]) => (DerivativeAxis::X, DerivativeControl::Fine, true),
            ([2, 3, 2, 3], [0, 1, 0, 1]) => (DerivativeAxis::Y, DerivativeControl::Fine, false),
            ([0, 1, 0, 1], [2, 3, 2, 3]) => (DerivativeAxis::Y, DerivativeControl::Fine, true),
            _ => return Ok(None),
        };
        // Outside a pixel program the two registers hold the lanes' own values, which subtract as they are.
        if !self.io.fragment {
            return Ok(None);
        }
        let source = self.get(pc, Reg::V(a.source));
        let expr = self.b.float(source);
        let mut value = self.b.emit(E::Derivative { axis, ctrl, expr });
        if negate {
            value = self.b.un(Uo::Negate, value);
        }
        Ok(Some(self.b.bits(value)))
    }

    /// `source` as the lane of its quad that `quad` gives this lane computed it: this lane's
    /// value moved by the fine derivatives of its halves ([`Builder::quad_neighbour`]).
    fn neighbour(&mut self, pc: u32, inst: &Inst, source: u8, quad: Quad) -> Value {
        if !self.wave.subgroups && !self.io.fragment {
            return Err(form(
                pc,
                inst,
                "another thread's value in a program run a thread at a time",
            ));
        }
        let bits = self.vreg(pc, source)?;
        if !self.io.fragment {
            // A compute wave's lanes are threads that all run: the lane's own value is read.
            let lane = self.lane_number();
            let (three, rest) = (self.b.u32(3), self.b.u32(!3));
            let within = self.b.bin(Bo::And, lane, three);
            let mut from = self.b.u32(u32::from(quad[0]));
            for (number, &read) in quad.iter().enumerate().skip(1) {
                let (number, read) = (self.b.u32(number as u32), self.b.u32(u32::from(read)));
                let this = self.b.bin(Bo::Equal, within, number);
                from = self.b.select(this, read, from);
            }
            let base = self.b.bin(Bo::And, lane, rest);
            let index = self.b.bin(Bo::InclusiveOr, base, from);
            return Ok(self.gather(bits, index));
        }
        // This lane's number in its quad: its column's parity, then its row's.
        let position = self.position();
        let one = self.b.u32(1);
        let mut parity = [one; 2];
        for (axis, bit) in parity.iter_mut().enumerate() {
            let along = self.b.index(position, axis as u32);
            let whole = self.b.convert(along, ScalarKind::Uint);
            *bit = self.b.bin(Bo::And, whole, one);
        }
        let row = self.b.bin(Bo::ShiftLeft, parity[1], one);
        let lane = self.b.bin(Bo::InclusiveOr, parity[0], row);
        let mut from = self.b.u32(u32::from(quad[0]));
        for (number, &read) in quad.iter().enumerate().skip(1) {
            let (number, read) = (self.b.u32(number as u32), self.b.u32(u32::from(read)));
            let this = self.b.bin(Bo::Equal, lane, number);
            from = self.b.select(this, read, from);
        }
        let there = [
            self.b.bin(Bo::And, from, one),
            self.b.bin(Bo::ShiftRight, from, one),
        ];
        // An axis no lane of the pattern moves along takes no derivative.
        let mut steps = [None; 2];
        for (k, steps) in steps.iter_mut().enumerate() {
            if (0..4u8).all(|lane| (quad[usize::from(lane)] ^ lane) >> k & 1 == 0) {
                continue;
            }
            let (to, here) = (self.b.sint(there[k]), self.b.sint(parity[k]));
            let moved = self.b.bin(Bo::Subtract, to, here);
            *steps = Some(self.b.convert(moved, ScalarKind::Float));
        }
        Ok(self.b.quad_neighbour(bits, steps))
    }

    /// Writes `dst` with a neighbouring lane's value of `source`, and marks it so for the
    /// subtraction that makes an exact derivative of two of them.
    pub(super) fn permute(
        &mut self,
        pc: u32,
        inst: &Inst,
        dst: u8,
        source: u8,
        quad: Quad,
    ) -> Done {
        let version = self.blk.versions.get(&source).copied().unwrap_or(0);
        let value = self.neighbour(pc, inst, source, quad)?;
        self.vput(dst, value);
        self.blk.permuted.insert(
            dst,
            Permuted {
                source,
                version,
                quad,
            },
        );
        Ok(())
    }

    /// Writes `dst` as another lane's value of `source`, which only a step of a fold over the wave reads.
    fn foreign(&mut self, pc: u32, dst: u8, source: u8) -> Done {
        let value = self.vreg(pc, source)?;
        self.vput(dst, value);
        self.wave
            .waved
            .insert(Reg::V(dst), Waved::Foreign(Reg::V(source)));
        Ok(())
    }

    /// `ds_swizzle_b32` by bits: each lane reads the lane of its 32 whose number is its own
    /// masked, then set, then flipped by the pattern's three five-bit fields.
    pub(super) fn swizzle_bits(
        &mut self,
        pc: u32,
        inst: &Inst,
        dst: u8,
        source: u8,
        pattern: u32,
    ) -> Done {
        if self.io.mesh.is_some() {
            return self.mesh_swizzle(pc, inst, dst, source);
        }
        if !self.wave.subgroups {
            return Err(form(
                pc,
                inst,
                "another thread's value in a program run a thread at a time",
            ));
        }
        let bits = self.vreg(pc, source)?;
        let lane = self.lane_number();
        let (and, or, xor) = (
            self.b.u32(pattern & 0x1F),
            self.b.u32((pattern >> 5) & 0x1F),
            self.b.u32((pattern >> 10) & 0x1F),
        );
        let (low, rest) = (self.b.u32(31), self.b.u32(!31));
        let within = self.b.bin(Bo::And, lane, low);
        let kept = self.b.bin(Bo::And, within, and);
        let set = self.b.bin(Bo::InclusiveOr, kept, or);
        let flipped = self.b.bin(Bo::ExclusiveOr, set, xor);
        let base = self.b.bin(Bo::And, lane, rest);
        let index = self.b.bin(Bo::InclusiveOr, base, flipped);
        let value = self.gather(bits, index);
        self.vput(dst, value);
        Ok(())
    }

    pub(super) fn vop1(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        dst: u8,
        src: Operand,
        extra: Option<u32>,
    ) -> Done {
        match (name, src, extra) {
            ("v_nop", _, _) => {}
            // The two registers change places.
            ("v_swap_b32", Operand::Vgpr(other), None) => {
                let (a, b) = (self.vreg(pc, dst)?, self.vreg(pc, other)?);
                self.vput(dst, b);
                self.vput(other, a);
            }
            ("v_cvt_f32_f64", _, None) => {
                let [low, high] = match src {
                    Operand::Vgpr(n) => [self.vreg(pc, n)?, self.vreg(pc, n.wrapping_add(1))?],
                    _ => self.sv64(pc, src)?,
                };
                let value = self.b.single_of_double(low, high);
                self.vput(dst, value);
            }
            // A table's word at a place a run computed moves as that place.
            ("v_mov_b32", _, None) if self.computed_place(pc, src).is_some() => {
                if let Some(place) = self.computed_place(pc, src) {
                    self.vput(dst, place);
                }
            }
            // An array kept in registers, read and written at the index the `m0` register holds.
            // ponytail: an array is taken as no longer than [`REGISTER_ARRAY`] registers.
            ("v_movrels_b32", Operand::Vgpr(first), None) => {
                let index = self.get(pc, Reg::S(sym::M0));
                let mut value = self.raw(Reg::V(first));
                for k in 1..REGISTER_ARRAY.min(u8::MAX - first) {
                    let (number, held) = (self.b.u32(u32::from(k)), self.raw(Reg::V(first + k)));
                    let this = self.b.bin(Bo::Equal, index, number);
                    value = self.b.select(this, held, value);
                }
                self.vput(dst, value);
            }
            ("v_movreld_b32", _, None) => {
                let (value, index) = (self.sv(pc, src)?, self.get(pc, Reg::S(sym::M0)));
                let active = self.blk.masked.then(|| self.active());
                let mut cases = Vec::new();
                for k in 0..REGISTER_ARRAY.min(u8::MAX - dst) {
                    let (register, pointer) = (Reg::V(dst + k), self.local(Reg::V(dst + k)));
                    let mut body = Block::new();
                    body.push(Statement::Store { pointer, value }, Span::UNDEFINED);
                    cases.push(naga::SwitchCase {
                        value: naga::SwitchValue::U32(u32::from(k)),
                        body,
                        fall_through: false,
                    });
                    self.blk.maybe.insert(register);
                    *self.blk.versions.entry(dst + k).or_default() += 1;
                    self.blk.permuted.remove(&(dst + k));
                    self.wave.waved.remove(&register);
                }
                cases.push(naga::SwitchCase {
                    value: naga::SwitchValue::Default,
                    body: Block::new(),
                    fall_through: false,
                });
                let store = Statement::Switch {
                    selector: index,
                    cases,
                };
                match active {
                    Some(condition) => {
                        let mut accept = Block::new();
                        accept.push(store, Span::UNDEFINED);
                        self.b.push(Statement::If {
                            condition,
                            accept,
                            reject: Block::new(),
                        });
                    }
                    None => self.b.push(store),
                }
            }
            ("v_readfirstlane_b32", _, _) => {
                let value = self.sv(pc, src)?;
                // A launch number in the first lane at the entry, while every lane runs, is
                // the wave's first thread's: a mesh thread's number with its lane taken
                // off, an axis of a compute thread's first.
                let launched = match self.wave.first_entry.get(&pc) {
                    Some(5) if self.io.mesh.is_some() => {
                        let rest = self.b.u32(!(wave::width(self.program) - 1));
                        Some(self.b.bin(Bo::And, value, rest))
                    }
                    Some(&axis) if axis < 3 && self.io.ids.is_some() => {
                        Some(self.wave_first_thread(u32::from(axis)))
                    }
                    _ => None,
                };
                let first = match self.wave.shared_wave.threads {
                    // In a wave kept whole a scalar source is the same in every lane.
                    Some(_) if launched.is_none() && self.wave.exact => Some(match src {
                        Operand::Vgpr(_) => {
                            let first = self.first_lane();
                            self.wave_pick(value, first)
                        }
                        _ => value,
                    }),
                    Some(_) if launched.is_none() => self.shared_first(value),
                    _ => launched,
                };
                // This lane stands for the first that runs where every lane that runs holds
                // the value, or where the program goes on to keep the wave to the lanes
                // that do. Elsewhere which lanes share a wave decides, which a compute
                // group states and no other stage does.
                let value = match first {
                    Some(first) => first,
                    None => {
                        if !self.wave.first_exact.contains(&pc) && matches!(src, Operand::Vgpr(_)) {
                            self.note(wave::FIRST_AS_THIS);
                            self.wave.wants_wave |= self.io.launch.is_some();
                        }
                        value
                    }
                };
                let moved = match src {
                    Operand::Vgpr(n) => self.blk.state.moved(n).cloned(),
                    _ => None,
                };
                match moved {
                    Some(Sym::Word(at)) if at.index.is_some() => {
                        self.put_place(pc, dst, value, &at)
                    }
                    _ => self.put(Reg::S(dst), value),
                }
            }
            // Another lane's value by a pattern that is no quad's: the first half of a fold's
            // step, whose second half joins it with this lane's.
            ("v_mov_b32", Operand::Dpp, Some(word)) if (word >> 8) & 0x1FF > 0xFF => {
                self.foreign(pc, dst, word as u8)?;
            }
            ("v_mov_b32", Operand::Dpp8 | Operand::Dpp8Fi, Some(word)) => {
                self.foreign(pc, dst, word as u8)?;
            }
            ("v_mov_b32", Operand::Dpp, Some(word)) => {
                // The control word: the source register, a nine-bit control, then the bank and row masks.
                let (source, control, masks) = (word as u8, word >> 8 & 0x1FF, word >> 24);
                if control > 0xFF || masks != 0xFF {
                    return Err(form(
                        pc,
                        inst,
                        "a lane permutation that is not a whole quad's",
                    ));
                }
                let quad = [0, 2, 4, 6].map(|low| (control >> low & 3) as u8);
                self.permute(pc, inst, dst, source, quad)?;
            }
            (_, Operand::Sdwa, Some(word)) => {
                let (a, _) = self.sdwa_sources(pc, inst, word, None)?;
                let value = self.unary(pc, inst, name, a)?;
                self.sdwa_put(pc, inst, word, dst, value)?;
            }
            _ => {
                let a = match src {
                    Operand::Float(word) if is_half(name) => self.b.u32(half_word(word)),
                    _ => self.sv(pc, src)?,
                };
                let value = self.unary(pc, inst, name, a)?;
                match is_half(name) || name == "v_cvt_f16_f32" {
                    true => self.vput_half(dst, value),
                    false => self.vput(dst, value),
                }
            }
        }
        Ok(())
    }

    /// What a one-source instruction writes from its source's pattern; a 16-bit float is in the
    /// low half of its register.
    fn unary(&mut self, pc: u32, inst: &Inst, name: &str, a: Handle<E>) -> Value {
        Ok(match name {
            "v_cvt_f16_f32" => self.narrow(a),
            "v_cvt_f32_f16" => self.widen(a),
            _ if is_half(name) => {
                let wide = self.widen(a);
                (self.half_alu(name, &[wide])).ok_or_else(|| refused(pc, inst))?
            }
            _ => self.b.alu(name, &[a]).ok_or_else(|| refused(pc, inst))?,
        })
    }

    /// A float pattern as a 16-bit float in the low half of a dword, the high half zero:
    /// the nearest, or the one toward zero where the program has set that rounding.
    pub(in super::super) fn narrow(&mut self, bits: Handle<E>) -> Handle<E> {
        let rounding = self.half_rounding();
        self.b.half_of(bits, rounding)
    }

    /// How an instruction's 16-bit result is rounded where the program stands: to the nearest,
    /// unless the program writes its float mode, which then says as it runs.
    fn half_rounding(&mut self) -> Rounding {
        match self.blk.half_mode {
            Some(global) => {
                let pointer = self.global(global);
                Rounding::By(self.b.load(pointer))
            }
            None => Rounding::Nearest,
        }
    }

    /// The 16-bit float in the low half of a dword as a 32-bit float's pattern, which holds it exactly.
    pub(in super::super) fn widen(&mut self, bits: Handle<E>) -> Handle<E> {
        self.b.float_of_half(bits)
    }

    /// Writes the low half of a vector register and keeps its high half, as an instruction
    /// whose result is one 16-bit float does.
    fn vput_half(&mut self, n: u8, half: Handle<E>) {
        let (old, high) = (self.raw(Reg::V(n)), self.b.u32(0xFFFF_0000));
        let kept = self.b.bin(Bo::And, old, high);
        let value = self.b.bin(Bo::InclusiveOr, kept, half);
        self.vput(n, value);
    }

    /// A 16-bit instruction's result narrowed: a function's is rounded to the nearest whatever
    /// the float mode says, a sum's or a product's as the mode says.
    fn narrow_as(&mut self, name: &str, bits: Handle<E>) -> Handle<E> {
        match half_function(name) {
            true => self.b.half_of(bits, Rounding::Nearest),
            false => self.narrow(bits),
        }
    }

    /// `a * b + c` of three float patterns as a pattern that any rounding to a 16-bit float
    /// rounds as it would the whole sum, which is the hardware's one rounding: integer
    /// arithmetic, in one function of the module.
    fn fused(&mut self, a: Handle<E>, b: Handle<E>, c: Handle<E>) -> Handle<E> {
        let whole = self.wave_call("fused".to_owned(), vec![a, b, c], |_, f, taken| {
            Some(f.fused(taken[0], taken[1], taken[2]))
        });
        match whole {
            Some(whole) => whole,
            None => self.b.fmath(Mf::Fma, &[a, b, c]),
        }
    }

    /// Counts a 16-bit result that is not the hardware's on every input: a multiply-add that
    /// is not computed whole is rounded to 32 bits before 16, and a function is as exact as
    /// the device's 32-bit one.
    fn note_half(&mut self, name: &str) {
        let kind = name.trim_start_matches("v_pk_").trim_start_matches("v_");
        let kind = kind.split('_').next().unwrap_or(kind);
        match kind {
            "fmac" | "mac" => {
                self.note("a 16-bit fused multiply-add rounded at 32 bits before 16");
            }
            _ if half_function(name) => {
                self.note("a 16-bit float function as exact as the device's 32-bit one");
            }
            _ => {}
        }
    }

    /// A 16-bit float source widened: an inline float constant is that value as a half.
    fn widened(&mut self, pc: u32, operand: Operand) -> Value {
        let bits = match operand {
            Operand::Float(word) => self.b.u32(half_word(word)),
            _ => self.sv(pc, operand)?,
        };
        Ok(self.widen(bits))
    }

    /// A 16-bit float instruction through its 32-bit form, over sources already widened: the
    /// result is rounded once more to a half, which changes nothing for a sum, a product, a
    /// quotient or a root, since 24 bits are two more than twice a half's eleven.
    fn half_alu(&mut self, name: &str, widened: &[Handle<E>]) -> Option<Handle<E>> {
        let wide = format!("{}_f32", name.strip_suffix("_f16")?);
        let value = self.b.alu(&wide, widened)?;
        self.note_half(name);
        Some(self.narrow_as(name, value))
    }

    /// A two-source instruction over 16-bit floats, in the low halves of its registers or in the
    /// parts a trailing word selects.
    fn vop2_half(&mut self, pc: u32, inst: &Inst, name: &str, op: Vop2Op) -> Done {
        let Vop2Op {
            dst,
            src0,
            src1,
            extra,
        } = op;
        let parts = match (src0, extra) {
            (Operand::Sdwa, Some(word)) => Some(word),
            _ => None,
        };
        let (a, b) = match parts {
            Some(word) => {
                let (a, b) = self.sdwa_sources(pc, inst, word, Some(src1))?;
                let b = b.ok_or_else(|| refused(pc, inst))?;
                (self.widen(a), self.widen(b))
            }
            None => {
                let a = self.widened(pc, src0)?;
                let b = self.vreg(pc, src1)?;
                (a, self.widen(b))
            }
        };
        let value = match name {
            // The product is added to what the destination holds.
            "v_mac_f16" | "v_fmac_f16" => {
                let held = self.vreg(pc, dst)?;
                let c = self.widen(held);
                let sum = match name {
                    "v_mac_f16" => {
                        self.note_half(name);
                        self.b.mad(false, a, b, c)
                    }
                    _ => self.fused(a, b, c),
                };
                self.narrow(sum)
            }
            _ => (self.half_alu(name, &[a, b])).ok_or_else(|| refused(pc, inst))?,
        };
        match parts {
            Some(word) => self.sdwa_put(pc, inst, word, dst, value),
            None => {
                self.vput_half(dst, value);
                Ok(())
            }
        }
    }

    /// A three-source encoding over 16-bit floats: arithmetic, a comparison, or a conversion to
    /// or from a 32-bit float.
    fn vop3_half(&mut self, pc: u32, inst: &Inst, name: &str, op: Vop3Op) -> Done {
        let Vop3Op {
            dst,
            srcs,
            abs,
            neg,
            opsel,
            clamp,
            omod,
            count,
        } = op;
        let compare = name.starts_with("v_cmp");
        let scaled = omod != 0 && name != "v_cvt_f32_f16";
        // An arithmetic over 16-bit floats names the half of each register it reads, and
        // in the fourth bit the half of the destination it writes.
        let parts = !compare && is_half(name);
        if (!compare && !parts && opsel != 0) || scaled || name.contains("_class_") {
            return Err(form(
                pc,
                inst,
                "a half selection, a scale or a class on a 16-bit float",
            ));
        }
        let mut values = Vec::with_capacity(count);
        for (i, src) in srcs.iter().take(count).enumerate() {
            let high = parts && (opsel >> i) & 1 != 0 && !matches!(src, Operand::Float(_));
            let bits = match name {
                "v_cvt_f16_f32" => self.sv(pc, *src)?,
                _ if high => {
                    let (bits, sixteen) = (self.sv(pc, *src)?, self.b.u32(16));
                    let upper = self.b.bin(Bo::ShiftRight, bits, sixteen);
                    self.widen(upper)
                }
                _ => self.widened(pc, *src)?,
            };
            values.push(self.modified(bits, (abs >> i) & 1 != 0, (neg >> i) & 1 != 0));
        }
        let wide = name.replace("_f16", "_f32");
        if compare {
            let condition = match values.as_slice() {
                &[a, b] => self.compare(&wide, a, b),
                _ => None,
            };
            let condition = condition.ok_or_else(|| refused(pc, inst))?;
            self.put_compare(name, dst & 0x7F, condition);
            return Ok(());
        }
        let mut value = match (name, values.first()) {
            // A conversion's source is already a 32-bit pattern, whichever way it goes.
            ("v_cvt_f16_f32" | "v_cvt_f32_f16", Some(&only)) => only,
            ("v_fma_f16", _) if values.len() == 3 => self.fused(values[0], values[1], values[2]),
            _ => (self.b.alu(&wide, &values)).ok_or_else(|| refused(pc, inst))?,
        };
        // A scale by two, four or a half is exact in 32 bits, and comes before the clamp.
        value = self.output_modified(value, clamp, omod);
        if name == "v_cvt_f32_f16" {
            self.vput(dst, value);
            return Ok(());
        }
        if name != "v_cvt_f16_f32" {
            self.note_half(name);
        }
        let half = self.narrow_as(name, value);
        if parts && opsel & 8 != 0 {
            let (old, low, sixteen) = (self.raw(Reg::V(dst)), self.b.u32(0xFFFF), self.b.u32(16));
            let kept = self.b.bin(Bo::And, old, low);
            let raised = self.b.bin(Bo::ShiftLeft, half, sixteen);
            let value = self.b.bin(Bo::InclusiveOr, kept, raised);
            self.vput(dst, value);
            return Ok(());
        }
        self.vput_half(dst, half);
        Ok(())
    }

    /// Two float patterns as the two 16-bit halves of a dword, the first in the low half.
    pub(in super::super) fn pack_halves(
        &mut self,
        low: Handle<E>,
        high: Handle<E>,
        rounding: Rounding,
    ) -> Handle<E> {
        let (low, high) = (
            self.b.half_of(low, rounding),
            self.b.half_of(high, rounding),
        );
        let sixteen = self.b.u32(16);
        let raised = self.b.bin(Bo::ShiftLeft, high, sixteen);
        self.b.bin(Bo::InclusiveOr, low, raised)
    }

    /// One 16-bit half of a dword as a float.
    pub(in super::super) fn half(&mut self, bits: Handle<E>, high: bool) -> Handle<E> {
        let bits = match high {
            true => {
                let sixteen = self.b.u32(16);
                self.b.bin(Bo::ShiftRight, bits, sixteen)
            }
            false => bits,
        };
        let wide = self.b.float_of_half(bits);
        self.b.float(wide)
    }

    pub(super) fn vop2(&mut self, pc: u32, inst: &Inst, name: &str, op: Vop2Op) -> Done {
        let Vop2Op {
            dst,
            src0,
            src1,
            extra,
        } = op;
        if matches!(name, "v_sub_f32" | "v_subrev_f32") {
            let (left, right) = match name {
                "v_sub_f32" => (src0, Operand::Vgpr(src1)),
                _ => (Operand::Vgpr(src1), src0),
            };
            if let Some(value) = self.derivative(pc, inst, left, right)? {
                self.vput(dst, value);
                return Ok(());
            }
        }
        // Another lane's value folded into the instruction, by a pattern that is no quad's: a
        // step of a fold over the wave.
        let quad =
            matches!((src0, extra), (Operand::Dpp, Some(word)) if (word >> 8) & 0x1FF <= 0xFF);
        if let (Operand::Dpp | Operand::Dpp8 | Operand::Dpp8Fi, false, Some(word)) =
            (src0, quad, extra)
        {
            return self.fold_step(pc, inst, name, op, word);
        }
        if let Some(acc) = self.fold_pair(src0, Operand::Vgpr(src1)) {
            return self.fold_join(pc, inst, name, dst, acc);
        }
        if is_half(name) {
            return self.vop2_half(pc, inst, name, op);
        }
        if let (Operand::Sdwa, Some(word)) = (src0, extra) {
            let (a, b) = self.sdwa_sources(pc, inst, word, Some(src1))?;
            let value =
                (b.and_then(|b| self.b.alu(name, &[a, b]))).ok_or_else(|| refused(pc, inst))?;
            return self.sdwa_put(pc, inst, word, dst, value);
        }
        let a = match (src0, extra) {
            // A lane permutation folded into the instruction: its first source is a neighbour's value.
            (Operand::Dpp, Some(word)) => {
                let (source, control) = (word as u8, (word >> 8) & 0x1FF);
                if control > 0xFF || word >> 20 != 0xFF0 {
                    return Err(form(
                        pc,
                        inst,
                        "a lane permutation that is not a whole quad's",
                    ));
                }
                let quad = [0, 2, 4, 6].map(|low| ((control >> low) & 3) as u8);
                if self.io.fragment {
                    self.note(REBUILT);
                }
                self.neighbour(pc, inst, source, quad)?
            }
            _ => self.sv(pc, src0)?,
        };
        let b = self.vreg(pc, src1)?;
        if name.contains("_co_") {
            // The two-source encoding carries through the comparison mask.
            let carry = match name.contains("addc") || name.contains("subb") {
                true => Some(self.mask_bit(pc, VCC)?),
                false => None,
            };
            let (value, out) =
                (self.b.carried(name, a, b, carry)).ok_or_else(|| refused(pc, inst))?;
            self.vput(dst, value);
            self.put_mask(VCC, out);
            return Ok(());
        }
        let constant = match (src0.takes_word(), extra) {
            (false, Some(word)) => Some(self.b.u32(word)),
            _ => None,
        };
        let value = match (name, constant) {
            ("v_cndmask_b32", _) => {
                let chosen = self.mask_bit(pc, VCC)?;
                self.b.select(chosen, b, a)
            }
            ("v_mac_f32" | "v_mac_legacy_f32", _) => {
                let c = self.vreg(pc, dst)?;
                self.b.mad(name == "v_mac_legacy_f32", a, b, c)
            }
            ("v_fmac_f32", _) => {
                let c = self.vreg(pc, dst)?;
                self.b.fmath(Mf::Fma, &[a, b, c])
            }
            ("v_madmk_f32", Some(k)) => self.b.mad(false, a, k, b),
            ("v_madak_f32", Some(k)) => self.b.mad(false, a, b, k),
            ("v_fmamk_f32", Some(k)) => self.b.fmath(Mf::Fma, &[a, k, b]),
            ("v_fmaak_f32", Some(k)) => self.b.fmath(Mf::Fma, &[a, b, k]),
            ("v_cvt_pkrtz_f16_f32", _) => self.pack_halves(a, b, Rounding::TowardZero),
            _ => (self.b.alu(name, &[a, b])).ok_or_else(|| refused(pc, inst))?,
        };
        self.vput(dst, value);
        Ok(())
    }

    pub(super) fn vop3(&mut self, pc: u32, inst: &Inst, name: &str, op: Vop3Op) -> Done {
        let Vop3Op {
            dst,
            srcs,
            abs,
            neg,
            opsel,
            clamp,
            omod,
            count,
        } = op;
        // A select takes the float modifiers too: it is how a negated or absolute value is chosen.
        let float_in = name.ends_with("_f32") || name == "v_cndmask_b32";
        let float_out =
            (name.ends_with("_f32") && !name.starts_with("v_cvt_") && !name.starts_with("v_cmp"))
                || name.starts_with("v_cvt_f32_");
        let compare = name.starts_with("v_cmp");
        if matches!(name, "v_readlane_b32" | "v_writelane_b32") {
            return self.lane(pc, inst, name, dst, srcs);
        }
        // The other row's value of a register: a step of a fold over the wave reads it.
        if name == "v_permlanex16_b32" {
            let Operand::Vgpr(source) = srcs[0] else {
                return Err(form(pc, inst, "a source that is no vector register"));
            };
            return self.foreign(pc, dst, source);
        }
        if count >= 2 {
            if let Some(acc) = self.fold_pair(srcs[0], srcs[1]) {
                return self.fold_join(pc, inst, name, dst, acc);
            }
        }
        if name.contains("_co_") {
            // The carry leaves in the mask register the modifier bits name, and comes in the third source.
            let (a, b) = (self.sv(pc, srcs[0])?, self.sv(pc, srcs[1])?);
            let carry = match (count, sym::register(srcs[2])) {
                (3, Some(mask)) => Some(self.mask_bit(pc, mask)?),
                (3, None) => return Err(form(pc, inst, "a carry that is no mask register")),
                _ => None,
            };
            let (value, out) =
                (self.b.carried(name, a, b, carry)).ok_or_else(|| refused(pc, inst))?;
            self.vput(dst, value);
            self.put_mask(((opsel << 3) | abs) & 0x7F, out);
            return Ok(());
        }
        if compare && (name.ends_with("_u64") || name.ends_with("_i64")) {
            let condition = self.wide_compare(pc, inst, name, srcs[0], srcs[1])?;
            self.put_compare(name, dst & 0x7F, condition);
            return Ok(());
        }
        if matches!(name, "v_mbcnt_lo_u32_b32" | "v_mbcnt_hi_u32_b32") {
            return self.mbcnt(pc, inst, name, dst, srcs);
        }
        if name == "v_pack_b32_f16" {
            if clamp || omod != 0 {
                return Err(form(pc, inst, "an output modifier on packed halves"));
            }
            return self.pack_b32(pc, dst, srcs, (abs, neg, opsel));
        }
        if matches!(name, "v_lshlrev_b64" | "v_lshrrev_b64" | "v_ashrrev_i64") {
            return self.wide_shift(pc, name, dst, srcs);
        }
        if name.ends_with("_f16") || name == "v_cvt_f16_f32" {
            return self.vop3_half(pc, inst, name, op);
        }
        if !compare && opsel != 0 {
            return Err(form(pc, inst, "a half selection"));
        }
        if (omod != 0 || clamp) && !float_out {
            return Err(form(pc, inst, "an output modifier on an integer result"));
        }
        if (abs != 0 || neg != 0) && !float_in {
            return Err(form(pc, inst, "a float modifier on an integer operand"));
        }
        if matches!(name, "v_sub_f32" | "v_subrev_f32") && abs == 0 && neg == 0 {
            let (left, right) = match name {
                "v_sub_f32" => (srcs[0], srcs[1]),
                _ => (srcs[1], srcs[0]),
            };
            if let Some(value) = self.derivative(pc, inst, left, right)? {
                self.vput(dst, value);
                return Ok(());
            }
        }
        let mut values = Vec::with_capacity(count);
        for (i, src) in srcs.iter().take(count).enumerate() {
            let bits = self.sv(pc, *src)?;
            values.push(self.modified(bits, abs >> i & 1 != 0, neg >> i & 1 != 0));
        }
        if compare {
            let condition = match values.as_slice() {
                &[a, b] => self.compare(name, a, b),
                _ => None,
            };
            let condition = condition.ok_or_else(|| refused(pc, inst))?;
            self.put_compare(name, dst & 0x7F, condition);
            return Ok(());
        }
        let value = match (name, values.as_slice()) {
            ("v_cndmask_b32", &[a, b, _]) => {
                self.choice(dst, srcs[0], srcs[1]);
                let mask = sym::register(srcs[2]).ok_or_else(|| refused(pc, inst))?;
                let chosen = self.mask_bit(pc, mask)?;
                self.b.select(chosen, b, a)
            }
            ("v_mac_f32" | "v_mac_legacy_f32", &[a, b]) => {
                let c = self.vreg(pc, dst)?;
                self.b.mad(name == "v_mac_legacy_f32", a, b, c)
            }
            ("v_fmac_f32", &[a, b]) => {
                let c = self.vreg(pc, dst)?;
                self.b.fmath(Mf::Fma, &[a, b, c])
            }
            ("v_cvt_pkrtz_f16_f32", &[a, b]) => self.pack_halves(a, b, Rounding::TowardZero),
            (_, values) => (self.b.alu(name, values)).ok_or_else(|| refused(pc, inst))?,
        };
        let value = self.output_modified(value, clamp, omod);
        self.vput(dst, value);
        Ok(())
    }

    /// A float result scaled by two, four or a half, then clamped to zero and one.
    fn output_modified(&mut self, value: Handle<E>, clamp: bool, omod: u8) -> Handle<E> {
        let mut value = value;
        if omod != 0 {
            let by = self.b.f32([2.0, 4.0, 0.5][usize::from(omod - 1) % 3]);
            let x = self.b.float(value);
            let scaled = self.b.bin(Bo::Multiply, x, by);
            value = self.b.bits(scaled);
        }
        if clamp {
            value = self.b.fmath(Mf::Saturate, &[value]);
        }
        value
    }

    /// `v_writelane_b32` and `v_readlane_b32` with a constant lane: how a program keeps a scalar
    /// register in a vector one. A lane nothing wrote that way is read as this lane's own value.
    fn lane(&mut self, pc: u32, inst: &Inst, name: &str, dst: u8, srcs: [Operand; 3]) -> Done {
        let Operand::Int(lane) = srcs[1] else {
            if self.wave.exact {
                return self.lane_whole(pc, inst, name, dst, srcs);
            }
            // A lane the program computes is the first that runs of some mask, which here is
            // this one, unless the register is one the program keeps scalars in.
            let from = match (name, srcs[0]) {
                ("v_readlane_b32", Operand::Vgpr(from)) => Some(from),
                _ => None,
            };
            let kept = |slot: &Reg| matches!(slot, Reg::Spill(n, _) if Some(*n) == from);
            let Some(from) = from.filter(|_| !self.blk.spills.iter().any(kept)) else {
                return Err(form(pc, inst, "a lane the program computes"));
            };
            let mut value = self.vreg(pc, from)?;
            match self.wave.subgroups {
                true => {
                    let index = self.sv(pc, srcs[1])?;
                    value = self.gather(value, index);
                }
                false => self.note(wave::LANE_AS_THIS),
            }
            self.put(Reg::S(dst & 0x7F), value);
            return Ok(());
        };
        let lane = lane as u8;
        // A fold's result is the same in every lane it reaches. Read at a lane other than the
        // first it is a step of the fold still, which joins the wave's two halves.
        if let ("v_readlane_b32", Operand::Vgpr(from)) = (name, srcs[0]) {
            if self.wave.waved.get(&Reg::V(from)) == Some(&Waved::Folded) {
                let (value, to) = (self.vreg(pc, from)?, Reg::S(dst & 0x7F));
                self.put(to, value);
                if lane != 0 {
                    self.wave.waved.insert(to, Waved::Foreign(Reg::V(from)));
                }
                return Ok(());
            }
        }
        if self.wave.exact {
            return self.lane_whole(pc, inst, name, dst, srcs);
        }
        if name == "v_writelane_b32" {
            let value = match self.computed_place(pc, srcs[0]) {
                Some(place) => place,
                None => self.sv(pc, srcs[0])?,
            };
            self.put(Reg::Spill(dst, lane), value);
            return Ok(());
        }
        let Operand::Vgpr(from) = srcs[0] else {
            return Err(form(pc, inst, "a source that is no vector register"));
        };
        // A table's word comes back as `sym` knows it: the register names it, and holds nothing.
        match self.blk.state.spilled(from, lane).cloned() {
            Some(Sym::Word(at)) if at.index.is_some() => {
                let place = self.get(pc, Reg::Spill(from, lane));
                self.put_place(pc, dst & 0x7F, place, &at);
                return Ok(());
            }
            Some(Sym::Word(_)) => {
                self.blk.defined.insert(Reg::S(dst & 0x7F));
                return Ok(());
            }
            _ => {}
        }
        let slot = Reg::Spill(from, lane);
        let value = match self.blk.spills.contains(&slot) {
            true => self.get(pc, slot),
            false if self.wave.shared_wave.threads.is_some() => {
                let (value, lane) = (self.vreg(pc, from)?, self.b.u32(u32::from(lane)));
                self.gather(value, lane)
            }
            false => {
                // ponytail: exact where the value is the same in every lane, as `v_readfirstlane_b32` is.
                self.note(wave::LANE_AS_THIS);
                self.vreg(pc, from)?
            }
        };
        self.put(Reg::S(dst & 0x7F), value);
        Ok(())
    }

    /// `v_writelane_b32` and `v_readlane_b32` in a wave kept whole, where an invocation's
    /// vector register is its lane's: a write is the store of the lane whose number it is,
    /// whether that lane runs or not, and a read is that lane's value, picked. So a register a
    /// program keeps a table in is a vector register still: a whole write of it under the lane
    /// mask leaves the lanes that do not run as they were. A table's word keeps its place
    /// beside the lane, as `sym` knows it.
    fn lane_whole(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        dst: u8,
        srcs: [Operand; 3],
    ) -> Done {
        let width = wave::width(self.program);
        let threads = self.wave.shared_wave.threads.unwrap_or(width);
        let constant = match srcs[1] {
            Operand::Int(lane) => Some(lane as u32 & (width - 1)),
            _ => None,
        };
        if constant.map_or(threads < width, |lane| lane >= threads) {
            return Err(form(pc, inst, wave::NO_SUCH_LANE));
        }
        if name == "v_writelane_b32" {
            // A table's word at a place a run computed is kept by that place alone.
            if let (Some(place), Some(lane)) = (self.computed_place(pc, srcs[0]), constant) {
                self.put(Reg::Spill(dst, lane as u8), place);
                return Ok(());
            }
            let value = self.sv(pc, srcs[0])?;
            let number = self.lane_named(pc, srcs[1], width)?;
            let lane = self.wave_lane();
            let (mine, old) = (self.b.bin(Bo::Equal, lane, number), self.raw(Reg::V(dst)));
            let value = self.b.select(mine, value, old);
            self.put(Reg::V(dst), value);
            *self.blk.versions.entry(dst).or_default() += 1;
            self.blk.permuted.remove(&dst);
            return Ok(());
        }
        let Operand::Vgpr(from) = srcs[0] else {
            return Err(form(pc, inst, "a source that is no vector register"));
        };
        let known = constant.and_then(|lane| self.blk.state.spilled(from, lane as u8).cloned());
        match (known, constant) {
            (Some(Sym::Word(at)), Some(lane)) if at.index.is_some() => {
                let place = self.get(pc, Reg::Spill(from, lane as u8));
                self.put_place(pc, dst & 0x7F, place, &at);
                return Ok(());
            }
            (Some(Sym::Word(_)), _) => {
                self.blk.defined.insert(Reg::S(dst & 0x7F));
                return Ok(());
            }
            _ => {}
        }
        let (value, number) = (self.vreg(pc, from)?, self.lane_named(pc, srcs[1], width)?);
        let value = self.wave_pick(value, number);
        self.put(Reg::S(dst & 0x7F), value);
        Ok(())
    }

    /// The lane an operand numbers: its low bits, as many as number a wave's lanes.
    fn lane_named(&mut self, pc: u32, operand: Operand, width: u32) -> Value {
        let (number, last) = (self.sv(pc, operand)?, self.b.u32(width - 1));
        Ok(self.b.bin(Bo::And, number, last))
    }

    /// A vector source as a 64-bit value's two dwords: a register and the next, or a constant extended.
    fn vv64(&mut self, pc: u32, operand: Operand) -> Result<[Handle<E>; 2], NotTranslated> {
        match operand {
            Operand::Vgpr(n) => Ok([self.vreg(pc, n)?, self.vreg(pc, n.wrapping_add(1))?]),
            _ => self.sv64(pc, operand),
        }
    }

    /// A comparison of two 64-bit values: the high dwords decide, the low ones where those are equal.
    pub(super) fn wide_compare(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        a: Operand,
        b: Operand,
    ) -> Value {
        let rest = (name.strip_prefix("v_cmpx_")).or_else(|| name.strip_prefix("v_cmp_"));
        let Some((rel, kind)) = rest.and_then(|rest| rest.rsplit_once('_')) else {
            return Err(refused(pc, inst));
        };
        let ([al, ah], [bl, bh]) = (self.vv64(pc, a)?, self.vv64(pc, b)?);
        let (low_equal, high_equal) =
            (self.b.bin(Bo::Equal, al, bl), self.b.bin(Bo::Equal, ah, bh));
        let equal = self.b.bin(Bo::LogicalAnd, low_equal, high_equal);
        Ok(match rel {
            "eq" => equal,
            "lg" | "ne" => self.b.lnot(equal),
            "lt" | "le" | "gt" | "ge" => {
                let strict = if rel.starts_with('l') { "lt" } else { "gt" };
                let high = self.b.icmp(strict, kind == "i64", ah, bh);
                let low = self.b.icmp(rel, false, al, bl);
                let (Some(high), Some(low)) = (high, low) else {
                    return Err(refused(pc, inst));
                };
                let tied = self.b.bin(Bo::LogicalAnd, high_equal, low);
                self.b.bin(Bo::LogicalOr, high, tied)
            }
            _ => return Err(refused(pc, inst)),
        })
    }

    /// `v_fma_mix_f32`: a fused multiply-add whose every source is a whole float or a 16-bit half.
    pub(super) fn fma_mix(&mut self, pc: u32, name: &str, op: FmaMixOp) -> Done {
        let FmaMixOp {
            dst,
            srcs,
            half_high,
            halved,
            neg,
            abs,
            clamp,
        } = op;
        let mut values = Vec::with_capacity(3);
        for (i, src) in srcs.iter().enumerate() {
            let as_half = (halved >> i) & 1 != 0;
            let mut x = match (as_half, *src) {
                // An inline float constant read as a half is that value as a half.
                (true, Operand::Float(word)) => {
                    let bits = self.b.u32(half_word(word));
                    self.half(bits, false)
                }
                (true, _) => {
                    let bits = self.sv(pc, *src)?;
                    self.half(bits, (half_high >> i) & 1 != 0)
                }
                (false, _) => {
                    let bits = self.sv(pc, *src)?;
                    self.b.float(bits)
                }
            };
            if abs >> i & 1 != 0 {
                x = self.b.math(Mf::Abs, &[x]);
            }
            if neg >> i & 1 != 0 {
                x = self.b.un(Uo::Negate, x);
            }
            values.push(x);
        }
        let mut value = match name {
            "v_fma_mix_f32" => self.b.math(Mf::Fma, &values),
            // A 16-bit result is the whole sum rounded once.
            _ => {
                let [a, b, c] = [0, 1, 2].map(|i| self.b.bits(values[i]));
                let whole = self.fused(a, b, c);
                self.b.float(whole)
            }
        };
        if clamp {
            value = self.b.math(Mf::Saturate, &[value]);
        }
        let value = match name {
            "v_fma_mix_f32" => self.b.bits(value),
            // The 16-bit forms write one half of the destination and keep the other.
            _ => {
                let wide = self.b.bits(value);
                let half = self.narrow(wide);
                let (low, old) = (self.b.u32(0xFFFF), self.raw(Reg::V(dst)));
                match name {
                    "v_fma_mixlo_f16" => {
                        let high = self.b.u32(0xFFFF_0000);
                        let kept = self.b.bin(Bo::And, old, high);
                        self.b.bin(Bo::InclusiveOr, kept, half)
                    }
                    _ => {
                        let sixteen = self.b.u32(16);
                        let raised = self.b.bin(Bo::ShiftLeft, half, sixteen);
                        let kept = self.b.bin(Bo::And, old, low);
                        self.b.bin(Bo::InclusiveOr, kept, raised)
                    }
                }
            }
        };
        self.vput(dst, value);
        Ok(())
    }

    /// `v_pk_*_f16`: one operation over the low halves of its sources and again over the high
    /// ones, each a 16-bit float; `sides` says for each result which half of each source it
    /// reads and which sources it negates.
    pub(super) fn pk_half(
        &mut self,
        pc: u32,
        inst: &Inst,
        dst: u8,
        srcs: [Operand; 3],
        sides: [(u8, u8); 2],
        clamp: bool,
    ) -> Done {
        let name = inst.name();
        let count = inst.op().map_or(0, |op| usize::from(op.sources()));
        let wide = (name.strip_prefix("v_pk_"))
            .and_then(|rest| rest.strip_suffix("_f16"))
            .map(|kind| format!("v_{kind}_f32"))
            .ok_or_else(|| refused(pc, inst))?;
        let mut results = Vec::with_capacity(2);
        for (select, negate) in sides {
            let mut inputs = Vec::with_capacity(count);
            for (i, src) in srcs.iter().take(count).enumerate() {
                // An inline float constant is that value as a half, in the low half.
                let bits = match src {
                    Operand::Float(word) => self.b.u32(half_word(*word)),
                    _ => self.sv(pc, *src)?,
                };
                let mut x = self.half(bits, (select >> i) & 1 != 0);
                if (negate >> i) & 1 != 0 {
                    x = self.b.un(Uo::Negate, x);
                }
                inputs.push(self.b.bits(x));
            }
            let mut value = match (name, inputs.as_slice()) {
                ("v_pk_fma_f16", &[a, b, c]) => self.fused(a, b, c),
                _ => (self.b.alu(&wide, &inputs)).ok_or_else(|| refused(pc, inst))?,
            };
            if clamp {
                value = self.b.fmath(Mf::Saturate, &[value]);
            }
            results.push(value);
        }
        self.note_half(name);
        let rounding = self.half_rounding();
        let packed = self.pack_halves(results[0], results[1], rounding);
        self.vput(dst, packed);
        Ok(())
    }

    /// `v_pack_b32_f16`: the chosen 16-bit half of each source, the first in the low half of the result.
    fn pack_b32(
        &mut self,
        pc: u32,
        dst: u8,
        srcs: [Operand; 3],
        (abs, neg, opsel): (u8, u8, u8),
    ) -> Done {
        let mut halves = Vec::with_capacity(2);
        for (i, src) in srcs.iter().take(2).enumerate() {
            // An inline float constant is a 16-bit one here, which the operand does not spell.
            let mut half = match src {
                Operand::Float(word) => self.b.u32(half_word(*word)),
                _ => self.sv(pc, *src)?,
            };
            if (opsel >> i) & 1 != 0 {
                let sixteen = self.b.u32(16);
                half = self.b.bin(Bo::ShiftRight, half, sixteen);
            }
            let low = self.b.u32(0xFFFF);
            half = self.b.bin(Bo::And, half, low);
            if (abs >> i) & 1 != 0 {
                let magnitude = self.b.u32(0x7FFF);
                half = self.b.bin(Bo::And, half, magnitude);
            }
            if (neg >> i) & 1 != 0 {
                let sign = self.b.u32(0x8000);
                half = self.b.bin(Bo::ExclusiveOr, half, sign);
            }
            halves.push(half);
        }
        let sixteen = self.b.u32(16);
        let raised = self.b.bin(Bo::ShiftLeft, halves[1], sixteen);
        let value = self.b.bin(Bo::InclusiveOr, halves[0], raised);
        self.vput(dst, value);
        Ok(())
    }

    /// The 16-bit interpolation: the second step reads one half of a parameter's component, interpolated,
    /// and leaves it as a 16-bit float; the first step's partial sum is only ever the second's input.
    pub(super) fn interp_half(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        dst: u8,
        place: Operand,
    ) -> Done {
        if !self.io.fragment {
            return Err(refused(pc, inst));
        }
        if name != "v_interp_p2_f16" {
            self.blk.defined.insert(Reg::V(dst));
            return Ok(());
        }
        // The first source field is no operand here: the attribute in bits 5:0, the component in 7:6, the half in 8.
        let code = match place {
            Operand::Sgpr(n) => u32::from(n),
            Operand::Int(n) if n >= 0 => 128 + n as u32,
            Operand::Int(n) => (192 - n) as u32,
            Operand::Reserved(code) => u32::from(code),
            Operand::Vgpr(n) => 256 + u32::from(n),
            _ => {
                return Err(form(
                    pc,
                    inst,
                    "an attribute field that reads as a status operand",
                ))
            }
        };
        let (attr, chan, high) = ((code & 0x3F) as u8, (code >> 6) & 3, (code >> 8) & 1 != 0);
        let Some(input) = self.program.inputs.get(usize::from(attr)) else {
            return Err(form(
                pc,
                inst,
                "an attribute its package's input table does not list",
            ));
        };
        let slot = input.slot;
        if self.io.attributes.contains_key(&slot) {
            return Err(form(pc, inst, "an input read both whole and as halves"));
        }
        let global = match self.io.halves.get(&(slot, high)) {
            Some(&global) => global,
            None => {
                let ty = vector(&mut self.module, VectorSize::Quad, Scalar::F32);
                let half = if high { "high" } else { "low" };
                let global = self.private(format!("attr{slot}_{half}"), ty);
                self.io.halves.insert((slot, high), global);
                global
            }
        };
        let pointer = self.global(global);
        let cell = self.b.index(pointer, chan);
        let value = self.b.load(cell);
        // The device interpolates the half as a float; the sum is rounded to 16 bits once, as the
        // hardware rounds its second step's.
        let wide = self.b.bits(value);
        let half = self.narrow(wide);
        self.vput_half(dst, half);
        Ok(())
    }

    /// `v_mbcnt_*` over a mask of every lane: how many lanes of the wave come before this one, in
    /// the mask's low half or in its high half, added to the second source.
    fn mbcnt(&mut self, pc: u32, inst: &Inst, name: &str, dst: u8, srcs: [Operand; 3]) -> Done {
        if srcs[0] != Operand::Int(-1) && self.wave.exact {
            // The mask's dword is the wave's: its bits below this lane's place in that half.
            let (mask, base) = (self.sv(pc, srcs[0])?, self.sv(pc, srcs[1])?);
            let (lane, half) = (self.wave_lane(), self.b.u32(WAVE / 2));
            let below = match name {
                "v_mbcnt_lo_u32_b32" => self.b.math(Mf::Min, &[lane, half]),
                _ => {
                    let past = self.b.math(Mf::Max, &[lane, half]);
                    self.b.bin(Bo::Subtract, past, half)
                }
            };
            let before = self.b.low_bits(below);
            let counted = self.b.bin(Bo::And, mask, before);
            let count = self.b.math(Mf::CountOneBits, &[counted]);
            let value = self.b.bin(Bo::Add, count, base);
            self.vput(dst, value);
            return Ok(());
        }
        if srcs[0] != Operand::Int(-1) {
            // The lanes of a mask before this one, counted: the low half's instruction gives
            // the whole count, since a mask here holds this lane's bit and no other's.
            if !self.wave.subgroups && !self.io.fragment {
                return Err(form(pc, inst, "a mask that is not every lane"));
            }
            let mut value = self.sv(pc, srcs[1])?;
            if name == "v_mbcnt_lo_u32_b32" {
                let (mask, one) = (self.sv(pc, srcs[0])?, self.b.u32(1));
                let bit = self.b.bin(Bo::And, mask, one);
                let how = naga::CollectiveOperation::ExclusiveScan;
                let before =
                    (self.collective("v_add_u32", how, bit)).ok_or_else(|| refused(pc, inst))?;
                value = self.b.bin(Bo::Add, value, before);
            }
            self.vput(dst, value);
            return Ok(());
        }
        let thread = match (self.io.mesh, self.wave.subgroups) {
            (Some(mesh), _) => self.mesh_ids(mesh).0,
            (None, true) => self.lane_number(),
            // Each run of a geometry pair's body is the first lane of its wave.
            (None, false) if self.io.pair.is_some() => self.b.u32(0),
            // A pixel that is a wave of one lane is its first.
            (None, false) if self.io.fragment => {
                self.note("a lane's number in its wave read as the first");
                self.b.u32(0)
            }
            (None, false) => {
                return Err(form(
                    pc,
                    inst,
                    "a lane's number in a program that is one lane of no wave",
                ))
            }
        };
        let lanes = if self.program.wave32 { WAVE / 2 } else { WAVE };
        let (last, half) = (self.b.u32(lanes - 1), self.b.u32(WAVE / 2));
        let lane = self.b.bin(Bo::And, thread, last);
        let before = match name {
            "v_mbcnt_lo_u32_b32" => self.b.math(Mf::Min, &[lane, half]),
            _ => {
                let past = self.b.math(Mf::Max, &[lane, half]);
                self.b.bin(Bo::Subtract, past, half)
            }
        };
        let base = self.sv(pc, srcs[1])?;
        let value = self.b.bin(Bo::Add, before, base);
        self.vput(dst, value);
        Ok(())
    }

    /// A mesh thread's primitive: the dword of three vertex numbers and a cull bit, kept for the entry point.
    fn export_primitive(&mut self, pc: u32, en: u8, source: u8) -> Done {
        let Some(mesh) = self.io.mesh else {
            return Ok(());
        };
        if en & 1 == 0 {
            return Ok(());
        }
        let value = self.vreg(pc, source)?;
        let active = self.blk.masked.then(|| self.active());
        if active.is_some() {
            self.b.open();
        }
        let pointer = self.global(mesh.prim);
        self.b.push(Statement::Store { pointer, value });
        let pointer = self.global(mesh.prim_set);
        let value = self.b.emit(E::Literal(Literal::Bool(true)));
        self.b.push(Statement::Store { pointer, value });
        if let Some(condition) = active {
            let accept = self.b.close();
            self.b.push(Statement::If {
                condition,
                accept,
                reject: Block::new(),
            });
        }
        Ok(())
    }

    /// The part of a dword an `sdwa` selector names: a byte, a 16-bit half or the whole.
    fn sdwa_part(
        &mut self,
        pc: u32,
        inst: &Inst,
        value: Handle<E>,
        sel: u32,
        signed: bool,
    ) -> Value {
        Ok(match sel {
            0..=3 => self.field(value, 8 * sel, 8, signed),
            4 | 5 => self.field(value, 16 * (sel - 4), 16, signed),
            6 => value,
            _ => return Err(form(pc, inst, "a part selector that names nothing")),
        })
    }

    /// The sources of an instruction whose trailing word selects a part of each: the word names the
    /// first, `second` is the instruction's own register field.
    pub(super) fn sdwa_sources(
        &mut self,
        pc: u32,
        inst: &Inst,
        word: u32,
        second: Option<u8>,
    ) -> Result<(Handle<E>, Option<Handle<E>>), NotTranslated> {
        // Bits 20, 21, 28 and 29 negate or take the magnitude of a source, read as a float.
        let register = |cx: &mut Self, number: u8, scalar: bool| match scalar {
            true => cx.sreg(pc, number),
            false => cx.vreg(pc, number),
        };
        // The float they are read as is the instruction's: a 16-bit one's sign is bit 15.
        let half = inst.name().ends_with("_f16");
        let modified = |cx: &mut Self, part: Handle<E>, abs: bool, neg: bool| match half {
            true => {
                let (mut part, sign) = (part, cx.b.u32(0x8000));
                if abs {
                    let rest = cx.b.u32(!0x8000);
                    part = cx.b.bin(Bo::And, part, rest);
                }
                if neg {
                    part = cx.b.bin(Bo::ExclusiveOr, part, sign);
                }
                part
            }
            false => cx.modified(part, abs, neg),
        };
        let first = register(self, word as u8, (word >> 23) & 1 != 0)?;
        let first = self.sdwa_part(pc, inst, first, (word >> 16) & 7, (word >> 19) & 1 != 0)?;
        let first = modified(self, first, (word >> 21) & 1 != 0, (word >> 20) & 1 != 0);
        let second = match second {
            Some(number) => {
                let value = register(self, number, word >> 31 != 0)?;
                let part =
                    self.sdwa_part(pc, inst, value, (word >> 24) & 7, (word >> 27) & 1 != 0)?;
                Some(modified(
                    self,
                    part,
                    (word >> 29) & 1 != 0,
                    (word >> 28) & 1 != 0,
                ))
            }
            None => None,
        };
        Ok((first, second))
    }

    /// Writes a result to the part of the destination an `sdwa` word selects, the rest of it zero or kept.
    fn sdwa_put(&mut self, pc: u32, inst: &Inst, word: u32, dst: u8, value: Handle<E>) -> Done {
        let (sel, unused) = ((word >> 8) & 7, (word >> 11) & 3);
        // Bit 13 clamps a float result and bits 15:14 scale it.
        let (clamp, omod) = ((word >> 13) & 1 != 0, ((word >> 14) & 3) as u8);
        let mut value = value;
        if clamp || omod != 0 {
            let name = inst.name();
            let float_out = (name.ends_with("_f32") && !name.starts_with("v_cvt_"))
                || name.starts_with("v_cvt_f32_");
            match (float_out, is_half(name)) {
                (true, _) => value = self.output_modified(value, clamp, omod),
                // A 16-bit float kept to zero and one is zero, one or itself: no rounding.
                (false, true) if omod == 0 => {
                    let wide = self.widen(value);
                    let kept = self.b.fmath(Mf::Saturate, &[wide]);
                    value = self.b.half_of(kept, Rounding::TowardZero);
                }
                (false, true) => return Err(form(pc, inst, "a scale on a 16-bit result")),
                (false, false) => {
                    return Err(form(pc, inst, "an output modifier on an integer result"))
                }
            }
        }
        let (first, width) = match sel {
            0..=3 => (8 * sel, 8),
            4 | 5 => (16 * (sel - 4), 16),
            6 => {
                self.vput(dst, value);
                return Ok(());
            }
            _ => return Err(form(pc, inst, "a part selector that names nothing")),
        };
        let mask = ((1u32 << width) - 1) << first;
        let (by, bits) = (self.b.u32(first), self.b.u32(mask));
        let raised = self.b.bin(Bo::ShiftLeft, value, by);
        let placed = self.b.bin(Bo::And, raised, bits);
        let value = match unused {
            0 => placed,
            2 => {
                let (old, rest) = (self.raw(Reg::V(dst)), self.b.u32(!mask));
                let kept = self.b.bin(Bo::And, old, rest);
                self.b.bin(Bo::InclusiveOr, kept, placed)
            }
            _ => return Err(form(pc, inst, "a sign-extended part of the destination")),
        };
        self.vput(dst, value);
        Ok(())
    }

    /// The private `vec4` a pixel input arrives in, by the attribute number the code names.
    fn attribute(
        &mut self,
        pc: u32,
        inst: &Inst,
        attr: u8,
        interpolated: bool,
    ) -> Result<Handle<naga::GlobalVariable>, NotTranslated> {
        let Some(input) = self.program.inputs.get(usize::from(attr)) else {
            return Err(form(
                pc,
                inst,
                "an attribute its package's input table does not list",
            ));
        };
        let slot = input.slot;
        if self.io.halves.keys().any(|(held, _)| *held == slot) {
            return Err(form(pc, inst, "an input read both whole and as halves"));
        }
        if let Some((global, any)) = self.io.attributes.get_mut(&slot) {
            *any |= interpolated;
            return Ok(*global);
        }
        let ty = vector(&mut self.module, VectorSize::Quad, Scalar::F32);
        let global = self.private(format!("attr{slot}"), ty);
        self.io.attributes.insert(slot, (global, interpolated));
        Ok(global)
    }

    pub(super) fn vintrp(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        dst: u8,
        attr: u8,
        chan: u8,
    ) -> Done {
        if !self.io.fragment {
            return Err(refused(pc, inst));
        }
        // The first step's partial sum is only ever the second step's input, which reads the
        // whole interpolated value from the stage instead.
        // ponytail: the stage's own interpolation stands in for the barycentric pair the
        // instruction reads, so a centroid or sample pair reads as the declared one.
        if name == "v_interp_p1_f32" {
            self.blk.defined.insert(Reg::V(dst));
            return Ok(());
        }
        let global = self.attribute(pc, inst, attr, name != "v_interp_mov_f32")?;
        let pointer = self.global(global);
        let cell = self.b.index(pointer, u32::from(chan & 3));
        let value = self.b.load(cell);
        let bits = self.b.bits(value);
        self.vput(dst, bits);
        Ok(())
    }

    pub(super) fn exp(
        &mut self,
        pc: u32,
        inst: &Inst,
        target: u8,
        en: u8,
        srcs: [u8; 4],
        compr: bool,
    ) -> Done {
        if self.io.mesh.is_some() && target == PRIM {
            return self.export_primitive(pc, en, srcs[0]);
        }
        if self.io.launch.is_some() {
            return Err(form(pc, inst, "a compute program"));
        }
        // An export of nothing is the one a wave with no vertex still has to make.
        if !self.io.fragment && en == 0 {
            return Ok(());
        }
        let colour = target < MRT_COUNT;
        let known = match self.io.fragment {
            true => colour || target == MRTZ || target == NULL_TARGET,
            false => target == POS0 || target == POS1 || target >= PARAM0,
        };
        if !known {
            return Err(form(pc, inst, "that target"));
        }
        if target == NULL_TARGET {
            return Ok(());
        }
        if compr && !colour {
            return Err(form(
                pc,
                inst,
                "packed halves to a target that is not a colour",
            ));
        }
        if target == MRTZ && en != 1 {
            return Err(form(pc, inst, "a stencil, a sample mask or an alpha"));
        }
        let mut parts = Vec::with_capacity(4);
        for i in 0..4u8 {
            // Packed, each source holds two components as halves, and its enable bit is the pair's first.
            let (source, enabled) = match compr {
                true => (srcs[usize::from(i / 2)], en >> (i & !1) & 1 != 0),
                false => (srcs[usize::from(i)], en >> i & 1 != 0),
            };
            parts.push(match (enabled, compr) {
                (false, _) => self.b.f32(0.0),
                (true, false) => {
                    let bits = self.vreg(pc, source)?;
                    self.b.float(bits)
                }
                (true, true) => {
                    let bits = self.vreg(pc, source)?;
                    self.half(bits, i % 2 == 1)
                }
            });
        }
        let masked = self.blk.masked;
        let active = masked.then(|| self.active());
        if masked {
            self.b.open();
        }
        if target == MRTZ {
            let global = match self.io.depth {
                Some(global) => global,
                None => {
                    let ty = self.ty(TypeInner::Scalar(Scalar::F32));
                    let global = self.private("depth".to_owned(), ty);
                    self.io.depth = Some(global);
                    global
                }
            };
            let pointer = self.global(global);
            self.b.push(Statement::Store {
                pointer,
                value: parts[0],
            });
        } else {
            let ty = vector(&mut self.module, VectorSize::Quad, Scalar::F32);
            let global = self.export_global(target);
            let pointer = self.global(global);
            let value = self.b.emit(E::Compose {
                ty,
                components: parts,
            });
            self.b.push(Statement::Store { pointer, value });
            if let (Some(mesh), POS0) = (self.io.mesh, target) {
                let pointer = self.global(mesh.pos_set);
                let value = self.b.emit(E::Literal(Literal::Bool(true)));
                self.b.push(Statement::Store { pointer, value });
            }
        }
        if let Some(condition) = active {
            let accept = self.b.close();
            self.b.push(Statement::If {
                condition,
                accept,
                reject: Block::new(),
            });
        }
        Ok(())
    }

    /// Vector comparison (VOPC), covering SDWA, 64-bit integer, and 32/16-bit forms.
    pub(super) fn vopc(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        src0: Operand,
        src1: u8,
        extra: Option<u32>,
    ) -> Done {
        // A comparison of parts of its registers; bit 15 of the word says a mask register other
        // than the comparison's own takes the result, and bits 14:8 which.
        if let (Operand::Sdwa, Some(word)) = (src0, extra) {
            let (a, b) = self.sdwa_sources(pc, inst, word, Some(src1))?;
            let b = b.ok_or_else(|| refused(pc, inst))?;
            let condition = self.compared(pc, inst, name, a, b)?;
            let dst = match (word >> 15) & 1 {
                0 => VCC,
                _ => ((word >> 8) & 0x7F) as u8,
            };
            self.put_compare(name, dst, condition);
            return Ok(());
        }
        if name.ends_with("_u64") || name.ends_with("_i64") {
            let condition = self.wide_compare(pc, inst, name, src0, Operand::Vgpr(src1))?;
            self.put_compare(name, VCC, condition);
            return Ok(());
        }
        let a = match src0 {
            Operand::Float(word) if name.ends_with("_f16") => self.b.u32(half_word(word)),
            _ => self.sv(pc, src0)?,
        };
        let b = self.vreg(pc, src1)?;
        let condition = self.compared(pc, inst, name, a, b)?;
        self.put_compare(name, VCC, condition);
        Ok(())
    }

    /// Packed 16-bit shift (`v_pk_lshlrev_b16` / `v_pk_lshrrev_b16`).
    pub(super) fn pk_shift_b16(
        &mut self,
        pc: u32,
        name: &str,
        dst: u8,
        srcs: [Operand; 3],
        opsel: [u8; 2],
    ) -> Done {
        // Each half of the second source moved by the low four bits of a half of the first.
        let (count, value) = (self.sv(pc, srcs[0])?, self.sv(pc, srcs[1])?);
        let (low, most, sixteen) = (self.b.u32(0xFFFF), self.b.u32(15), self.b.u32(16));
        let mut halves = Vec::with_capacity(2);
        for select in opsel {
            let mut parts = [count, value];
            for (i, part) in parts.iter_mut().enumerate() {
                if (select >> i) & 1 != 0 {
                    *part = self.b.bin(Bo::ShiftRight, *part, sixteen);
                }
                *part = self.b.bin(Bo::And, *part, low);
            }
            let by = self.b.bin(Bo::And, parts[0], most);
            halves.push(match name {
                "v_pk_lshrrev_b16" => self.b.bin(Bo::ShiftRight, parts[1], by),
                _ => {
                    let moved = self.b.bin(Bo::ShiftLeft, parts[1], by);
                    self.b.bin(Bo::And, moved, low)
                }
            });
        }
        let high = self.b.bin(Bo::ShiftLeft, halves[1], sixteen);
        let packed = self.b.bin(Bo::InclusiveOr, halves[0], high);
        self.vput(dst, packed);
        Ok(())
    }
}

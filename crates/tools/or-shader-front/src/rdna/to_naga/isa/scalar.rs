//! Scalar ALU, control, and scalar-memory instruction lowering (SOPP, SOP1, SOP2, SOPK, SOPC, SMEM).

use std::num::NonZeroU32;

use naga::{
    BinaryOperator as Bo, Expression as E, Handle, Literal, MathFunction as Mf, Scalar, ScalarKind,
    Span, Statement, TypeInner, VectorSize,
};

use super::super::{
    form, refused, vector, whole, Builder, Cx, Done, Inst, NotTranslated, Operand, Reg,
    ResourceKind, DYNAMIC_ROWS, EXEC, FETCH_BASE, ORDERED, SLOT_DWORDS, TABLE_SLOTS, UNORDERED,
    VCC,
};
use crate::rdna::sym::{self, Loc, Sym};

/// Operands of an SMEM scalar memory load.
#[derive(Clone, Copy)]
pub(super) struct SmemOp {
    pub(super) base: u8,
    pub(super) data: Operand,
    pub(super) offset: u32,
    pub(super) soffset: Operand,
}

impl Cx<'_> {
    pub(super) fn sopp(&mut self, pc: u32, inst: &Inst, name: &str) -> Done {
        let condition = match name {
            "s_nop" | "s_inst_prefetch" | "s_waitcnt" | "s_waitcnt_depctr" | "s_endpgm"
            | "s_code_end" | "s_branch" => return Ok(()),
            "s_barrier" if self.io.leftovers.filling.is_some() => return self.mesh_barrier(),
            // Run in no order, a pixel program's wait for its turn ends at once, and its message
            // that its ordered section is done tells nobody anything.
            "s_sleep" if self.io.leftovers.ordered => return Ok(()),
            "s_sendmsg"
                if self.io.leftovers.ordered && matches!(inst, Inst::Sopp { imm: 7, .. }) =>
            {
                return Ok(())
            }
            // The counts a mesh program announces and the wait for its other threads: each thread
            // here runs alone and says by its own exports what it placed.
            "s_sendmsg" | "s_barrier" if self.io.mesh.is_some() || self.io.pair.is_some() => {
                return Ok(())
            }
            // A compute group's threads wait for one another before any reads what another
            // wrote. Waves that take turns wait where the block ends, which is here.
            "s_barrier" if self.io.launch.is_some() => {
                if self.wave.shared_wave.waves == 1 {
                    self.meet();
                    self.wave.shared_wave.met = true;
                }
                return Ok(());
            }
            "s_cbranch_scc0" | "s_cbranch_scc1" => {
                let set = self.scc_set(pc);
                let set = self.voted(set);
                match name {
                    "s_cbranch_scc0" => self.b.lnot(set),
                    _ => set,
                }
            }
            "s_cbranch_vccz" | "s_cbranch_vccnz" | "s_cbranch_execz" | "s_cbranch_execnz" => {
                let base = if name.contains("vcc") { VCC } else { EXEC };
                let any = self.mask_any(pc, base)?;
                let any = self.voted(any);
                match name.ends_with("nz") {
                    true => any,
                    false => self.b.lnot(any),
                }
            }
            _ => return Err(refused(pc, inst)),
        };
        self.put(Reg::Cond(self.blk.index), condition);
        Ok(())
    }

    /// The place a scalar source's table word is at, where a run computed it: what a move of
    /// the word into a vector register carries.
    pub(super) fn computed_place(&mut self, pc: u32, operand: Operand) -> Option<Handle<E>> {
        let r = sym::register(operand)?;
        match self.blk.state.get(usize::from(r)) {
            Some(Sym::Word(at)) if at.index.is_some() => Some(self.get(pc, Reg::Place(r))),
            _ => None,
        }
    }

    /// Gives scalar register `r` the table word at `place`, which a vector register carried.
    pub(super) fn put_place(&mut self, pc: u32, r: u8, place: Handle<E>, at: &Loc) {
        self.put(Reg::Place(r), place);
        self.blk.defined.insert(Reg::S(r));
        if self.blk.eager {
            if let Ok(value) = self.table_word(pc, r, at) {
                self.put(Reg::S(r), value);
            }
        }
    }

    /// Whether a scalar source holds a table's word, which a move carries without reading.
    fn carries_table(&self, operand: Operand, words: u8) -> bool {
        sym::register(operand).is_some_and(|r| {
            (0..words).any(|k| {
                matches!(
                    self.blk.state.get(usize::from(r) + usize::from(k)),
                    Some(Sym::Word(_) | Sym::Mixed)
                )
            })
        })
    }

    pub(in super::super) fn define_scalars(&mut self, dst: Operand, words: u8) {
        if let Some(r) = sym::register(dst) {
            for k in 0..words {
                self.blk.defined.insert(Reg::S(r + k));
            }
        }
    }

    pub(super) fn sop1(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        dst: Operand,
        src: Operand,
    ) -> Done {
        match name {
            "s_mov_b32" | "s_mov_b64" => {
                let words = if name == "s_mov_b64" { 2 } else { 1 };
                if self.carries_table(src, words) {
                    // A table's word moves as the place it holds, which is a number only where a run computed it.
                    match (sym::register(src), sym::register(dst)) {
                        (Some(from), Some(to)) => {
                            let values: Vec<_> = (0..words)
                                .map(|k| {
                                    let held = self.get(pc, Reg::S(from + k));
                                    (held, self.get(pc, Reg::Place(from + k)))
                                })
                                .collect();
                            for (k, (value, place)) in (0..words).zip(values) {
                                self.put(Reg::S(to + k), value);
                                self.put(Reg::Place(to + k), place);
                            }
                        }
                        _ => self.define_scalars(dst, words),
                    }
                } else if words == 2 {
                    let value = self.sv64(pc, src)?;
                    self.sput64(pc, dst, value)?;
                } else {
                    // The other half of the wave's result of a fold stays that through a move.
                    let half =
                        sym::register(src).and_then(|r| self.wave.waved.get(&Reg::S(r)).copied());
                    let value = self.sv(pc, src)?;
                    self.sput(pc, dst, value)?;
                    if let (Some(half), Some(to)) = (half, sym::register(dst)) {
                        self.wave.waved.insert(Reg::S(to), half);
                    }
                }
            }
            "s_not_b32" | "s_wqm_b32" => {
                let mut value = self.sv(pc, src)?;
                value = match name {
                    "s_not_b32" => self.b.not(value),
                    _ => self.whole_quad(value),
                };
                self.sput(pc, dst, value)?;
                let any = self.b.ne0(value);
                self.scc(any);
            }
            "s_not_b64" | "s_wqm_b64" => {
                let mut value = self.sv64(pc, src)?;
                value = match name {
                    "s_not_b64" => [self.b.not(value[0]), self.b.not(value[1])],
                    _ => [self.whole_quad(value[0]), value[1]],
                };
                self.sput64(pc, dst, value)?;
                let either = self.b.bin(Bo::InclusiveOr, value[0], value[1]);
                let any = self.b.ne0(either);
                self.scc(any);
            }
            // A wave of 32 lanes keeps a lane mask in one dword.
            "s_bcnt1_i32_b32" | "s_ff1_i32_b32" if self.program.wave32 && self.holds_mask(src) => {
                let (low, zero) = (self.sv(pc, src)?, self.b.u32(0));
                self.mask_read(pc, name, dst, [low, zero])?;
            }
            "s_brev_b32" | "s_bcnt1_i32_b32" | "s_ff1_i32_b32" => {
                // Half of a wave of 64 lanes' mask holds this lane's bit alone here, or nothing.
                if name != "s_brev_b32" && self.holds_mask(src) && !self.wave.exact {
                    self.note("a count over half a wave's mask read as this lane's");
                }
                // A lane alone cannot say what a count or a first bit is of: a mask an earlier
                // block saved is the wave's.
                self.wave.wave_ops |= self.wave.private_lanes && name != "s_brev_b32";
                let value = self.sv(pc, src)?;
                let fun = match name {
                    "s_brev_b32" => Mf::ReverseBits,
                    "s_bcnt1_i32_b32" => Mf::CountOneBits,
                    _ => Mf::FirstTrailingBit,
                };
                let value = self.b.math(fun, &[value]);
                self.sput(pc, dst, value)?;
                if name == "s_bcnt1_i32_b32" {
                    let any = self.b.ne0(value);
                    self.scc(any);
                }
            }
            "s_bcnt1_i32_b64" | "s_ff1_i32_b64" => {
                let own = self.sv64(pc, src)?;
                self.mask_read(pc, name, dst, own)?;
            }
            "s_flbit_i32_b32" => {
                // The first set bit counted from the top, and every bit set where there is none.
                self.wave.wave_ops |= self.wave.private_lanes;
                let value = self.sv(pc, src)?;
                let (zero, none) = (self.b.u32(0), self.b.u32(u32::MAX));
                let leading = self.b.math(Mf::CountLeadingZeros, &[value]);
                let empty = self.b.bin(Bo::Equal, value, zero);
                let value = self.b.select(empty, none, leading);
                self.sput(pc, dst, value)?;
            }
            "s_abs_i32" => {
                let value = self.sv(pc, src)?;
                let signed = self.b.sint(value);
                let magnitude = self.b.math(Mf::Abs, &[signed]);
                let value = self.b.bits(magnitude);
                self.sput(pc, dst, value)?;
                let any = self.b.ne0(value);
                self.scc(any);
            }
            "s_sext_i32_i8" | "s_sext_i32_i16" => {
                let value = self.sv(pc, src)?;
                let by = self.b.u32(if name == "s_sext_i32_i8" { 24 } else { 16 });
                let up = self.b.bin(Bo::ShiftLeft, value, by);
                let value = self.b.shift(Bo::ShiftRight, true, up, by);
                self.sput(pc, dst, value)?;
            }
            "s_bitset0_b32" | "s_bitset1_b32" => {
                let (old, bit) = (self.sv(pc, dst)?, self.sv(pc, src)?);
                let one = self.b.u32(1);
                let mask = self.b.shift(Bo::ShiftLeft, false, one, bit);
                let value = match name {
                    "s_bitset1_b32" => self.b.bin(Bo::InclusiveOr, old, mask),
                    _ => {
                        let rest = self.b.not(mask);
                        self.b.bin(Bo::And, old, rest)
                    }
                };
                self.sput(pc, dst, value)?;
            }
            "s_getpc_b64" => {
                // The code's first word is at address zero here, so the next instruction's
                // address is four times its word's number.
                let value = [self.b.u32(4 * (pc + 1)), self.b.u32(0)];
                self.sput64(pc, dst, value)?;
            }
            // A far branch, which the graph has followed to where it lands.
            "s_setpc_b64" => {}
            "s_swappc_b64" if !self.io.fragment && self.io.fetched.is_empty() => {
                self.fetch(pc, inst)?
            }
            _ if name.contains("_saveexec_") || name.contains("_wrexec_") => {
                self.save_exec(pc, inst, name, dst, src)?
            }
            _ => return Err(refused(pc, inst)),
        }
        Ok(())
    }

    /// `s_<f>_saveexec` keeps the lane mask in its destination and sets it to `f` of the source and
    /// itself; `s_<f>_wrexec` sets it and copies the new one.
    /// A count of a lane mask's lanes, or the first of them. A lane mask holds this lane's
    /// bit alone; the wave's is every lane's, gathered.
    fn mask_read(&mut self, pc: u32, name: &str, dst: Operand, own: [Handle<E>; 2]) -> Done {
        let count = name.starts_with("s_bcnt1");
        let [low, high] = match self.wave.subgroups {
            // A wave kept whole holds the mask itself.
            _ if self.wave.exact => own,
            true => self.ballot(own[0]),
            false => {
                self.note("a count over the wave's lanes read as this lane's");
                own
            }
        };
        let value = match count {
            true => {
                let (a, b) = (
                    self.b.math(Mf::CountOneBits, &[low]),
                    self.b.math(Mf::CountOneBits, &[high]),
                );
                self.b.bin(Bo::Add, a, b)
            }
            false => {
                let (first, second) = (
                    self.b.math(Mf::FirstTrailingBit, &[low]),
                    self.b.math(Mf::FirstTrailingBit, &[high]),
                );
                let (zero, word, none) = (self.b.u32(0), self.b.u32(32), self.b.u32(u32::MAX));
                let past = self.b.bin(Bo::Add, second, word);
                let (no_low, no_high) = (
                    self.b.bin(Bo::Equal, low, zero),
                    self.b.bin(Bo::Equal, high, zero),
                );
                let upper = self.b.select(no_high, none, past);
                self.b.select(no_low, upper, first)
            }
        };
        self.sput(pc, dst, value)?;
        if count {
            let any = self.b.ne0(value);
            self.scc(any);
        }
        Ok(())
    }

    fn save_exec(&mut self, pc: u32, inst: &Inst, name: &str, dst: Operand, src: Operand) -> Done {
        let wide = name.ends_with("_b64");
        let save = name.contains("_saveexec_");
        let kind = (name.strip_prefix("s_"))
            .and_then(|rest| rest.split('_').next())
            .unwrap_or_default();
        let source = match wide {
            true => self.sv64(pc, src)?.to_vec(),
            false => vec![self.sv(pc, src)?],
        };
        let mut old = Vec::with_capacity(2);
        let mut new = Vec::with_capacity(2);
        for (half, &s) in source.iter().enumerate() {
            let exec = self.raw(Reg::S(EXEC + half as u8));
            let value = (self.b.logic(kind, s, exec)).ok_or_else(|| refused(pc, inst))?;
            old.push(exec);
            new.push(value);
        }
        let kept = if save { &old } else { &new };
        match wide {
            true => self.sput64(pc, dst, [kept[0], kept[1]])?,
            false => self.sput(pc, dst, kept[0])?,
        }
        for (half, &value) in new.iter().enumerate() {
            self.put(Reg::S(EXEC + half as u8), value);
        }
        let mut bits = new[0];
        if let Some(&high) = new.get(1) {
            bits = self.b.bin(Bo::InclusiveOr, bits, high);
        }
        let any = self.b.ne0(bits);
        self.scc(any);
        Ok(())
    }

    /// The call a vertex program opens with runs a fetch routine the program does not hold: each
    /// element of the input signature arrives in the four registers from `4 + 4 * register`.
    fn fetch(&mut self, pc: u32, inst: &Inst) -> Done {
        if self.io.pair.is_some() {
            return self.pair_fetch(pc, inst);
        }
        let program = self.program;
        for input in &program.vertex_inputs {
            let first = FETCH_BASE + 4 * input.register;
            if first + 3 > u32::from(u8::MAX) {
                return Err(form(
                    pc,
                    inst,
                    "an input register past the vector registers",
                ));
            }
            let scalar = match input.component_type {
                1 => Scalar::U32,
                2 => Scalar::I32,
                _ => Scalar::F32,
            };
            let ty = vector(&mut self.module, VectorSize::Quad, scalar);
            let global = match self.io.fetched.get(&input.register) {
                Some(&(global, _)) => global,
                None => {
                    let global = self.private(format!("in{}", input.register), ty);
                    self.io.fetched.insert(input.register, (global, scalar));
                    global
                }
            };
            let pointer = self.global(global);
            let value = self.b.load(pointer);
            for c in 0..4u32 {
                // A component the element does not hold reads as the format's default: 0, 0, 0, 1.
                let part = match (input.mask >> c & 1 != 0, c, scalar.kind) {
                    (true, _, _) => {
                        let part = self.b.index(value, c);
                        self.b.bits(part)
                    }
                    (false, 3, ScalarKind::Float) => self.b.u32(1f32.to_bits()),
                    (false, 3, _) => self.b.u32(1),
                    (false, _, _) => self.b.u32(0),
                };
                self.vput((first + c) as u8, part);
            }
        }
        // The call leaves its return address in the destination pair, which nothing reads back.
        if let Inst::Sop1 { dst, .. } = inst {
            self.define_scalars(*dst, 2);
        }
        if program.vertex_inputs.is_empty() {
            self.note("a fetch call with no input signature");
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn sop2(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        dst: Operand,
        src0: Operand,
        src1: Operand,
    ) -> Done {
        if matches!(name, "s_lshl_b64" | "s_lshr_b64" | "s_ashr_i64") {
            let (pair, by) = (self.sv64(pc, src0)?, self.sv(pc, src1)?);
            let value = self.shifted64(name, by, pair);
            self.sput64(pc, dst, value)?;
            let either = self.b.bin(Bo::InclusiveOr, value[0], value[1]);
            let any = self.b.ne0(either);
            self.scc(any);
            return Ok(());
        }
        let bare = name.strip_prefix("s_").unwrap_or(name);
        if let Some(kind) = bare.strip_suffix("_b64") {
            if matches!(
                kind,
                "and" | "or" | "xor" | "andn2" | "orn2" | "nand" | "nor" | "xnor"
            ) {
                let (a, b) = (self.sv64(pc, src0)?, self.sv64(pc, src1)?);
                let low = self.b.logic(kind, a[0], b[0]);
                let high = self.b.logic(kind, a[1], b[1]);
                let (Some(low), Some(high)) = (low, high) else {
                    return Err(refused(pc, inst));
                };
                let value = [low, high];
                self.sput64(pc, dst, value)?;
                let either = self.b.bin(Bo::InclusiveOr, value[0], value[1]);
                let any = self.lanes_left(pc, [dst, src0, src1], either);
                self.scc(any);
                return Ok(());
            }
            if kind == "cselect" {
                let (a, b) = (self.sv64(pc, src0)?, self.sv64(pc, src1)?);
                let set = self.scc_set(pc);
                let value = [
                    self.b.select(set, a[0], b[0]),
                    self.b.select(set, a[1], b[1]),
                ];
                return self.sput64(pc, dst, value);
            }
            if kind == "bfm" {
                return self.field_mask64(pc, dst, src0, src1);
            }
            return Err(refused(pc, inst));
        }
        let (a, b) = (self.sv(pc, src0)?, self.sv(pc, src1)?);
        if let Some(value) = (bare.strip_suffix("_b32")).and_then(|kind| self.b.logic(kind, a, b)) {
            self.sput(pc, dst, value)?;
            let any = self.lanes_left(pc, [dst, src0, src1], value);
            self.scc(any);
            return Ok(());
        }
        let top = |b: &mut Builder, bits: Handle<E>| {
            let by = b.u32(31);
            let sign = b.bin(Bo::ShiftRight, bits, by);
            b.ne0(sign)
        };
        let (value, scc) = match name {
            "s_add_u32" => {
                let sum = self.b.bin(Bo::Add, a, b);
                (sum, Some(self.b.bin(Bo::Less, sum, a)))
            }
            "s_sub_u32" => {
                let difference = self.b.bin(Bo::Subtract, a, b);
                (difference, Some(self.b.bin(Bo::Greater, b, a)))
            }
            "s_add_i32" => {
                let sum = self.b.bin(Bo::Add, a, b);
                let (x, y) = (
                    self.b.bin(Bo::ExclusiveOr, a, sum),
                    self.b.bin(Bo::ExclusiveOr, b, sum),
                );
                let both = self.b.bin(Bo::And, x, y);
                (sum, Some(top(&mut self.b, both)))
            }
            "s_sub_i32" => {
                let difference = self.b.bin(Bo::Subtract, a, b);
                let (x, y) = (
                    self.b.bin(Bo::ExclusiveOr, a, b),
                    self.b.bin(Bo::ExclusiveOr, a, difference),
                );
                let both = self.b.bin(Bo::And, x, y);
                (difference, Some(top(&mut self.b, both)))
            }
            "s_addc_u32" => {
                let carry = self.get(pc, Reg::Scc);
                let partial = self.b.bin(Bo::Add, a, b);
                let sum = self.b.bin(Bo::Add, partial, carry);
                let (first, second) = (
                    self.b.bin(Bo::Less, partial, a),
                    self.b.bin(Bo::Less, sum, partial),
                );
                (sum, Some(self.b.bin(Bo::LogicalOr, first, second)))
            }
            "s_subb_u32" => {
                let borrow = self.get(pc, Reg::Scc);
                let partial = self.b.bin(Bo::Subtract, a, b);
                let difference = self.b.bin(Bo::Subtract, partial, borrow);
                let (first, second) = (
                    self.b.bin(Bo::Greater, b, a),
                    self.b.bin(Bo::Greater, borrow, partial),
                );
                (difference, Some(self.b.bin(Bo::LogicalOr, first, second)))
            }
            "s_min_i32" | "s_max_i32" | "s_min_u32" | "s_max_u32" => {
                let rel = if name.contains("min") { "lt" } else { "gt" };
                let chosen = (self.b.icmp(rel, name.ends_with("i32"), a, b))
                    .ok_or_else(|| refused(pc, inst))?;
                (self.b.select(chosen, a, b), Some(chosen))
            }
            "s_cselect_b32" => {
                let set = self.scc_set(pc);
                (self.b.select(set, a, b), None)
            }
            "s_lshl_b32" | "s_lshr_b32" | "s_ashr_i32" => {
                let value = match name {
                    "s_lshl_b32" => self.b.shift(Bo::ShiftLeft, false, a, b),
                    "s_lshr_b32" => self.b.shift(Bo::ShiftRight, false, a, b),
                    _ => self.b.shift(Bo::ShiftRight, true, a, b),
                };
                (value, Some(self.b.ne0(value)))
            }
            "s_bfm_b32" => {
                let low = self.b.u32(31);
                let width = self.b.bin(Bo::And, a, low);
                let mask = self.b.low_bits(width);
                (self.b.shift(Bo::ShiftLeft, false, mask, b), None)
            }
            "s_mul_i32" => (self.b.bin(Bo::Multiply, a, b), None),
            "s_mul_hi_u32" => (self.b.mul_hi(false, a, b), None),
            "s_mul_hi_i32" => (self.b.mul_hi(true, a, b), None),
            "s_bfe_u32" | "s_bfe_i32" => {
                // The second source holds the offset in its low five bits and the width in bits 22:16.
                let (sixteen, low7) = (self.b.u32(16), self.b.u32(0x7F));
                let width = self.b.bin(Bo::ShiftRight, b, sixteen);
                let width = self.b.bin(Bo::And, width, low7);
                let mask = self.b.low_bits(width);
                let shifted = self.b.shift(Bo::ShiftRight, false, a, b);
                let mut value = self.b.bin(Bo::And, shifted, mask);
                if name == "s_bfe_i32" {
                    // Sign-extended from the field's top bit; a width of 32 or more leaves it as it is.
                    let (limit, zero) = (self.b.u32(32), self.b.u32(0));
                    let spare = self.b.bin(Bo::Subtract, limit, width);
                    let narrow = self.b.bin(Bo::Less, width, limit);
                    let spare = self.b.select(narrow, spare, zero);
                    let up = self.b.shift(Bo::ShiftLeft, false, value, spare);
                    value = self.b.shift(Bo::ShiftRight, true, up, spare);
                }
                (value, Some(self.b.ne0(value)))
            }
            "s_absdiff_i32" => {
                let difference = self.b.bin(Bo::Subtract, a, b);
                let signed = self.b.sint(difference);
                let magnitude = self.b.math(Mf::Abs, &[signed]);
                let value = self.b.bits(magnitude);
                (value, Some(self.b.ne0(value)))
            }
            "s_lshl1_add_u32" | "s_lshl2_add_u32" | "s_lshl3_add_u32" | "s_lshl4_add_u32" => {
                let by = self.b.u32(u32::from(name.as_bytes()[6] - b'0'));
                let shifted = self.b.bin(Bo::ShiftLeft, a, by);
                let sum = self.b.bin(Bo::Add, shifted, b);
                (sum, Some(self.b.bin(Bo::Less, sum, b)))
            }
            _ => return Err(refused(pc, inst)),
        };
        self.sput(pc, dst, value)?;
        if let Some(scc) = scc {
            self.scc(scc);
        }
        Ok(())
    }

    pub(super) fn sopk(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        dst: Operand,
        imm: i16,
        imm32: Option<u32>,
    ) -> Done {
        let signed = self.b.u32(i32::from(imm) as u32);
        match name {
            // A wait for the stores or loads still under way, which here are done as they are met.
            _ if name.starts_with("s_waitcnt_") => {}
            "s_movk_i32" => self.sput(pc, dst, signed)?,
            "s_cmovk_i32" => {
                let (set, old) = (self.scc_set(pc), self.sv(pc, dst)?);
                let value = self.b.select(set, signed, old);
                self.sput(pc, dst, value)?;
            }
            "s_addk_i32" => {
                let a = self.sv(pc, dst)?;
                let sum = self.b.bin(Bo::Add, a, signed);
                let (x, y) = (
                    self.b.bin(Bo::ExclusiveOr, a, sum),
                    self.b.bin(Bo::ExclusiveOr, signed, sum),
                );
                let both = self.b.bin(Bo::And, x, y);
                let by = self.b.u32(31);
                let sign = self.b.bin(Bo::ShiftRight, both, by);
                let overflow = self.b.ne0(sign);
                self.sput(pc, dst, sum)?;
                self.scc(overflow);
            }
            "s_mulk_i32" => {
                let a = self.sv(pc, dst)?;
                let value = self.b.bin(Bo::Multiply, a, signed);
                self.sput(pc, dst, value)?;
            }
            "s_setreg_b32" | "s_setreg_imm32_b32" => {
                // The immediate names a register, a first bit and a width. Only the float mode is
                // written here, and only its single-precision rounding changes what this module computes.
                let word = imm as u16;
                let (id, first, width) = (
                    word & 0x3F,
                    u32::from(word >> 6 & 0x1F),
                    u32::from(word >> 11) + 1,
                );
                // Register 25 turns on the order pixels at one place are shaded in. Where the
                // program stores nothing another primitive's pixel reads, the order changes
                // nothing; elsewhere running it in none is counted.
                if id == 25 {
                    if !self.io.leftovers.ordered {
                        return Err(NotTranslated::Pipeline(ORDERED));
                    }
                    if self.io.leftovers.stores {
                        self.note(UNORDERED);
                    }
                    return Ok(());
                }
                let rounding = first < 2;
                let nearest = match imm32 {
                    Some(value) => {
                        value & (((1u64 << width.min(2 - first.min(2))) - 1) as u32) == 0
                    }
                    None => false,
                };
                // Registers 20 and 21 are the scratch memory's base, which only scratch instructions read.
                let scratch = matches!(id, 20 | 21);
                if !scratch && (id != 1 || (rounding && !nearest) || width + first > 32) {
                    return Err(form(pc, inst, "a mode other than round-to-nearest"));
                }
                // Bits 2 and 3 round 16-bit results: to the nearest, or toward zero, which
                // each narrowing after this reads as the program runs.
                let halves = match (id, imm32, self.blk.half_mode) {
                    (1, Some(value), Some(global)) if first <= 2 && first + width >= 4 => {
                        let toward_zero = match (value >> (2 - first)) & 3 {
                            0 => false,
                            3 => true,
                            _ => {
                                return Err(form(
                                    pc,
                                    inst,
                                    "16-bit results rounded toward an infinity",
                                ))
                            }
                        };
                        let value = self.b.emit(E::Literal(Literal::Bool(toward_zero)));
                        let pointer = self.global(global);
                        self.b.push(Statement::Store { pointer, value });
                        true
                    }
                    _ => first >= 4 || first + width <= 2,
                };
                // The four rounding bits are all this module computes by.
                if !scratch && !(halves && id == 1 && first + width <= 4) {
                    self.note("a float mode write that is not modelled");
                }
            }
            _ => {
                let Some(rest) = name.strip_prefix("s_cmpk_") else {
                    return Err(refused(pc, inst));
                };
                let (rel, kind) = rest.split_once('_').unwrap_or((rest, ""));
                let a = self.sv(pc, dst)?;
                let b = match kind {
                    "i32" => signed,
                    _ => self.b.u32(u32::from(imm as u16)),
                };
                let condition =
                    (self.b.icmp(rel, kind == "i32", a, b)).ok_or_else(|| refused(pc, inst))?;
                self.scc(condition);
            }
        }
        Ok(())
    }

    pub(super) fn sopc(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        src0: Operand,
        src1: Operand,
    ) -> Done {
        let condition = match name {
            "s_cmp_eq_u64" | "s_cmp_lg_u64" => {
                let (a, b) = (self.sv64(pc, src0)?, self.sv64(pc, src1)?);
                let (low, high) = (
                    self.b.bin(Bo::Equal, a[0], b[0]),
                    self.b.bin(Bo::Equal, a[1], b[1]),
                );
                let equal = self.b.bin(Bo::LogicalAnd, low, high);
                match name {
                    "s_cmp_eq_u64" => equal,
                    _ => self.b.lnot(equal),
                }
            }
            "s_bitcmp0_b32" | "s_bitcmp1_b32" => {
                let (a, b) = (self.sv(pc, src0)?, self.sv(pc, src1)?);
                let shifted = self.b.shift(Bo::ShiftRight, false, a, b);
                let one = self.b.u32(1);
                let bit = self.b.bin(Bo::And, shifted, one);
                let set = self.b.ne0(bit);
                match name {
                    "s_bitcmp1_b32" => set,
                    _ => self.b.lnot(set),
                }
            }
            _ => {
                let Some(rest) = name.strip_prefix("s_cmp_") else {
                    return Err(refused(pc, inst));
                };
                let (rel, kind) = rest.split_once('_').unwrap_or((rest, ""));
                let (a, b) = (self.sv(pc, src0)?, self.sv(pc, src1)?);
                (self.b.icmp(rel, kind == "i32", a, b)).ok_or_else(|| refused(pc, inst))?
            }
        };
        self.scc(condition);
        Ok(())
    }

    pub(super) fn smem(&mut self, pc: u32, inst: &Inst, name: &str, op: SmemOp) -> Done {
        let SmemOp {
            base,
            data,
            offset,
            soffset,
        } = op;
        let (Some(words), Some(to)) = (sym::load_words(name), sym::register(data)) else {
            return Err(refused(pc, inst));
        };
        if name.starts_with("s_load_dword") {
            let held = self.blk.state.get(usize::from(base));
            // With the structures a program walks as memory, a pointer the code computed is
            // an address inside them: it adds a node's place to a structure's address.
            // ponytail: a table's pointer `sym` lost track of would be read so too; it calls
            // one it lost on some paths `Mixed`, which is refused below as it always was.
            let arena = self.wave.trace.on && matches!(held, Some(Sym::Unknown));
            if arena || matches!(held, Some(Sym::Code)) {
                // A pointer the code made from its own address reads the program's words.
                let mut bytes = self.get(pc, Reg::S(base));
                let fixed = self.b.u32(offset & !3);
                bytes = self.b.bin(Bo::Add, bytes, fixed);
                if soffset != Operand::Null {
                    let by = self.sv(pc, soffset)?;
                    bytes = self.b.bin(Bo::Add, bytes, by);
                }
                let mut values = Vec::with_capacity(usize::from(words));
                for k in 0..words {
                    let step = self.b.u32(4 * u32::from(k));
                    let at = self.b.bin(Bo::Add, bytes, step);
                    values.push(match arena {
                        true => self.arena_word(at),
                        false => self.code_word(at),
                    });
                }
                for (k, value) in (0..words).zip(values) {
                    self.put(Reg::S(to + k), value);
                }
                return Ok(());
            }
            // A table read computes nothing here: `sym` carries which words the registers hold.
            let Some(at) = sym::loaded_at(&self.blk.state, base, offset, soffset, pc) else {
                return Err(NotTranslated::Descriptor {
                    pc,
                    what: "a table through a pointer or at an offset the program computed",
                });
            };
            // Beside each register goes its word's place in the table, in dwords, which a
            // binding array is indexed by and a word read as a number is found by.
            let mut first = self.b.u32((offset & !3) / 4);
            if at.index.is_some() {
                let by = self.sv(pc, soffset)?;
                let two = self.b.u32(2);
                let moved = self.b.bin(Bo::ShiftRight, by, two);
                first = self.b.bin(Bo::Add, first, moved);
            }
            for k in 0..words {
                let step = self.b.u32(u32::from(k));
                let place = self.b.bin(Bo::Add, first, step);
                self.put(Reg::Place(to + k), place);
                self.blk.defined.insert(Reg::S(to + k));
            }
            if self.blk.eager {
                for k in 0..words {
                    // A word past the entries a table is bound with stays unread.
                    if let Ok(value) = self.table_word(pc, to + k, &at.plus(4 * u32::from(k))) {
                        self.put(Reg::S(to + k), value);
                    }
                }
            }
            return Ok(());
        }
        let dynamic = match soffset {
            Operand::Null => None,
            _ => {
                let by = self.sv(pc, soffset)?;
                let mask = self.b.u32(!3);
                Some(self.b.bin(Bo::And, by, mask))
            }
        };
        let Some(at) = sym::descriptor(&self.blk.state, base, 4) else {
            // Memory the code describes itself is read as the dwords it is.
            return self.memory_words(pc, base, offset & !3, dynamic, (words, to));
        };
        if let Some(slot) = self.entry(pc, base, &at, SLOT_DWORDS) {
            return self.table_rows(&at, slot, offset & !3, dynamic, (words, to));
        }
        let last = (offset & !3) / 4 + u32::from(words) - 1;
        let rows = match dynamic {
            Some(_) => DYNAMIC_ROWS,
            None => last / 4 + 1,
        };
        let global = match self.res.buffers.get_mut(&at) {
            Some((global, held)) => {
                *held = (*held).max(rows);
                *global
            }
            None => {
                let inner = self.rows(1);
                let global = self.bound(
                    format!("cb{}", self.res.buffers.len()),
                    inner,
                    naga::AddressSpace::Uniform,
                    ResourceKind::ConstantBuffer { rows: 1 },
                    Some(at.clone()),
                );
                self.res.buffers.insert(at, (global, rows));
                global
            }
        };
        for k in 0..u32::from(words) {
            let word = (offset & !3) / 4 + k;
            let pointer = self.global(global);
            let cell = match dynamic {
                None => {
                    let row = self.b.index(pointer, word / 4);
                    self.b.index(row, word % 4)
                }
                Some(by) => {
                    let (two, three, fixed) = (self.b.u32(2), self.b.u32(3), self.b.u32(word));
                    let moved = self.b.bin(Bo::ShiftRight, by, two);
                    let index = self.b.bin(Bo::Add, moved, fixed);
                    let (row, column) = (
                        self.b.bin(Bo::ShiftRight, index, two),
                        self.b.bin(Bo::And, index, three),
                    );
                    let row = self.b.emit(E::Access {
                        base: pointer,
                        index: row,
                    });
                    self.b.emit(E::Access {
                        base: row,
                        index: column,
                    })
                }
            };
            let value = self.b.load(cell);
            self.put(Reg::S(to + k as u8), value);
        }
        Ok(())
    }

    /// A constant buffer read through a descriptor at a place a run computed: one block of the
    /// table's binding array, as long as a block read at a computed offset.
    fn table_rows(
        &mut self,
        at: &Loc,
        slot: Handle<E>,
        offset: u32,
        dynamic: Option<Handle<E>>,
        (words, to): (u8, u8),
    ) -> Done {
        let key = whole(at);
        let global = match self.res.blocks.get(&key) {
            Some(&global) => global,
            // The table's blocks lie one after another in one buffer of dwords, as its buffers
            // do: an array of blocks indexed by a computed place is nothing Direct3D's writer takes.
            None => {
                let base = self.ty(TypeInner::Scalar(Scalar::U32));
                let inner = TypeInner::Array {
                    base,
                    size: naga::ArraySize::Dynamic,
                    stride: 4,
                };
                let space = naga::AddressSpace::Storage {
                    access: naga::StorageAccess::LOAD,
                };
                let global = self.bound(
                    format!("cbs{}", self.res.blocks.len()),
                    inner,
                    space,
                    ResourceKind::ConstantBuffer { rows: DYNAMIC_ROWS },
                    Some(key.clone()),
                );
                if let Some(resource) = self.res.resources.last_mut() {
                    resource.count = Some(TABLE_SLOTS);
                }
                self.res.blocks.insert(key, global);
                global
            }
        };
        for k in 0..u32::from(words) {
            let mut index = self.b.u32(offset / 4 + k);
            if let Some(by) = dynamic {
                let two = self.b.u32(2);
                let moved = self.b.bin(Bo::ShiftRight, by, two);
                index = self.b.bin(Bo::Add, index, moved);
            }
            let value = self.buffer_word(global, Some(slot), index);
            self.put(Reg::S(to + k as u8), value);
        }
        Ok(())
    }

    /// The dword of the program's own code at a byte address counted from its first word: one of
    /// the words after its last instruction, kept as a private array.
    pub(super) fn code_word(&mut self, bytes: Handle<E>) -> Handle<E> {
        let global = match self.blk.code {
            Some(global) => global,
            None => {
                let program = self.program;
                let words = (program.words.get(self.blk.data_start as usize..)).unwrap_or_default();
                // An array holds one element at least.
                let count = (words.len() as u32).max(1);
                let base = self.ty(TypeInner::Scalar(Scalar::U32));
                let ty = self.ty(TypeInner::Array {
                    base,
                    size: naga::ArraySize::Constant(
                        NonZeroU32::new(count).unwrap_or(NonZeroU32::MIN),
                    ),
                    stride: 4,
                });
                let mut components = Vec::with_capacity(count as usize);
                for &word in words.iter().chain(words.is_empty().then_some(&0)) {
                    components.push(
                        (self.module.global_expressions)
                            .append(E::Literal(Literal::U32(word)), Span::UNDEFINED),
                    );
                }
                let init = (self.module.global_expressions)
                    .append(E::Compose { ty, components }, Span::UNDEFINED);
                let variable = naga::GlobalVariable {
                    name: Some("code_data".to_owned()),
                    space: naga::AddressSpace::Private,
                    binding: None,
                    ty,
                    init: Some(init),
                    memory_decorations: naga::MemoryDecorations::empty(),
                };
                let global = (self.module.global_variables).append(variable, Span::UNDEFINED);
                self.blk.code = Some(global);
                global
            }
        };
        let (two, first) = (self.b.u32(2), self.b.u32(self.blk.data_start));
        let word = self.b.bin(Bo::ShiftRight, bytes, two);
        let index = self.b.bin(Bo::Subtract, word, first);
        let pointer = self.global(global);
        let cell = self.b.emit(E::Access {
            base: pointer,
            index,
        });
        self.b.load(cell)
    }
}

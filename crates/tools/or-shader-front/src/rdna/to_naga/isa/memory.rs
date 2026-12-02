//! Flat and workgroup shared-memory instruction lowering (FLAT, DS).

use std::num::NonZeroU32;

use naga::{BinaryOperator as Bo, Expression as E, Handle, Scalar, Span, TypeInner};

use super::super::{buffers, form, refused, trace, Cx, Done, Inst, Operand};
use crate::rdna::sym::{self, Sym};

/// The atomic update a shared-memory mnemonic makes, and whether it gives back what the dword held.
pub(in super::super) fn shared_update(name: &str) -> Option<(&'static str, bool)> {
    let rest = name.strip_prefix("ds_")?;
    let fun = match rest.replace("_rtn", "").as_str() {
        "add_u32" => "add",
        "sub_u32" => "sub",
        "and_b32" => "and",
        "or_b32" => "or",
        "xor_b32" => "xor",
        "min_u32" => "umin",
        "max_u32" => "umax",
        "min_i32" => "smin",
        "max_i32" => "smax",
        "wrxchg_b32" => "swap",
        "cmpst_b32" => "cmpswap",
        _ => return None,
    };
    Some((fun, rest.contains("_rtn_")))
}

impl Cx<'_> {
    /// `global_load_dword*` in a program that takes its own address: words of the program
    /// itself, or of the arena where the structures a program walks are memory.
    // ponytail: without the arena an address from anywhere but the code reads past the array,
    // which no program of the build was seen to do; a pointer in user data needs its own buffer.
    pub(super) fn flat(&mut self, pc: u32, inst: &Inst, name: &str) -> Done {
        let Inst::Flat {
            addr,
            saddr,
            dst,
            offset,
            ..
        } = inst
        else {
            return Err(refused(pc, inst));
        };
        // A byte or a 16-bit word is cut from the dword it lies in.
        let part = match name {
            "global_load_ubyte" => Some((8, false)),
            "global_load_sbyte" => Some((8, true)),
            "global_load_ushort" => Some((16, false)),
            "global_load_sshort" => Some((16, true)),
            _ => None,
        };
        let count = match name {
            "global_load_dword" => 1u8,
            "global_load_dwordx2" => 2,
            "global_load_dwordx3" => 3,
            "global_load_dwordx4" => 4,
            _ if part.is_some() => 1,
            _ => return Err(refused(pc, inst)),
        };
        // With the structures a program walks as memory, an address that is not of the
        // code's own words is one inside them.
        // ponytail: an address of the code that `sym` lost between two blocks would be read
        // there too; the build's programs add the code's address in the block that loads.
        let own = self.blk.state.moved(*addr) == Some(&Sym::Code)
            || sym::register(*saddr)
                .is_some_and(|r| self.blk.state.get(usize::from(r)) == Some(&Sym::Code));
        let arena = self.wave.trace.on && !own;
        if !self.blk.reads_code && !arena {
            return Err(form(pc, inst, "an address that is not the code's own"));
        }
        let word = |cx: &mut Self, bytes| match arena {
            true => cx.arena_word(bytes),
            false => cx.code_word(bytes),
        };
        let mut bytes = self.vreg(pc, *addr)?;
        if *saddr != Operand::Null {
            let by = self.sv(pc, *saddr)?;
            bytes = self.b.bin(Bo::Add, bytes, by);
        }
        let fixed = self.b.u32(i32::from(*offset) as u32);
        bytes = self.b.bin(Bo::Add, bytes, fixed);
        if let Some((bits, signed)) = part {
            let word = word(self, bytes);
            let (three, eight) = (self.b.u32(3), self.b.u32(8));
            let within = self.b.bin(Bo::And, bytes, three);
            let by = self.b.bin(Bo::Multiply, within, eight);
            let moved = self.b.bin(Bo::ShiftRight, word, by);
            let value = self.field(moved, 0, bits, signed);
            self.vput(*dst, value);
            return Ok(());
        }
        let mut values = Vec::with_capacity(usize::from(count));
        for k in 0..count {
            let step = self.b.u32(4 * u32::from(k));
            let at = self.b.bin(Bo::Add, bytes, step);
            values.push(word(self, at));
        }
        for (k, value) in (0..count).zip(values) {
            self.vput(dst.wrapping_add(k), value);
        }
        Ok(())
    }

    /// The dwords a compute group's threads share.
    fn shared_words(&mut self, launch: crate::rdna::Launch) -> Handle<naga::GlobalVariable> {
        if let Some(global) = self.io.shared {
            return global;
        }
        let base = self.ty(TypeInner::Scalar(Scalar::U32));
        let dwords = NonZeroU32::new(launch.shared_dwords).unwrap_or(NonZeroU32::MIN);
        let ty = self.ty(TypeInner::Array {
            base,
            size: naga::ArraySize::Constant(dwords),
            stride: 4,
        });
        let variable = naga::GlobalVariable {
            name: Some("shared".to_owned()),
            space: naga::AddressSpace::WorkGroup,
            binding: None,
            ty,
            init: None,
            memory_decorations: naga::MemoryDecorations::empty(),
        };
        let global = (self.module.global_variables).append(variable, Span::UNDEFINED);
        self.io.shared = Some(global);
        global
    }

    /// The memory a compute group's threads share: dwords read and written at a byte address,
    /// one or two an instruction, the two-address forms a dword or 64 dwords apart a step.
    pub(super) fn shared_memory(&mut self, pc: u32, inst: &Inst, name: &str) -> Done {
        let Inst::Ds {
            addr,
            data0,
            data1,
            dst,
            offset0,
            offset1,
            gds,
            ..
        } = inst
        else {
            return Err(refused(pc, inst));
        };
        let Some(launch) = self.io.launch else {
            // A thread stores where data it loaded says, and after the barrier another reads
            // where its own number says: a thread run alone finds what it reads only once
            // every thread of its group has run to the barrier.
            if self.io.mesh.is_some() {
                return self.mesh_memory(pc, inst, name);
            }
            return Err(refused(pc, inst));
        };
        if *gds {
            return Err(form(pc, inst, "the memory every group shares"));
        }
        if self.wave.trace.unordered(name) && !self.wave.exact {
            return Err(form(pc, inst, trace::NOT_THE_STACK));
        }
        if self.wave.exact && name != "ds_bpermute_b32" {
            self.memory_order(name);
        }
        let op = DsOp {
            addr: *addr,
            data0: *data0,
            data1: *data1,
            dst: *dst,
            offset0: *offset0,
            offset1: *offset1,
            launch,
        };
        // Each lane takes the value of the lane its address numbers, four bytes a lane.
        if name == "ds_bpermute_b32" {
            let (bytes, value) = (self.vreg(pc, op.addr)?, self.vreg(pc, op.data0)?);
            let (by, two) = (self.b.u32(op.whole()), self.b.u32(2));
            let bytes = self.b.bin(Bo::Add, bytes, by);
            let lane = self.b.bin(Bo::ShiftRight, bytes, two);
            let value = self.gather(value, lane);
            self.vput(op.dst, value);
            return Ok(());
        }
        if let Some((fun, returns)) = shared_update(name) {
            return self.shared_atomic_op(pc, inst, op, fun, returns);
        }
        if let Some((write, bits, half)) = shared_subword_kind(name) {
            return self.shared_subword_op(pc, op, write, bits, half);
        }
        self.shared_dword_op(pc, inst, name, op)
    }

    /// Atomic read-modify-write on a dword in workgroup shared memory.
    fn shared_atomic_op(
        &mut self,
        pc: u32,
        inst: &Inst,
        op: DsOp,
        fun: &str,
        returns: bool,
    ) -> Done {
        let global = self.shared_words(op.launch);
        let (base, by, two) = (
            self.vreg(pc, op.addr)?,
            self.b.u32(op.whole()),
            self.b.u32(2),
        );
        let bytes = self.b.bin(Bo::Add, base, by);
        let index = self.b.bin(Bo::ShiftRight, bytes, two);
        // A compare-and-store looks for its first datum and stores its second.
        let (value, compare) = match fun {
            "cmpswap" => (self.vreg(pc, op.data1)?, Some(self.vreg(pc, op.data0)?)),
            _ => (self.vreg(pc, op.data0)?, None),
        };
        let signed = match fun {
            "smin" => Some(false),
            "smax" => Some(true),
            _ => None,
        };
        let fun = buffers::atomic_function(fun, compare);
        if fun.is_none() && signed.is_none() {
            return Err(refused(pc, inst));
        }
        self.io.shared_atomic = true;
        let dst = op.dst;
        self.when_active(|cx| {
            let pointer = cx.global(global);
            let cell = cx.b.emit(E::Access {
                base: pointer,
                index,
            });
            let old = match (fun, signed) {
                (Some(fun), _) => cx.atomic(cell, fun, value),
                (None, greatest) => cx.atomic_signed(cell, greatest == Some(true), value),
            };
            if returns {
                cx.vput(dst, old);
            }
            Ok(())
        })
    }

    /// Byte or 16-bit read/write in workgroup shared memory.
    ///
    /// A store clears the part and sets it in two atomic updates, so a thread that stores
    /// the dword's other part at once loses nothing. The `d16` forms read into one half of
    /// the register and keep the other, and store from its high half.
    fn shared_subword_op(
        &mut self,
        pc: u32,
        op: DsOp,
        write: bool,
        bits: u32,
        half: Option<bool>,
    ) -> Done {
        let global = self.shared_words(op.launch);
        let (base, by) = (self.vreg(pc, op.addr)?, self.b.u32(op.whole()));
        let bytes = self.b.bin(Bo::Add, base, by);
        let (two, three, eight) = (self.b.u32(2), self.b.u32(3), self.b.u32(8));
        let index = self.b.bin(Bo::ShiftRight, bytes, two);
        let within = self.b.bin(Bo::And, bytes, three);
        let shift = self.b.bin(Bo::Multiply, within, eight);
        let ones = self.b.u32((1 << bits) - 1);
        if !write {
            let pointer = self.global(global);
            let cell = self.b.emit(E::Access {
                base: pointer,
                index,
            });
            let word = self.b.load(cell);
            let moved = self.b.bin(Bo::ShiftRight, word, shift);
            let mut value = self.b.bin(Bo::And, moved, ones);
            if let Some(high) = half {
                let (old, sixteen) = (self.vreg(pc, op.dst)?, self.b.u32(16));
                let kept = self.b.u32(if high { 0xFFFF } else { 0xFFFF_0000 });
                let kept = self.b.bin(Bo::And, old, kept);
                if high {
                    value = self.b.bin(Bo::ShiftLeft, value, sixteen);
                }
                value = self.b.bin(Bo::InclusiveOr, kept, value);
            }
            self.vput(op.dst, value);
            return Ok(());
        }
        let mut data = self.vreg(pc, op.data0)?;
        if half == Some(true) {
            let sixteen = self.b.u32(16);
            data = self.b.bin(Bo::ShiftRight, data, sixteen);
        }
        let kept = self.b.bin(Bo::And, data, ones);
        let (set, mask) = (
            self.b.bin(Bo::ShiftLeft, kept, shift),
            self.b.bin(Bo::ShiftLeft, ones, shift),
        );
        let hole = self.b.not(mask);
        self.io.shared_atomic = true;
        self.when_active(|cx| {
            let pointer = cx.global(global);
            let cell = cx.b.emit(E::Access {
                base: pointer,
                index,
            });
            cx.atomic(cell, naga::AtomicFunction::And, hole);
            cx.atomic(cell, naga::AtomicFunction::InclusiveOr, set);
            Ok(())
        })
    }

    /// Whole-dword single and two-address reads/writes in workgroup shared memory.
    fn shared_dword_op(&mut self, pc: u32, inst: &Inst, name: &str, op: DsOp) -> Done {
        let (write, unit) = match name {
            "ds_read_b32" => (false, None),
            "ds_write_b32" => (true, None),
            "ds_read2_b32" => (false, Some(4)),
            "ds_write2_b32" => (true, Some(4)),
            "ds_read2st64_b32" => (false, Some(256)),
            "ds_write2st64_b32" => (true, Some(256)),
            _ => return Err(refused(pc, inst)),
        };
        let offsets = match unit {
            None => vec![op.whole()],
            Some(unit) => vec![u32::from(op.offset0) * unit, u32::from(op.offset1) * unit],
        };
        let global = self.shared_words(op.launch);
        let base = self.vreg(pc, op.addr)?;
        let mut cells = Vec::with_capacity(2);
        for offset in offsets {
            let (by, two) = (self.b.u32(offset), self.b.u32(2));
            let bytes = self.b.bin(Bo::Add, base, by);
            let index = self.b.bin(Bo::ShiftRight, bytes, two);
            let pointer = self.global(global);
            cells.push(self.b.emit(E::Access {
                base: pointer,
                index,
            }));
        }
        if write {
            let mut stores = Vec::with_capacity(2);
            for (cell, data) in cells.into_iter().zip([op.data0, op.data1]) {
                stores.push((cell, self.vreg(pc, data)?));
            }
            self.guarded(stores);
            return Ok(());
        }
        // Both are read before either register is written: the address may be one of them.
        let loaded: Vec<_> = cells.into_iter().map(|cell| self.b.load(cell)).collect();
        for (k, value) in loaded.into_iter().enumerate() {
            self.vput(op.dst.wrapping_add(k as u8), value);
        }
        Ok(())
    }
}

/// Decoded operands and launch context for a workgroup DS shared-memory operation.
#[derive(Clone, Copy)]
struct DsOp {
    addr: u8,
    data0: u8,
    data1: u8,
    dst: u8,
    offset0: u8,
    offset1: u8,
    launch: crate::rdna::Launch,
}

impl DsOp {
    fn whole(self) -> u32 {
        u32::from(self.offset0) | (u32::from(self.offset1) << 8)
    }
}

/// Sub-word shared-memory operation kind: `(write, bit_width, d16_high_half)`.
fn shared_subword_kind(name: &str) -> Option<(bool, u32, Option<bool>)> {
    let (plain, half) = match name.split_once("_d16") {
        Some((plain, "")) => (plain, Some(false)),
        Some((plain, "_hi")) => (plain, Some(true)),
        _ => (name, None),
    };
    let (write, bits) = match plain {
        "ds_read_u8" => (false, 8),
        "ds_read_u16" => (false, 16),
        "ds_write_b8" => (true, 8),
        "ds_write_b16" => (true, 16),
        _ => return None,
    };
    Some((write, bits, half))
}

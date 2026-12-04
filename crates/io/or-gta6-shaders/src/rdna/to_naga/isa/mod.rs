//! Instruction dispatcher and per-family lowering submodules.

mod image;
pub(super) mod memory;
mod scalar;
mod vector;

use scalar::SmemOp;
use vector::{FmaMixOp, Vop2Op, Vop3Op};

use super::{refused, Cx, Done, Inst};

impl Cx<'_> {
    pub(super) fn inst(&mut self, pc: u32, inst: &Inst) -> Done {
        let name = inst.name();
        match inst {
            Inst::Sopp { .. } => self.sopp(pc, inst, name),
            Inst::Sop1 { dst, src, .. } => {
                let made = self.makes_mask(name, &[*src]);
                let done = self.sop1(pc, inst, name, *dst, *src);
                self.keep_mask(*dst, made, done)
            }
            Inst::Sop2 {
                dst, src0, src1, ..
            } => {
                let made = self.makes_mask(name, &[*src0, *src1]);
                let done = self.sop2(pc, inst, name, *dst, *src0, *src1);
                self.keep_mask(*dst, made, done)
            }
            Inst::Sopk {
                dst, imm, imm32, ..
            } => self.sopk(pc, inst, name, *dst, *imm, *imm32),
            Inst::Sopc { src0, src1, .. } => self.sopc(pc, inst, name, *src0, *src1),
            Inst::Smem {
                base,
                data,
                offset,
                soffset,
                ..
            } => self.smem(
                pc,
                inst,
                name,
                SmemOp {
                    base: *base,
                    data: *data,
                    offset: *offset,
                    soffset: *soffset,
                },
            ),
            Inst::Vop1 {
                dst, src, extra, ..
            } => self.vop1(pc, inst, name, *dst, *src, *extra),
            Inst::Vop2 {
                dst,
                src0,
                src1,
                extra,
                ..
            } => self.vop2(
                pc,
                inst,
                name,
                Vop2Op {
                    dst: *dst,
                    src0: *src0,
                    src1: *src1,
                    extra: *extra,
                },
            ),
            Inst::Vopc {
                src0, src1, extra, ..
            } => self.vopc(pc, inst, name, *src0, *src1, *extra),
            Inst::Vop3 { dst, srcs, .. }
                if name.starts_with("v_interp_p") && name.ends_with("_f16") =>
            {
                self.interp_half(pc, inst, name, *dst, srcs[0])
            }
            Inst::Vop3 {
                op,
                dst,
                srcs,
                abs,
                neg,
                opsel,
                clamp,
                omod,
            } => self.vop3(
                pc,
                inst,
                name,
                Vop3Op {
                    dst: *dst,
                    srcs: *srcs,
                    abs: *abs,
                    neg: *neg,
                    opsel: *opsel,
                    clamp: *clamp,
                    omod: *omod,
                    count: usize::from(op.sources()),
                },
            ),
            Inst::Vop3p {
                dst,
                srcs,
                opsel_lo,
                opsel_hi,
                neg_lo,
                neg_hi,
                clamp,
                ..
            } if matches!(
                name,
                "v_fma_mix_f32" | "v_fma_mixlo_f16" | "v_fma_mixhi_f16"
            ) =>
            {
                self.fma_mix(
                    pc,
                    name,
                    FmaMixOp {
                        dst: *dst,
                        srcs: *srcs,
                        half_high: *opsel_lo,
                        halved: *opsel_hi,
                        neg: *neg_lo,
                        abs: *neg_hi,
                        clamp: *clamp,
                    },
                )
            }
            Inst::Vop3p {
                dst,
                srcs,
                opsel_lo,
                opsel_hi,
                ..
            } if matches!(name, "v_pk_lshlrev_b16" | "v_pk_lshrrev_b16") => {
                self.pk_shift_b16(pc, name, *dst, *srcs, [*opsel_lo, *opsel_hi])
            }
            Inst::Vop3p {
                dst,
                srcs,
                opsel_lo,
                opsel_hi,
                neg_lo,
                neg_hi,
                clamp,
                ..
            } if name.starts_with("v_pk_") && name.ends_with("_f16") => self.pk_half(
                pc,
                inst,
                *dst,
                *srcs,
                [(*opsel_lo, *neg_lo), (*opsel_hi, *neg_hi)],
                *clamp,
            ),
            Inst::Vintrp {
                dst, attr, chan, ..
            } => self.vintrp(pc, inst, name, *dst, *attr, *chan),
            Inst::Exp {
                target,
                en,
                srcs,
                compr,
                ..
            } => self.exp(pc, inst, *target, *en, *srcs, *compr),
            Inst::Ds {
                addr,
                dst,
                offset0,
                offset1,
                ..
            } if name == "ds_swizzle_b32" => {
                // The 16-bit pattern's top bit says it permutes each quad's four lanes, two bits a lane.
                if offset1 & 0x80 == 0 {
                    let pattern = u32::from(*offset0) | (u32::from(*offset1) << 8);
                    return self.swizzle_bits(pc, inst, *dst, *addr, pattern);
                }
                let quad = [0, 2, 4, 6].map(|low| offset0 >> low & 3);
                self.permute(pc, inst, *dst, *addr, quad)
            }
            Inst::Ds { .. } if self.io.pair.is_some() => self.pair_memory(pc, inst, name),
            Inst::Ds { .. } => self.shared_memory(pc, inst, name),
            Inst::Mimg { .. } => self.image(pc, inst, name),
            Inst::Mubuf { .. } => self.mubuf(pc, inst, name),
            Inst::Mtbuf { .. } => self.mtbuf(pc, inst, name),
            Inst::Flat { .. } => self.flat(pc, inst, name),
            _ => Err(refused(pc, inst)),
        }
    }
}

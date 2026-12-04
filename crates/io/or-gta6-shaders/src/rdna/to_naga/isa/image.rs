//! Image, sampler, and texture instruction lowering (MIMG).

use naga::{
    BinaryOperator as Bo, DerivativeAxis, DerivativeControl, Expression as E, Handle, ImageClass,
    ImageDimension, Literal, MathFunction as Mf, SampleLevel, Scalar, ScalarKind, Statement,
    TypeInner, UnaryOperator as Uo, VectorSize,
};

use super::super::halves::Rounding;
use super::super::{
    form, refused, size_of, vector, whole, Builder, Chosen, Cursor, Cx, Done, Inst, NotTranslated,
    Reg, ResourceKind, Value, LOADED_AS_FLOATS, SAMPLER_DWORDS, SLOT_DWORDS, TEXEL_SWAP,
};
use crate::rdna::sym::{self, Loc, Sym};

type CubeFace = (Handle<E>, Handle<E>, Handle<E>);
type SampleCoords = (Vec<Handle<E>>, Option<CubeFace>);

impl Cx<'_> {
    /// A sampler's global, by the table word its descriptor starts at or by the constant words the code wrote.
    fn sampler(
        &mut self,
        at: Option<Loc>,
        words: Option<[u32; 4]>,
        comparison: bool,
    ) -> Handle<naga::GlobalVariable> {
        let key = (at, words, comparison);
        if let Some(&global) = self.res.samplers.get(&key) {
            return global;
        }
        let name = format!("samp{}", self.res.samplers.len());
        let (inner, kind) = (
            TypeInner::Sampler { comparison },
            ResourceKind::Sampler { comparison },
        );
        let global = match &key.0 {
            Some(table) if sym::computed(table) => {
                self.bound_table(name, inner, naga::AddressSpace::Handle, kind, table.clone())
            }
            _ => self.bound(name, inner, naga::AddressSpace::Handle, kind, key.0.clone()),
        };
        if let Some(resource) = self.res.resources.last_mut() {
            resource.words = words;
        }
        self.res.samplers.insert(key, global);
        global
    }

    /// The samplers the four descriptor registers from `samp` may name, each as an expression
    /// with the condition a run takes it on: none for the first, which is taken when no other is.
    fn sampler_of(
        &mut self,
        pc: u32,
        samp: u8,
        compared: bool,
    ) -> Result<Vec<Chosen>, NotTranslated> {
        let found = (
            sym::descriptor(&self.blk.state, samp, 4),
            sym::literals(&self.blk.state, samp),
        );
        let (global, slot) = match found {
            (Some(at), _) => {
                let slot = self.entry(pc, samp, &at, SAMPLER_DWORDS);
                let at = if slot.is_some() { whole(&at) } else { at };
                (self.sampler(Some(at), None, compared), slot)
            }
            // The code wrote one of a few samplers, by the path it came: each is bound, and
            // the registers' words say which this run reads through.
            (None, Some(choices)) => {
                let mut samplers = Vec::with_capacity(choices.len());
                for (nth, words) in choices.iter().enumerate() {
                    let global = self.sampler(None, Some(*words), compared);
                    let mut when = None;
                    for k in (0..4u8).filter(|_| nth > 0) {
                        if choices
                            .iter()
                            .all(|other| other[usize::from(k)] == words[usize::from(k)])
                        {
                            continue;
                        }
                        let (held, word) = (
                            self.get(pc, Reg::S(samp + k)),
                            self.b.u32(words[usize::from(k)]),
                        );
                        let same = self.b.bin(Bo::Equal, held, word);
                        when = Some(match when {
                            Some(so_far) => self.b.bin(Bo::LogicalAnd, so_far, same),
                            None => same,
                        });
                    }
                    samplers.push((self.global(global), when));
                }
                return Ok(samplers);
            }
            (None, None) => {
                return Err(NotTranslated::Descriptor {
                    pc,
                    what: "a sampler whose descriptor it did not load from a table",
                })
            }
        };
        let mut sampler = self.global(global);
        if let Some(index) = slot {
            sampler = self.b.emit(E::Access {
                base: sampler,
                index,
            });
        }
        Ok(vec![(sampler, None)])
    }

    /// The register of an image instruction's `i`th address operand: listed one by one, or the `i`th from the first.
    pub(in super::super) fn address(
        &mut self,
        pc: u32,
        inst: &Inst,
        addrs: &[u8],
        i: usize,
    ) -> Value {
        let register = match addrs {
            [first] => u8::try_from(usize::from(*first) + i).ok(),
            listed => listed.get(i).copied(),
        };
        let register = register.ok_or_else(|| form(pc, inst, "an address past its registers"))?;
        self.vreg(pc, register)
    }

    /// The next address operand that fills a register whatever the address width: a bias, a
    /// reference, a gradient.
    fn whole_operand(&mut self, pc: u32, inst: &Inst, addrs: &[u8], at: &mut Cursor) -> Value {
        if at.high {
            (at.next, at.high) = (at.next + 1, false);
        }
        let bits = self.address(pc, inst, addrs, at.next)?;
        at.next += 1;
        Ok(bits)
    }

    /// The next coordinate, slice or level: a register, or with 16-bit addresses one half of one,
    /// the low half first.
    fn packed_operand(
        &mut self,
        pc: u32,
        inst: &Inst,
        addrs: &[u8],
        at: &mut Cursor,
    ) -> Result<(Handle<E>, Option<bool>), NotTranslated> {
        if !at.packed {
            return Ok((self.whole_operand(pc, inst, addrs, at)?, None));
        }
        let bits = self.address(pc, inst, addrs, at.next)?;
        let high = at.high;
        (at.next, at.high) = match high {
            true => (at.next + 1, false),
            false => (at.next, true),
        };
        Ok((bits, Some(high)))
    }

    /// The next coordinate as a float.
    fn float_operand(&mut self, pc: u32, inst: &Inst, addrs: &[u8], at: &mut Cursor) -> Value {
        Ok(match self.packed_operand(pc, inst, addrs, at)? {
            (bits, None) => self.b.float(bits),
            (bits, Some(high)) => self.half(bits, high),
        })
    }

    /// The next coordinate as a signed integer; a 16-bit one is not sign-extended.
    fn int_operand(&mut self, pc: u32, inst: &Inst, addrs: &[u8], at: &mut Cursor) -> Value {
        let bits = match self.packed_operand(pc, inst, addrs, at)? {
            (bits, None) => bits,
            (bits, Some(high)) => self.field(bits, 16 * u32::from(high), 16, false),
        };
        Ok(self.b.sint(bits))
    }

    /// A sample's texel offset: the constant its first address register was given, six signed
    /// bits an axis in its low three bytes.
    fn texel_offset(
        &mut self,
        pc: u32,
        inst: &Inst,
        addrs: &[u8],
        at: &mut Cursor,
        (coords, cube): (usize, bool),
    ) -> Value {
        let register = match addrs {
            [first] => u8::try_from(usize::from(*first) + at.next).ok(),
            listed => listed.get(at.next).copied(),
        };
        at.next += 1;
        let held = register.and_then(|n| self.blk.state.moved(n).cloned());
        let Some(Sym::Const(word)) = held.filter(|_| !cube) else {
            return Err(form(
                pc,
                inst,
                "a texel offset the program computes, or one into a cube",
            ));
        };
        let mut parts = Vec::with_capacity(coords);
        for axis in 0..coords as u32 {
            let six = (word >> (8 * axis)) & 0x3F;
            let signed = ((six << 26) as i32) >> 26;
            parts.push(self.b.emit(E::Literal(Literal::I32(signed))));
        }
        Ok(match parts.as_slice() {
            [only] => *only,
            _ => {
                let ty = vector(&mut self.module, size_of(coords), Scalar::I32);
                self.b.emit(E::Compose {
                    ty,
                    components: parts,
                })
            }
        })
    }

    /// The four texels a gather at `level` reads of a two-dimensional image, as the bits of
    /// their `component`: those around the coordinate, in a gather's order.
    // ponytail: the edges are clamped whatever the sampler's addressing; a wrapping gather at a
    // stated level needs the sampler's words read at run time.
    fn gathered_texels(
        &mut self,
        image: Handle<E>,
        coordinate: Handle<E>,
        array_index: Option<Handle<E>>,
        (level, offset): (Handle<E>, Option<Handle<E>>),
        component: u32,
    ) -> Vec<Handle<E>> {
        self.note("a gather at a stated level read as its four texels, the edges clamped");
        let levels = self.b.emit(E::ImageQuery {
            image,
            query: naga::ImageQuery::NumLevels,
        });
        let (one, zero) = (self.b.u32(1), self.b.emit(E::Literal(Literal::I32(0))));
        let last = self.b.bin(Bo::Subtract, levels, one);
        let last = self.b.sint(last);
        let nearest = self.b.math(Mf::Round, &[level]);
        let level = self.b.convert(nearest, ScalarKind::Sint);
        let level = self.b.math(Mf::Clamp, &[level, zero, last]);
        let size = self.b.emit(E::ImageQuery {
            image,
            query: naga::ImageQuery::Size { level: Some(level) },
        });
        let (extent, half) = (self.b.convert(size, ScalarKind::Float), self.b.f32(0.5));
        let place = self.b.bin(Bo::Multiply, coordinate, extent);
        let ivec2 = vector(&mut self.module, VectorSize::Bi, Scalar::I32);
        let fvec2 = vector(&mut self.module, VectorSize::Bi, Scalar::F32);
        let halves = self.b.emit(E::Compose {
            ty: fvec2,
            components: vec![half, half],
        });
        let corner = self.b.bin(Bo::Subtract, place, halves);
        let corner = self.b.math(Mf::Floor, &[corner]);
        let corner = self.b.convert(corner, ScalarKind::Sint);
        let size = self.b.convert(size, ScalarKind::Sint);
        let (ones, zeros) = (
            self.b.emit(E::Literal(Literal::I32(1))),
            self.b.emit(E::Compose {
                ty: ivec2,
                components: vec![zero, zero],
            }),
        );
        let ones = self.b.emit(E::Compose {
            ty: ivec2,
            components: vec![ones, ones],
        });
        let furthest = self.b.bin(Bo::Subtract, size, ones);
        let mut parts = Vec::with_capacity(4);
        for (x, y) in [(0, 1), (1, 1), (1, 0), (0, 0)] {
            let (x, y) = (
                self.b.emit(E::Literal(Literal::I32(x))),
                self.b.emit(E::Literal(Literal::I32(y))),
            );
            let step = self.b.emit(E::Compose {
                ty: ivec2,
                components: vec![x, y],
            });
            let mut texel = self.b.bin(Bo::Add, corner, step);
            if let Some(offset) = offset {
                texel = self.b.bin(Bo::Add, texel, offset);
            }
            let texel = self.b.math(Mf::Clamp, &[texel, zeros, furthest]);
            let read = self.b.emit(E::ImageLoad {
                image,
                coordinate: texel,
                array_index,
                sample: None,
                level: Some(level),
            });
            let part = self.b.index(read, component);
            parts.push(self.b.bits(part));
        }
        parts
    }

    /// The image the eight descriptor registers from `rsrc` name, as an expression.
    /// The kind the binder states of the texture whose descriptor is in `rsrc`, by its
    /// place: the whole table's where a run computes the entry.
    fn stated_kind(&self, rsrc: u8) -> Option<ScalarKind> {
        let at = sym::descriptor(&self.blk.state, rsrc, 8)?;
        let at = if sym::computed(&at) { whole(&at) } else { at };
        self.res.kinds.get(&at).copied()
    }

    fn image_of(
        &mut self,
        pc: u32,
        inst: &Inst,
        (rsrc, dim, compared, texel): (u8, u8, bool, ScalarKind),
    ) -> Value {
        let (dimension, arrayed) = match dim {
            0 => (ImageDimension::D1, false),
            1 => (ImageDimension::D2, false),
            2 => (ImageDimension::D3, false),
            3 => (ImageDimension::Cube, false),
            5 => (ImageDimension::D2, true),
            _ => return Err(form(pc, inst, "that image dimension")),
        };
        let Some(at) = sym::descriptor(&self.blk.state, rsrc, 8) else {
            return Err(NotTranslated::Descriptor {
                pc,
                what: "an image whose descriptor it did not load from a table",
            });
        };
        if self.res.told.contains_key(&at) {
            return Err(form(
                pc,
                inst,
                "an image the program also stores to, sampled or measured",
            ));
        }
        // A place a run computed picks one entry of the whole table, bound as an array of this kind of image.
        let slot = self.entry(pc, rsrc, &at, SLOT_DWORDS);
        let at = if slot.is_some() { whole(&at) } else { at };
        let texture = match self.res.textures.get(&(at.clone(), dim, compared, texel)) {
            Some(&global) => global,
            None => {
                let class = match compared {
                    true => ImageClass::Depth { multi: false },
                    false => ImageClass::Sampled {
                        kind: texel,
                        multi: false,
                    },
                };
                let name = format!("tex{}", self.res.textures.len());
                let inner = TypeInner::Image {
                    dim: dimension,
                    arrayed,
                    class,
                };
                let kind = ResourceKind::Texture { dim, compared };
                let space = naga::AddressSpace::Handle;
                let global = match slot {
                    Some(_) => self.bound_table(name, inner, space, kind, at.clone()),
                    None => self.bound(name, inner, space, kind, Some(at.clone())),
                };
                self.res.textures.insert((at, dim, compared, texel), global);
                global
            }
        };
        let mut image = self.global(texture);
        if let Some(index) = slot {
            image = self.b.emit(E::Access { base: image, index });
        }
        Ok(image)
    }

    /// A direction from the face of a cube and the two coordinates on it the hardware samples by.
    fn cube_direction(&mut self, s: Handle<E>, t: Handle<E>, face: Handle<E>) -> Handle<E> {
        let (two, one) = (self.b.f32(2.0), self.b.f32(1.0));
        let mut across = [s, t];
        for coordinate in &mut across {
            let doubled = self.b.bin(Bo::Multiply, *coordinate, two);
            *coordinate = self.b.bin(Bo::Subtract, doubled, one);
        }
        let [u, v] = across;
        let (nu, nv, none) = (
            self.b.un(Uo::Negate, u),
            self.b.un(Uo::Negate, v),
            self.b.f32(-1.0),
        );
        let nearest = self.b.math(Mf::Round, &[face]);
        let face = self.b.convert(nearest, ScalarKind::Uint);
        let mut is = Vec::with_capacity(6);
        for number in 0..6 {
            let number = self.b.u32(number);
            is.push(self.b.bin(Bo::Equal, face, number));
        }
        // By face: (1, -v, -u), (-1, -v, u), (u, 1, v), (u, -1, -v), (u, -v, 1), (-u, -v, -1).
        let mut x = self.b.select(is[5], nu, u);
        x = self.b.select(is[1], none, x);
        x = self.b.select(is[0], one, x);
        let mut y = self.b.select(is[3], none, nv);
        y = self.b.select(is[2], one, y);
        let mut z = self.b.select(is[4], one, none);
        z = self.b.select(is[3], nv, z);
        z = self.b.select(is[2], v, z);
        z = self.b.select(is[1], u, z);
        z = self.b.select(is[0], nu, z);
        let ty = vector(&mut self.module, VectorSize::Tri, Scalar::F32);
        self.b.emit(E::Compose {
            ty,
            components: vec![x, y, z],
        })
    }

    /// Writes an image instruction's results: a register a component, or with 16-bit data a
    /// register a pair of them as halves, the first in the low half.
    fn put_texel(
        &mut self,
        pc: u32,
        inst: &Inst,
        (data, d16, floats): (u8, bool, bool),
        parts: &[Handle<E>],
    ) -> Done {
        if !d16 {
            for (k, &part) in parts.iter().enumerate() {
                self.vput(data.wrapping_add(k as u8), part);
            }
            return Ok(());
        }
        if !floats {
            return Err(form(pc, inst, "16-bit data that is no float"));
        }
        for k in 0..parts.len().div_ceil(2) {
            let low = parts[2 * k];
            let high = match parts.get(2 * k + 1) {
                Some(&bits) => bits,
                None => self.b.u32(0),
            };
            let packed = self.pack_halves(low, high, Rounding::Nearest);
            self.vput(data.wrapping_add(k as u8), packed);
        }
        Ok(())
    }

    /// The level of detail a sample at these coordinates takes, from their derivatives, and the same kept inside the image's levels.
    // ponytail: the isotropic level of the two axes' longer step; the sampler's own bias and clamps are not applied.
    fn level_of_detail(
        &mut self,
        image: Handle<E>,
        coordinate: Handle<E>,
    ) -> (Handle<E>, Handle<E>) {
        let size = self.b.emit(E::ImageQuery {
            image,
            query: naga::ImageQuery::Size { level: None },
        });
        let size = self.b.convert(size, ScalarKind::Float);
        let texels = self.b.bin(Bo::Multiply, coordinate, size);
        let mut longest = self.b.f32(0.0);
        for axis in [DerivativeAxis::X, DerivativeAxis::Y] {
            let step = self.b.emit(E::Derivative {
                axis,
                ctrl: DerivativeControl::Coarse,
                expr: texels,
            });
            let squared = self.b.math(Mf::Dot, &[step, step]);
            longest = self.b.math(Mf::Max, &[longest, squared]);
        }
        let (half, zero, one) = (self.b.f32(0.5), self.b.f32(0.0), self.b.u32(1));
        let log = self.b.math(Mf::Log2, &[longest]);
        let level = self.b.bin(Bo::Multiply, log, half);
        let levels = self.b.emit(E::ImageQuery {
            image,
            query: naga::ImageQuery::NumLevels,
        });
        let last = self.b.bin(Bo::Subtract, levels, one);
        let last = self.b.convert(last, ScalarKind::Float);
        let kept = self.b.math(Mf::Clamp, &[level, zero, last]);
        self.note("a level of detail computed from the coordinates' derivatives");
        (kept, level)
    }

    /// `image_get_resinfo`: the size of a level, the depth or the layers, and the levels.
    fn image_size(&mut self, dim: u8, image: Handle<E>, level: Handle<E>) -> [Handle<E>; 4] {
        let size = self.b.emit(E::ImageQuery {
            image,
            query: naga::ImageQuery::Size { level: Some(level) },
        });
        let one = self.b.u32(1);
        let width = match dim {
            0 | 4 => size,
            _ => self.b.index(size, 0),
        };
        let height = match dim {
            0 | 4 => one,
            _ => self.b.index(size, 1),
        };
        let depth = match dim {
            2 => self.b.index(size, 2),
            4 | 5 => self.b.emit(E::ImageQuery {
                image,
                query: naga::ImageQuery::NumLayers,
            }),
            _ => one,
        };
        let levels = self.b.emit(E::ImageQuery {
            image,
            query: naga::ImageQuery::NumLevels,
        });
        [width, height, depth, levels]
    }

    /// The texture the eight descriptor registers from `rsrc` name, bound to be stored to, and
    /// its format; `atomic` is the format an update in one step states of it.
    pub(in super::super) fn stored_image(
        &mut self,
        pc: u32,
        inst: &Inst,
        (rsrc, dim): (u8, u8),
        atomic: Option<naga::StorageFormat>,
    ) -> Result<(Handle<E>, naga::StorageFormat, bool), NotTranslated> {
        use naga::StorageAccess as Access;
        let (dimension, arrayed) = match dim {
            0 => (ImageDimension::D1, false),
            1 => (ImageDimension::D2, false),
            2 => (ImageDimension::D3, false),
            5 => (ImageDimension::D2, true),
            _ => return Err(form(pc, inst, "that image dimension")),
        };
        let Some(at) = sym::descriptor(&self.blk.state, rsrc, 8) else {
            return Err(NotTranslated::Descriptor {
                pc,
                what: "an image whose descriptor it did not load from a table",
            });
        };
        let slot = self.entry(pc, rsrc, &at, SLOT_DWORDS);
        let at = if slot.is_some() { whole(&at) } else { at };
        // An update anywhere in the program states the format every use of the image has.
        let atomic = atomic.or_else(|| self.res.told.get(&at).copied().flatten());
        let (global, format) = match self.res.targets.get(&(at.clone(), dim)) {
            Some(&(global, format, updated)) => {
                if atomic.is_some_and(|stated| updated && stated != format) {
                    return Err(form(pc, inst, "an image updated as two formats"));
                }
                if let (false, Some(_), None) = (updated, atomic, slot) {
                    self.res.restated.insert(at.clone(), atomic);
                }
                (global, format)
            }
            None => {
                let format = (atomic.or_else(|| self.res.formats.get(&at).copied()))
                    .unwrap_or(naga::StorageFormat::Rgba16Float);
                let access = match (atomic.is_some(), self.res.told.contains_key(&at)) {
                    (true, _) => Access::ATOMIC | Access::LOAD | Access::STORE,
                    (false, true) => Access::LOAD | Access::STORE,
                    (false, false) => Access::STORE,
                };
                let inner = TypeInner::Image {
                    dim: dimension,
                    arrayed,
                    class: ImageClass::Storage { format, access },
                };
                let kind = ResourceKind::StorageTexture { dim, format };
                let name = format!("target{}", self.res.targets.len());
                let space = naga::AddressSpace::Handle;
                let global = match slot {
                    Some(_) => self.bound_table(name, inner, space, kind, at.clone()),
                    None => self.bound(name, inner, space, kind, Some(at.clone())),
                };
                if let Some(resource) = self.res.resources.last_mut() {
                    resource.written = true;
                }
                (self.res.targets).insert((at.clone(), dim), (global, format, atomic.is_some()));
                (global, format)
            }
        };
        if slot.is_none() {
            self.res.images_stored.insert(at, atomic);
        }
        let mut image = self.global(global);
        if let Some(index) = slot {
            image = self.b.emit(E::Access { base: image, index });
        }
        Ok((image, format, atomic.is_some()))
    }

    /// A texel's integer coordinates and its slice, from an image instruction's address registers.
    pub(in super::super) fn texel_place(
        &mut self,
        pc: u32,
        inst: &Inst,
        addrs: &[u8],
        (dim, a16): (u8, bool),
    ) -> Result<(Handle<E>, Option<Handle<E>>), NotTranslated> {
        let (coords, arrayed) = match dim {
            0 => (1usize, false),
            1 => (2, false),
            2 => (3, false),
            5 => (2, true),
            _ => return Err(form(pc, inst, "that image dimension")),
        };
        let mut at = Cursor {
            next: 0,
            high: false,
            packed: a16,
        };
        let mut parts = Vec::with_capacity(coords);
        for _ in 0..coords {
            parts.push(self.int_operand(pc, inst, addrs, &mut at)?);
        }
        let array_index = match arrayed {
            true => Some(self.int_operand(pc, inst, addrs, &mut at)?),
            false => None,
        };
        let coordinate = match (parts.len(), parts.first().copied()) {
            (1, Some(only)) => only,
            _ => {
                let ty = vector(&mut self.module, size_of(coords), Scalar::I32);
                self.b.emit(E::Compose {
                    ty,
                    components: parts,
                })
            }
        };
        Ok((coordinate, array_index))
    }

    /// `image_load` of an image the program also stores to, through its stored binding.
    fn load_stored(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        atomic: Option<naga::StorageFormat>,
    ) -> Done {
        let Inst::Mimg {
            addrs,
            data,
            rsrc,
            dmask,
            dim,
            a16,
            d16,
            ..
        } = inst
        else {
            return Err(refused(pc, inst));
        };
        if name != "image_load" {
            return Err(form(pc, inst, "a level of an image the program stores to"));
        }
        let (image, format, _) = self.stored_image(pc, inst, (*rsrc, *dim), atomic)?;
        let scalar = Scalar::from(format);
        let (coordinate, array_index) = self.texel_place(pc, inst, addrs, (*dim, *a16))?;
        let texel = self.b.emit(E::ImageLoad {
            image,
            coordinate,
            array_index,
            sample: None,
            level: None,
        });
        if scalar.width != 4 {
            // A 64-bit texel fills two registers, its low dword first.
            let (wide, by) = (self.b.index(texel, 0), self.b.u32(32));
            let high = self.b.bin(Bo::ShiftRight, wide, by);
            let mut parts = Vec::with_capacity(2);
            for (c, half) in [wide, high].into_iter().enumerate() {
                if (dmask >> c) & 1 != 0 {
                    parts.push(self.b.emit(E::As {
                        expr: half,
                        kind: ScalarKind::Uint,
                        convert: Some(4),
                    }));
                }
            }
            return self.put_texel(pc, inst, (*data, *d16, false), &parts);
        }
        let mut parts = Vec::with_capacity(4);
        for c in (0..4).filter(|c| (dmask >> c) & 1 != 0) {
            let part = self.b.index(texel, c);
            parts.push(match scalar.kind {
                ScalarKind::Uint => part,
                _ => self.b.bits(part),
            });
        }
        let floats = scalar.kind == ScalarKind::Float;
        self.put_texel(pc, inst, (*data, *d16, floats), &parts)
    }

    /// `image_store` and `image_atomic_*`: a texel written, or updated in one step, in an
    /// active lane.
    // ponytail: an update leaves its data register as it was; the hardware leaves the texel's
    // old value there, which no program read was seen to use.
    fn image_write(&mut self, pc: u32, inst: &Inst, name: &str) -> Done {
        use naga::{AtomicFunction as F, StorageFormat as Format};
        let Inst::Mimg {
            addrs,
            data,
            rsrc,
            dmask,
            dim,
            a16,
            d16,
            ..
        } = inst
        else {
            return Err(refused(pc, inst));
        };
        if *d16 {
            return Err(form(pc, inst, "16-bit data stored to an image"));
        }
        if name == "image_atomic_cmpswap" {
            return self.texel_swap(pc, inst);
        }
        // An update names a dword of unsigned or signed data, or with two registers a 64-bit one.
        let update = match (name.strip_prefix("image_atomic_"), *dmask) {
            (None, 0xF) => None,
            (None, _) => return Err(form(pc, inst, "a store of some components")),
            (Some(fun @ ("smin" | "smax")), 1) => Some((fun, Format::R32Sint)),
            (Some(fun), 1) => Some((fun, Format::R32Uint)),
            (Some(fun), 3) => Some((fun, Format::R64Uint)),
            (Some(_), _) => return Err(form(pc, inst, "an update of that many components")),
        };
        let stated = update.map(|(_, format)| format);
        let (image, format, updated) = self.stored_image(pc, inst, (*rsrc, *dim), stated)?;
        let (coordinate, array_index) = self.texel_place(pc, inst, addrs, (*dim, *a16))?;
        // A whole store to an image the program also updates: no update stores, so the texel
        // is cleared and then set, each in one step.
        if let (None, true) = (update, updated) {
            if Scalar::from(format).width != 4 {
                return Err(form(
                    pc,
                    inst,
                    "a store to a 64-bit image updated in one step",
                ));
            }
            let bits = self.vreg(pc, *data)?;
            let (zero, value) = match format {
                Format::R32Sint => (self.b.emit(E::Literal(Literal::I32(0))), self.b.sint(bits)),
                _ => (self.b.u32(0), bits),
            };
            return self.when_active(|cx| {
                for (fun, value) in [(F::And, zero), (F::InclusiveOr, value)] {
                    cx.b.push(Statement::ImageAtomic {
                        image,
                        coordinate,
                        array_index,
                        fun,
                        value,
                    });
                }
                Ok(())
            });
        }
        let statement = match update {
            None => {
                let scalar = Scalar::from(format);
                let mut components = Vec::with_capacity(4);
                for k in 0..4u8 {
                    let bits = self.vreg(pc, data.wrapping_add(k))?;
                    components.push(match scalar.kind {
                        ScalarKind::Float => self.b.float(bits),
                        ScalarKind::Sint => self.b.sint(bits),
                        _ => bits,
                    });
                }
                let ty = vector(&mut self.module, VectorSize::Quad, scalar);
                let value = self.b.emit(E::Compose { ty, components });
                Statement::ImageStore {
                    image,
                    coordinate,
                    array_index,
                    value,
                }
            }
            Some((fun, format)) => {
                let fun = match fun {
                    "add" => F::Add,
                    "and" => F::And,
                    "or" => F::InclusiveOr,
                    "xor" => F::ExclusiveOr,
                    "umin" | "smin" => F::Min,
                    "umax" | "smax" => F::Max,
                    // A compare-and-swap loop builds the new texel from the old one, which no
                    // update naga takes reproduces, and a texel's update gives nothing back.
                    "cmpswap" => return Err(form(pc, inst, TEXEL_SWAP)),
                    // naga's validator takes a sum, a mask, a least and a greatest value.
                    _ => {
                        return Err(form(
                            pc,
                            inst,
                            "an update of a texel that a module has no statement for",
                        ))
                    }
                };
                let low = self.vreg(pc, *data)?;
                let value = match format {
                    Format::R64Uint => {
                        if !matches!(fun, F::Min | F::Max) {
                            return Err(form(pc, inst, "an update no 64-bit atomic texture makes"));
                        }
                        let high = self.vreg(pc, data.wrapping_add(1))?;
                        let wide = |b: &mut Builder, expr| {
                            b.emit(E::As {
                                expr,
                                kind: ScalarKind::Uint,
                                convert: Some(8),
                            })
                        };
                        let (low, high) = (wide(&mut self.b, low), wide(&mut self.b, high));
                        let by = self.b.u32(32);
                        let raised = self.b.bin(Bo::ShiftLeft, high, by);
                        self.b.bin(Bo::InclusiveOr, low, raised)
                    }
                    Format::R32Sint => self.b.sint(low),
                    _ => low,
                };
                Statement::ImageAtomic {
                    image,
                    coordinate,
                    array_index,
                    fun,
                    value,
                }
            }
        };
        self.when_active(|cx| {
            cx.b.push(statement);
            Ok(())
        })
    }

    pub(super) fn image(&mut self, pc: u32, inst: &Inst, name: &str) -> Done {
        let Inst::Mimg {
            addrs,
            data,
            rsrc,
            samp,
            dmask,
            dim,
            a16,
            d16,
            ..
        } = inst
        else {
            return Err(refused(pc, inst));
        };
        if name.starts_with("image_bvh") {
            return self.intersect(pc, inst, name);
        }
        let shape = image_dim_info(pc, inst, *dim)?;
        let mut at = Cursor {
            next: 0,
            high: false,
            packed: *a16,
        };
        let enabled: Vec<u32> = (0..4).filter(|c| (dmask >> c) & 1 != 0).collect();
        if name == "image_store" || name.starts_with("image_atomic_") {
            return self.image_write(pc, inst, name);
        }
        let op = MimgOp {
            addrs,
            data: *data,
            rsrc: *rsrc,
            samp: *samp,
            dim: *dim,
            a16: *a16,
            d16: *d16,
            shape,
            enabled: &enabled,
        };
        if matches!(name, "image_load" | "image_load_mip") {
            return self.image_load(pc, inst, name, op, &mut at);
        }
        if name == "image_get_resinfo" {
            return self.image_resinfo(pc, inst, op, &mut at);
        }
        self.image_sample(pc, inst, name, op, &mut at)
    }

    /// Texel load (`image_load` / `image_load_mip`).
    fn image_load(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        op: MimgOp<'_>,
        at: &mut Cursor,
    ) -> Done {
        if op.shape.cube {
            return Err(form(pc, inst, "a cube read by its texels"));
        }
        // An image the program also stores to is read through the binding it is stored through.
        let stored = (sym::descriptor(&self.blk.state, op.rsrc, 8))
            .and_then(|at| self.res.told.get(&at).copied());
        if let Some(atomic) = stored {
            return self.load_stored(pc, inst, name, atomic);
        }
        let kind = self.stated_kind(op.rsrc);
        let image = self.image_of(
            pc,
            inst,
            (op.rsrc, op.dim, false, kind.unwrap_or(ScalarKind::Float)),
        )?;
        // Integer coordinates, the slice of an array after them, then the level where the mnemonic takes one.
        let mut parts = Vec::with_capacity(op.shape.coords);
        for _ in 0..op.shape.coords {
            parts.push(self.int_operand(pc, inst, op.addrs, at)?);
        }
        let array_index = match op.shape.arrayed {
            true => Some(self.int_operand(pc, inst, op.addrs, at)?),
            false => None,
        };
        let level = match name {
            "image_load_mip" => self.int_operand(pc, inst, op.addrs, at)?,
            _ => self.b.emit(E::Literal(Literal::I32(0))),
        };
        let first = parts.first().copied();
        let coordinate = match (parts.len(), first) {
            (1, Some(only)) => only,
            _ => {
                let ty = vector(&mut self.module, size_of(op.shape.coords), Scalar::I32);
                self.b.emit(E::Compose {
                    ty,
                    components: parts,
                })
            }
        };
        // The hardware loads what the texture's format holds, floats or integers, which
        // only the texture bound states: the binder's word, or floats and a count.
        // A single texture the program samples somewhere is counted at the end, if at all.
        match sym::descriptor(&self.blk.state, op.rsrc, 8).filter(|at| !sym::computed(at)) {
            _ if kind.is_some() => {}
            Some(at) => self.res.loads_unstated.push(at),
            None => self.note(LOADED_AS_FLOATS),
        }
        let texel = self.b.emit(E::ImageLoad {
            image,
            coordinate,
            array_index,
            sample: None,
            level: Some(level),
        });
        let mut parts = Vec::with_capacity(4);
        let floats = matches!(kind, None | Some(ScalarKind::Float));
        for &c in op.enabled {
            let part = self.b.index(texel, c);
            parts.push(match kind {
                Some(ScalarKind::Uint) => part,
                _ => self.b.bits(part),
            });
        }
        self.put_texel(pc, inst, (op.data, op.d16, floats), &parts)
    }

    /// Texture dimension query (`image_get_resinfo`).
    fn image_resinfo(&mut self, pc: u32, inst: &Inst, op: MimgOp<'_>, at: &mut Cursor) -> Done {
        let kind = self.stated_kind(op.rsrc);
        let image = self.image_of(
            pc,
            inst,
            (op.rsrc, op.dim, false, kind.unwrap_or(ScalarKind::Float)),
        )?;
        let level = self.int_operand(pc, inst, op.addrs, at)?;
        let sizes = self.image_size(op.dim, image, level);
        let parts: Vec<_> = op.enabled.iter().map(|&c| sizes[c as usize]).collect();
        self.put_texel(pc, inst, (op.data, op.d16, false), &parts)
    }

    /// Texture sampling, gather4, and LOD queries (`image_sample*`, `image_gather4*`, `image_get_lod`).
    fn image_sample(
        &mut self,
        pc: u32,
        inst: &Inst,
        name: &str,
        op: MimgOp<'_>,
        at: &mut Cursor,
    ) -> Done {
        let mode = parse_sample_mode(pc, inst, name, op, self.io.fragment)?;
        if mode.flat {
            self.note("an implicit level outside a pixel program read as the first level");
        }
        let image = self.image_of(
            pc,
            inst,
            (op.rsrc, op.dim, mode.compared, ScalarKind::Float),
        )?;
        if !mode.gather && !mode.lod {
            let single =
                sym::descriptor(&self.blk.state, op.rsrc, 8).filter(|at| !sym::computed(at));
            self.res.sampled.extend(single);
        }
        let samplers = match mode.texels {
            true => Vec::new(),
            false => self.sampler_of(pc, op.samp, mode.compared)?,
        };
        // The address operands come in this order: offset, bias, reference, gradients, coordinates, level.
        let offset = match mode.shifted {
            true => {
                Some(self.texel_offset(pc, inst, op.addrs, at, (op.shape.coords, op.shape.cube))?)
            }
            false => None,
        };
        let bias = match mode.level {
            "bias" => {
                let bits = self.whole_operand(pc, inst, op.addrs, at)?;
                Some(self.b.float(bits))
            }
            _ => None,
        };
        let depth_ref = match mode.compared {
            true => {
                let bits = self.whole_operand(pc, inst, op.addrs, at)?;
                Some(self.b.float(bits))
            }
            false => None,
        };
        let (mut vectors, on_face) =
            self.read_sample_coords(pc, inst, op, at, mode.level == "gradient")?;
        let coordinate = *vectors.last().unwrap_or(&image);
        if mode.lod {
            return self.finish_image_lod(pc, inst, op, image, coordinate);
        }
        let array_index = match op.shape.arrayed {
            true => {
                let slice = self.float_operand(pc, inst, op.addrs, at)?;
                let nearest = self.b.math(Mf::Round, &[slice]);
                Some(self.b.convert(nearest, ScalarKind::Sint))
            }
            false => None,
        };
        if mode.texels {
            let level = self.float_operand(pc, inst, op.addrs, at)?;
            let Some(&component) = op.enabled.first().filter(|_| op.enabled.len() == 1) else {
                return Err(form(pc, inst, "a gather of more than one component"));
            };
            let parts =
                self.gathered_texels(image, coordinate, array_index, (level, offset), component);
            return self.put_texel(pc, inst, (op.data, op.d16, true), &parts);
        }
        // A least level on a read by gradients: the gradients stretched until the level they
        // give is that one, and where they are nothing the level itself.
        let still = match mode.clamped {
            true => {
                let least = self.float_operand(pc, inst, op.addrs, at)?;
                Some(self.clamp_gradients(image, &mut vectors, least))
            }
            false => None,
        };
        // A cube's gradients are steps on its face: each is how far the direction moves by it.
        if let (true, Some((s, t, face))) = (mode.level == "gradient", on_face) {
            for step in vectors.iter_mut().take(2) {
                let (ds, dt) = (self.b.index(*step, 0), self.b.index(*step, 1));
                let (s, t) = (self.b.bin(Bo::Add, s, ds), self.b.bin(Bo::Add, t, dt));
                let moved = self.cube_direction(s, t, face);
                *step = self.b.bin(Bo::Subtract, moved, coordinate);
            }
        }
        let level = match mode.level {
            // The first level by its number: Direct3D reads a level named as the first only
            // where a sample compares, and a gather takes no other.
            "zero" if !mode.compared && !mode.gather => SampleLevel::Exact(self.b.f32(0.0)),
            "zero" => SampleLevel::Zero,
            "exact" => SampleLevel::Exact(self.float_operand(pc, inst, op.addrs, at)?),
            "bias" if mode.flat => SampleLevel::Exact(bias.unwrap_or(coordinate)),
            "bias" => SampleLevel::Bias(bias.unwrap_or(coordinate)),
            "gradient" => SampleLevel::Gradient {
                x: vectors[0],
                y: vectors[1],
            },
            _ if mode.flat && !mode.compared => SampleLevel::Exact(self.b.f32(0.0)),
            _ if mode.flat => SampleLevel::Zero,
            _ => SampleLevel::Auto,
        };
        // A gather reads the one component its mask names, of the four texels around the coordinate.
        let component = match (mode.gather, mode.compared, op.enabled) {
            (false, _, _) | (true, true, _) => None,
            (true, false, &[0]) => Some(naga::SwizzleComponent::X),
            (true, false, &[1]) => Some(naga::SwizzleComponent::Y),
            (true, false, &[2]) => Some(naga::SwizzleComponent::Z),
            (true, false, &[3]) => Some(naga::SwizzleComponent::W),
            (true, false, _) => return Err(form(pc, inst, "a gather of more than one component")),
        };
        let gathered = match (mode.gather, mode.compared) {
            (true, true) => Some(naga::SwizzleComponent::X),
            _ => component,
        };
        let request = SampleRequest {
            image,
            gathered,
            coordinate,
            array_index,
            offset,
            level,
            depth_ref,
            still,
        };
        let texel = self.sample_with_samplers(pc, inst, request, samplers)?;
        // The enabled components land in consecutive registers from `data`; a comparison gives
        // one, a gather the four texels.
        let mut parts = Vec::with_capacity(4);
        if mode.gather {
            for c in 0..4 {
                let part = self.b.index(texel, c);
                parts.push(self.b.bits(part));
            }
        } else {
            for &c in op.enabled {
                let part = match mode.compared {
                    true if c == 0 => texel,
                    true => self.b.f32(0.0),
                    false => self.b.index(texel, c),
                };
                parts.push(self.b.bits(part));
            }
        }
        self.put_texel(pc, inst, (op.data, op.d16, true), &parts)
    }

    /// Reads gradient (optional) and coordinate vectors for an image sample/gather/LOD instruction.
    fn read_sample_coords(
        &mut self,
        pc: u32,
        inst: &Inst,
        op: MimgOp<'_>,
        at: &mut Cursor,
        gradient: bool,
    ) -> Result<SampleCoords, NotTranslated> {
        let groups = if gradient { 3 } else { 1 };
        let mut vectors = Vec::with_capacity(groups);
        // Where a cube's coordinates lie on its face, and which face.
        let mut on_face = None;
        for group in 0..groups {
            // A cube's third address is its face, which its gradients have none of.
            let listed = match (op.shape.cube, group + 1 < groups) {
                (true, false) => 3,
                _ => op.shape.coords,
            };
            let mut parts = Vec::with_capacity(listed);
            for _ in 0..listed {
                parts.push(self.float_operand(pc, inst, op.addrs, at)?);
            }
            let listed_parts = (
                parts.first().copied(),
                parts.get(1).copied(),
                parts.get(2).copied(),
            );
            vectors.push(match listed_parts {
                (Some(only), None, _) => only,
                (Some(s), Some(t), Some(face)) if op.shape.cube => {
                    on_face = Some((s, t, face));
                    self.cube_direction(s, t, face)
                }
                _ => {
                    let ty = vector(&mut self.module, size_of(listed), Scalar::F32);
                    self.b.emit(E::Compose {
                        ty,
                        components: parts,
                    })
                }
            });
        }
        Ok((vectors, on_face))
    }

    /// Writes the result of `image_get_lod`.
    fn finish_image_lod(
        &mut self,
        pc: u32,
        inst: &Inst,
        op: MimgOp<'_>,
        image: Handle<E>,
        coordinate: Handle<E>,
    ) -> Done {
        if op.shape.coords != 2 {
            return Err(form(
                pc,
                inst,
                "the level of an image that is not two-dimensional",
            ));
        }
        let (kept, raw) = self.level_of_detail(image, coordinate);
        let mut parts = Vec::with_capacity(2);
        for &c in op.enabled {
            let part = match c {
                0 => kept,
                1 => raw,
                _ => self.b.f32(0.0),
            };
            parts.push(self.b.bits(part));
        }
        self.put_texel(pc, inst, (op.data, op.d16, true), &parts)
    }

    /// Stretches sample gradients to honour a minimum LOD clamp (`_cl`).
    fn clamp_gradients(
        &mut self,
        image: Handle<E>,
        vectors: &mut [Handle<E>],
        least: Handle<E>,
    ) -> (Handle<E>, Handle<E>) {
        let size = self.b.emit(E::ImageQuery {
            image,
            query: naga::ImageQuery::Size { level: None },
        });
        let size = self.b.convert(size, ScalarKind::Float);
        let mut longest = self.b.f32(0.0);
        for step in [vectors[0], vectors[1]] {
            let texels = self.b.bin(Bo::Multiply, step, size);
            let squared = self.b.math(Mf::Dot, &[texels, texels]);
            longest = self.b.math(Mf::Max, &[longest, squared]);
        }
        let (half, zero) = (self.b.f32(0.5), self.b.f32(0.0));
        let log = self.b.math(Mf::Log2, &[longest]);
        let given = self.b.bin(Bo::Multiply, log, half);
        let short = self.b.bin(Bo::Subtract, least, given);
        let short = self.b.math(Mf::Max, &[short, zero]);
        let stretch = self.b.math(Mf::Exp2, &[short]);
        for step in vectors.iter_mut().take(2) {
            *step = self.b.bin(Bo::Multiply, *step, stretch);
        }
        self.note("a least level on a read by gradients made by stretching the gradients");
        (self.b.bin(Bo::LessEqual, longest, zero), least)
    }

    /// Samples an image through each candidate sampler and selects the active one.
    fn sample_with_samplers(
        &mut self,
        pc: u32,
        inst: &Inst,
        req: SampleRequest,
        samplers: Vec<Chosen>,
    ) -> Value {
        // Read through each sampler the registers may name, and kept from the one they do.
        let mut texel = None;
        for (sampler, when) in samplers {
            let mut read = self.b.emit(E::ImageSample {
                image: req.image,
                sampler,
                gather: req.gathered,
                coordinate: req.coordinate,
                array_index: req.array_index,
                offset: req.offset,
                level: req.level,
                depth_ref: req.depth_ref,
                clamp_to_edge: false,
            });
            if let Some((flat, least)) = req.still {
                let at_least = self.b.emit(E::ImageSample {
                    image: req.image,
                    sampler,
                    gather: req.gathered,
                    coordinate: req.coordinate,
                    array_index: req.array_index,
                    offset: req.offset,
                    level: SampleLevel::Exact(least),
                    depth_ref: req.depth_ref,
                    clamp_to_edge: false,
                });
                read = self.b.select(flat, at_least, read);
            }
            texel = Some(match (texel, when) {
                (Some(other), Some(when)) => self.b.select(when, read, other),
                _ => read,
            });
        }
        texel.ok_or_else(|| refused(pc, inst))
    }
}

/// Decoded dimensionality properties of an MIMG instruction.
#[derive(Clone, Copy)]
struct ImageDim {
    coords: usize,
    arrayed: bool,
    cube: bool,
}

/// Decoded operands shared across MIMG image helpers.
#[derive(Clone, Copy)]
struct MimgOp<'a> {
    addrs: &'a [u8],
    data: u8,
    rsrc: u8,
    samp: u8,
    dim: u8,
    a16: bool,
    d16: bool,
    shape: ImageDim,
    enabled: &'a [u32],
}

/// Parsed flags for an `image_sample*`, `image_gather4*`, or `image_get_lod` instruction.
#[derive(Clone, Copy)]
struct SampleMode {
    gather: bool,
    lod: bool,
    shifted: bool,
    clamped: bool,
    compared: bool,
    level: &'static str,
    texels: bool,
    flat: bool,
}

/// Arguments to `ImageSample` across candidate samplers.
#[derive(Clone, Copy)]
struct SampleRequest {
    image: Handle<E>,
    gathered: Option<naga::SwizzleComponent>,
    coordinate: Handle<E>,
    array_index: Option<Handle<E>>,
    offset: Option<Handle<E>>,
    level: SampleLevel,
    depth_ref: Option<Handle<E>>,
    still: Option<(Handle<E>, Handle<E>)>,
}

fn image_dim_info(pc: u32, inst: &Inst, dim: u8) -> Result<ImageDim, NotTranslated> {
    let (coords, arrayed, cube) = match dim {
        0 => (1, false, false),
        1 => (2, false, false),
        2 => (3, false, false),
        3 => (2, false, true),
        5 => (2, true, false),
        _ => return Err(form(pc, inst, "that image dimension")),
    };
    Ok(ImageDim {
        coords,
        arrayed,
        cube,
    })
}

fn parse_sample_mode(
    pc: u32,
    inst: &Inst,
    name: &str,
    op: MimgOp<'_>,
    fragment: bool,
) -> Result<SampleMode, NotTranslated> {
    let (rest, gather, lod) = match (
        name.strip_prefix("image_sample"),
        name.strip_prefix("image_gather4"),
        name,
    ) {
        (Some(rest), _, _) => (rest, false, false),
        (None, Some(rest), _) => (rest, true, false),
        (None, None, "image_get_lod") => ("", false, true),
        _ => return Err(refused(pc, inst)),
    };
    let mut tokens: Vec<&str> = rest.split('_').filter(|t| !t.is_empty()).collect();
    // A texel offset is the first address operand, and a least level the last.
    let shifted = tokens.last() == Some(&"o");
    if shifted {
        tokens.pop();
    }
    let clamped = tokens.last() == Some(&"cl");
    if clamped {
        tokens.pop();
    }
    let (compared, level) = match tokens.as_slice() {
        _ if clamped && tokens != ["d"] => return Err(refused(pc, inst)),
        [] => (false, "auto"),
        ["lz"] => (false, "zero"),
        ["l"] => (false, "exact"),
        ["b"] => (false, "bias"),
        ["d"] => (false, "gradient"),
        ["c"] => (true, "auto"),
        ["c", "lz"] => (true, "zero"),
        _ => return Err(refused(pc, inst)),
    };
    // A gather at a level the program states is read as its four texels.
    let texels = gather && level == "exact" && !compared;
    if gather && ((level != "zero" && !texels) || op.shape.coords != 2) {
        return Err(form(
            pc,
            inst,
            "a gather at a level other than the first or of an image that is not two-dimensional",
        ));
    }
    if clamped && op.shape.coords != 2 {
        return Err(form(
            pc,
            inst,
            "a least level on an image that is not two-dimensional",
        ));
    }
    if !fragment && lod {
        return Err(form(pc, inst, "an implicit level outside a pixel program"));
    }
    // Only a pixel has the neighbours an implicit level is measured against: elsewhere the
    // threads of a quad would have to be read, and the first level stands in.
    let flat = !fragment && matches!(level, "auto" | "bias");
    if level == "gradient" && op.a16 {
        return Err(form(pc, inst, "gradients with 16-bit addresses"));
    }
    if op.shape.cube && (gather || lod || compared) {
        return Err(form(pc, inst, "a cube gathered, compared or measured"));
    }
    Ok(SampleMode {
        gather,
        lod,
        shifted,
        clamped,
        compared,
        level,
        texels,
        flat,
    })
}

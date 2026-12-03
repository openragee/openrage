//! A pass's render states, as its effect states them in the engine's numbers, turned into what a pipeline is built from.

use or_io::gta5::shaders::render_state::{self as rs, sets_block, RenderState, StateBlock};

use crate::game_shaders::pipeline::{DrawState, Target};

/// Which of a pass's stated states a caller builds its pipeline from; the rest stay as the caller set them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Taken {
    pub cull: bool,
    pub depth_write: bool,
    pub depth_compare: bool,
    pub blend: bool,
    pub write_mask: bool,
    pub stencil: bool,
}

impl Taken {
    pub const NONE: Taken = Taken {
        cull: false,
        depth_write: false,
        depth_compare: false,
        blend: false,
        write_mask: false,
        stencil: false,
    };
    pub const ALL: Taken = Taken {
        cull: true,
        depth_write: true,
        depth_compare: true,
        blend: true,
        write_mask: true,
        stencil: true,
    };
}

fn compare(value: u32) -> Option<wgpu::CompareFunction> {
    use wgpu::CompareFunction as C;
    Some(match value {
        1 => C::Never,
        2 => C::Less,
        3 => C::Equal,
        4 => C::LessEqual,
        5 => C::Greater,
        6 => C::NotEqual,
        7 => C::GreaterEqual,
        8 => C::Always,
        _ => return None,
    })
}

fn factor(value: u32) -> Option<wgpu::BlendFactor> {
    use wgpu::BlendFactor as F;
    Some(match value {
        1 => F::Zero,
        2 => F::One,
        3 => F::Src,
        4 => F::OneMinusSrc,
        5 => F::SrcAlpha,
        6 => F::OneMinusSrcAlpha,
        7 => F::DstAlpha,
        8 => F::OneMinusDstAlpha,
        9 => F::Dst,
        10 => F::OneMinusDst,
        11 => F::SrcAlphaSaturated,
        14 => F::Constant,
        15 => F::OneMinusConstant,
        _ => return None,
    })
}

fn operation(value: u32) -> Option<wgpu::BlendOperation> {
    use wgpu::BlendOperation as O;
    Some(match value {
        1 => O::Add,
        2 => O::Subtract,
        3 => O::ReverseSubtract,
        4 => O::Min,
        5 => O::Max,
        _ => return None,
    })
}

fn stencil_operation(value: u32) -> Option<wgpu::StencilOperation> {
    use wgpu::StencilOperation as O;
    Some(match value {
        1 => O::Keep,
        2 => O::Zero,
        3 => O::Replace,
        4 => O::IncrementClamp,
        5 => O::DecrementClamp,
        6 => O::Invert,
        7 => O::IncrementWrap,
        8 => O::DecrementWrap,
        _ => return None,
    })
}

/// What a pass culls: the engine's front faces wind counter-clockwise, as the pipeline's do.
fn cull(value: u32) -> Option<Option<wgpu::Face>> {
    Some(match value {
        1 => None,
        2 => Some(wgpu::Face::Front),
        3 => Some(wgpu::Face::Back),
        _ => return None,
    })
}

/// What the states of one pass come to, block by block; a block the pass sets no state of is `None`, and whoever draws decides it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stated {
    pub rasterizer: Option<Rasterizer>,
    pub depth_stencil: Option<DepthStencil>,
    pub blend: Option<Blend>,
    /// The states whose value is none this knows, which are left as the caller set them.
    pub unread: Vec<RenderState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rasterizer {
    pub cull_mode: Option<wgpu::Face>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DepthStencil {
    pub depth_test: bool,
    pub depth_write: bool,
    /// `None` where the pass names no comparison: the nearer surface wins, by the target's own.
    pub depth_compare: Option<wgpu::CompareFunction>,
    /// The stencil left alone where the pass does not enable it.
    pub stencil: wgpu::StencilState,
    pub stencil_reference: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blend {
    /// `None` where blending is off: what is drawn replaces what is there.
    pub blend: Option<wgpu::BlendState>,
    /// The channels of the first colour target written.
    pub write_mask: wgpu::ColorWrites,
    /// The channels of the second, the third and the fourth colour target written: all of them where the pass names none.
    pub rest: [wgpu::ColorWrites; 3],
}

impl Blend {
    /// The channels written of each of the four colour targets a pass of the G-buffer has.
    pub fn write_masks(&self) -> [wgpu::ColorWrites; 4] {
        [self.write_mask, self.rest[0], self.rest[1], self.rest[2]]
    }
}

impl Stated {
    /// What `states` come to: each block the pass sets a state of, its other fields at the engine's defaults.
    pub fn of(states: &[RenderState]) -> Self {
        let value = |state: u32| states.iter().find(|s| s.state == state).map(|s| s.value);
        let on = |state: u32, default: bool| value(state).map_or(default, |v| v != 0);
        let mut unread = Vec::new();
        // A value this has no meaning for is listed, and the default stands in its place
        let mut read = |state: u32, known: bool| {
            if let (Some(v), false) = (value(state), known) {
                unread.push(RenderState { state, value: v });
            }
        };

        let rasterizer = sets_block(states, StateBlock::Rasterizer).then(|| {
            let culled = value(rs::CULLMODE).map(cull);
            read(rs::CULLMODE, culled.is_none_or(|c| c.is_some()));
            Rasterizer {
                cull_mode: culled.flatten().unwrap_or(Some(wgpu::Face::Back)),
            }
        });

        let depth_stencil = sets_block(states, StateBlock::DepthStencil).then(|| {
            let depth_compare = value(rs::ZFUNC).and_then(compare);
            read(
                rs::ZFUNC,
                value(rs::ZFUNC).is_none() || depth_compare.is_some(),
            );
            let mut face = |fail: u32, depth_fail: u32, pass: u32, function: u32| {
                let op = |state: u32| value(state).and_then(stencil_operation);
                for state in [fail, depth_fail, pass] {
                    read(state, value(state).is_none() || op(state).is_some());
                }
                let compared = value(function).and_then(compare);
                read(function, value(function).is_none() || compared.is_some());
                wgpu::StencilFaceState {
                    compare: compared.unwrap_or(wgpu::CompareFunction::Always),
                    fail_op: op(fail).unwrap_or_default(),
                    depth_fail_op: op(depth_fail).unwrap_or_default(),
                    pass_op: op(pass).unwrap_or_default(),
                }
            };
            let front = face(
                rs::STENCILFAIL,
                rs::STENCILZFAIL,
                rs::STENCILPASS,
                rs::STENCILFUNC,
            );
            // The back face is the front's unless the pass says the stencil has two sides
            let back = if on(rs::TWOSIDEDSTENCIL, false) {
                face(
                    rs::BACKSTENCILFAIL,
                    rs::BACKSTENCILZFAIL,
                    rs::BACKSTENCILPASS,
                    rs::BACKSTENCILFUNC,
                )
            } else {
                front
            };
            let stencil = if on(rs::STENCILENABLE, false) {
                wgpu::StencilState {
                    front,
                    back,
                    read_mask: value(rs::STENCILMASK).unwrap_or(0xff) & 0xff,
                    write_mask: value(rs::STENCILWRITEMASK).unwrap_or(0xff) & 0xff,
                }
            } else {
                wgpu::StencilState::default()
            };
            DepthStencil {
                depth_test: on(rs::ZENABLE, true),
                depth_write: on(rs::ZWRITEENABLE, true),
                depth_compare,
                stencil,
                stencil_reference: value(rs::STENCILREF),
            }
        });

        let blend = sets_block(states, StateBlock::Blend).then(|| {
            let mut part = |state: u32, default: wgpu::BlendFactor| {
                let found = value(state).and_then(factor);
                read(state, value(state).is_none() || found.is_some());
                found.unwrap_or(default)
            };
            let source = part(rs::SRCBLEND, wgpu::BlendFactor::One);
            let destination = part(rs::DESTBLEND, wgpu::BlendFactor::Zero);
            let source_alpha = part(rs::SRCBLENDALPHA, wgpu::BlendFactor::One);
            let destination_alpha = part(rs::DESTBLENDALPHA, wgpu::BlendFactor::Zero);
            let mut how = |state: u32| {
                let found = value(state).and_then(operation);
                read(state, value(state).is_none() || found.is_some());
                found.unwrap_or_default()
            };
            let color = wgpu::BlendComponent {
                src_factor: source,
                dst_factor: destination,
                operation: how(rs::BLENDOP),
            };
            // The alpha blends as the colour does unless the pass says it blends apart
            let alpha = if on(rs::SEPARATEALPHABLENDENABLE, false) {
                wgpu::BlendComponent {
                    src_factor: source_alpha,
                    dst_factor: destination_alpha,
                    operation: how(rs::BLENDOPALPHA),
                }
            } else {
                color
            };
            let mask =
                |state: u32| wgpu::ColorWrites::from_bits_truncate(value(state).unwrap_or(0xf));
            Blend {
                blend: on(rs::ALPHABLENDENABLE, false).then_some(wgpu::BlendState { color, alpha }),
                write_mask: mask(rs::COLORWRITEENABLE),
                rest: [
                    mask(rs::COLORWRITEENABLE1),
                    mask(rs::COLORWRITEENABLE2),
                    mask(rs::COLORWRITEENABLE3),
                ],
            }
        });

        Self {
            rasterizer,
            depth_stencil,
            blend,
            unread,
        }
    }

    /// `draw` and `target` with each state of `taken` that the pass states in place of what they hold.
    pub fn over(&self, taken: Taken, draw: &DrawState, target: &Target) -> (DrawState, Target) {
        let (mut draw, mut target) = (draw.clone(), *target);
        if let (Some(rasterizer), true) = (&self.rasterizer, taken.cull) {
            draw.cull_mode = rasterizer.cull_mode;
        }
        if let Some(depth) = &self.depth_stencil {
            if taken.depth_write {
                draw.depth_write = Some(depth.depth_test && depth.depth_write);
            }
            if taken.depth_compare {
                match (depth.depth_test, depth.depth_compare) {
                    (false, _) => target.depth_compare = wgpu::CompareFunction::Always,
                    (true, Some(compare)) => target.depth_compare = compare,
                    (true, None) => {}
                }
            }
            if taken.stencil {
                draw.stencil = depth.stencil.clone();
            }
        }
        if let Some(blend) = &self.blend {
            if taken.blend {
                target.blend = blend.blend;
            }
            if taken.write_mask {
                draw.write_mask = Some(blend.write_mask);
            }
        }
        (draw, target)
    }
}

/// What a pipeline of a pass that states `states` is built from: `draw` and `target`, with each state of `taken` the pass states in place of theirs.
pub fn drawn_as(
    states: &[RenderState],
    taken: Taken,
    draw: &DrawState,
    target: &Target,
) -> (DrawState, Target) {
    Stated::of(states).over(taken, draw, target)
}

/// What a pipeline of a pass that states `stated` is built from in a step of the frame whose own states are `defaults`: `draw` and `target` with the step's states over them, then each block the pass states over those; and the stencil's reference a draw by it sets.
// ⚠ A pass that states one state of a block states the whole block, its other fields at the engine's defaults and not at the step's.
// ⚠ The blend block is of every colour target of the pass: each blends as the first does, and writes the channels its own mask names.
pub fn stated_over(
    defaults: &[RenderState],
    stated: &[RenderState],
    draw: &DrawState,
    target: &Target,
) -> (DrawState, Target, u32) {
    let (of_step, of_pass) = (Stated::of(defaults), Stated::of(stated));
    let (draw, target) = of_step.over(Taken::ALL, draw, target);
    let (mut draw, target) = of_pass.over(Taken::ALL, &draw, &target);
    if let Some(blend) = of_pass.blend.or(of_step.blend) {
        draw.every_target = Some(blend.write_masks());
    }
    let reference = |stated: &Stated| stated.depth_stencil.as_ref()?.stencil_reference;
    let set = reference(&of_pass).or_else(|| reference(&of_step));
    (draw, target, set.unwrap_or(0))
}

#[cfg(test)]
mod tests;

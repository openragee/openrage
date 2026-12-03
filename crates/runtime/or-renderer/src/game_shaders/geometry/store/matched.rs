//! A vertex layout for a pipeline, made by matching the elements of a file's vertex to the inputs of a vertex program by what each means, each read in the device's own format for what the file holds.

use naga::{Binding, ScalarKind};
use or_io::gta5::shaders::spirv_pack::SignatureElement;
use or_world::model::{Element, ElementFormat, Semantic, VertexLayout};

use crate::game_shaders::pipeline::{shape, PipelineError};

/// What a vertex program reads at one location.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Input {
    pub location: u32,
    /// What the program's signature says the input is; `None` where it names nothing a file's vertex has a word for.
    pub semantic: Option<Semantic>,
    /// Whether the program declares it as floats or as integers, signed or not.
    pub kind: ScalarKind,
    /// How many numbers the program declares it as.
    pub components: u8,
}

/// Why a mesh does not feed an input of a program from its own bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lack {
    /// The file's vertex has no element of that meaning.
    Absent,
    /// It has one, stored as numbers of a kind the program does not declare: integers for a float, or the other way.
    Kind,
    /// It has one, where the device reads none: off the alignment the device asks, or with no room after it for the format that reads it.
    Misplaced,
}

/// An input a mesh does not feed from its own bytes, which the default of its meaning feeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lacking {
    pub location: u32,
    pub semantic: Option<Semantic>,
    pub why: Lack,
}

/// The vertex buffers of a pipeline that draws meshes of one file layout with one vertex program.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Matched {
    /// The bytes between two vertices of the mesh's buffer, which are the file's.
    pub stride: u64,
    /// The inputs read from the mesh's buffer, each at its element's place in the file's vertex.
    pub attributes: Vec<wgpu::VertexAttribute>,
    /// The inputs the file has no element for, read from a buffer of one vertex that every vertex and instance reads alike.
    pub defaults: Vec<wgpu::VertexAttribute>,
    /// What that buffer holds: sixteen bytes an input of `defaults`, in their order.
    pub default_bytes: Vec<u8>,
    pub lacking: Vec<Lacking>,
}

impl Matched {
    /// The buffer layouts of the pipeline: the mesh's, then the defaults' where an input is fed by one.
    // ⚠ The defaults' stride is nought: the device then reads the same vertex for every vertex and every instance, however many a draw has.
    pub fn buffers(&self) -> Vec<wgpu::VertexBufferLayout<'_>> {
        let mut buffers = vec![wgpu::VertexBufferLayout {
            array_stride: self.stride,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &self.attributes,
        }];
        if !self.defaults.is_empty() {
            buffers.push(wgpu::VertexBufferLayout {
                array_stride: 0,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &self.defaults,
            });
        }
        buffers
    }
}

/// What a semantic of a program's signature means to a file's vertex; `None` for one no element of a file feeds.
pub fn semantic_of(name: &str, index: u32) -> Option<Semantic> {
    let index = u8::try_from(index).ok()?;
    Some(match (name.to_ascii_uppercase().as_str(), index) {
        ("POSITION", 0) => Semantic::Position,
        ("NORMAL", 0) => Semantic::Normal,
        ("TANGENT", 0) => Semantic::Tangent,
        ("COLOR", n) => Semantic::Colour(n),
        ("TEXCOORD", n) => Semantic::TexCoord(n),
        ("BLENDWEIGHT", 0) => Semantic::BlendWeights,
        ("BLENDINDICES", 0) => Semantic::BlendIndices,
        _ => return None,
    })
}

/// The inputs of the vertex entry point `entry` of `module`, each with the meaning `signature` gives its location.
pub fn inputs_of(
    module: &naga::Module,
    entry: &naga::EntryPoint,
    signature: &[SignatureElement],
) -> Result<Vec<Input>, PipelineError> {
    let mut inputs = Vec::new();
    for argument in &entry.function.arguments {
        let Some(Binding::Location { location, .. }) = &argument.binding else {
            continue;
        };
        let (kind, count) = shape(module, argument.ty).ok_or(PipelineError::InputShape)?;
        if !matches!(
            kind,
            ScalarKind::Float | ScalarKind::Uint | ScalarKind::Sint
        ) {
            return Err(PipelineError::InputKind);
        }
        let named = signature.iter().find(|e| e.register == *location);
        inputs.push(Input {
            location: *location,
            semantic: named.and_then(|e| semantic_of(&e.semantic, e.index)),
            kind,
            components: count as u8,
        });
    }
    Ok(inputs)
}

/// The inputs a vertex program's signature states, by the signature alone: each element that is no value of the system's, as the kind and the width its register is declared with.
pub fn signature_inputs(signature: &[SignatureElement]) -> Vec<Input> {
    let stated = signature.iter().filter(|e| e.system_value == 0);
    let input = |e: &SignatureElement| {
        Some(Input {
            location: e.register,
            semantic: semantic_of(&e.semantic, e.index),
            // The numbers a compiled program states its register's components by.
            kind: match e.component_type {
                1 => ScalarKind::Uint,
                2 => ScalarKind::Sint,
                3 => ScalarKind::Float,
                _ => return None,
            },
            // The components it declares are the low bits of its mask.
            components: (u8::BITS - e.mask.leading_zeros()) as u8,
        })
    };
    stated.filter_map(input).collect()
}

/// What an element stored as `format` is rewritten to as it is uploaded, where the device has no format that reads it as the file holds it.
pub fn converted(format: ElementFormat) -> Option<wgpu::VertexFormat> {
    use wgpu::VertexFormat as V;
    match format {
        // The nearest of the same four bytes: eight bits a number for ten.
        ElementFormat::S10x3Norm => Some(V::Snorm8x4),
        // The device reads sixteen-bit integers as integers or as fractions of one, never as the numbers they are.
        ElementFormat::I16x2 => Some(V::Float16x2),
        ElementFormat::I16x4 => Some(V::Float16x4),
        _ => None,
    }
}

/// The device's format that reads an element the store holds as `format` as numbers of `kind`, and whether that format reads bytes past the element's own.
fn device_format(format: ElementFormat, kind: ScalarKind) -> Option<(wgpu::VertexFormat, bool)> {
    use wgpu::VertexFormat as V;
    use ElementFormat as F;
    use ScalarKind::{Float, Uint};
    let read = match (format, kind) {
        (F::F32, Float) => V::Float32,
        (F::F32x2, Float) => V::Float32x2,
        (F::F32x3, Float) => V::Float32x3,
        (F::F32x4, Float) => V::Float32x4,
        (F::F16, Float) => V::Float16,
        (F::F16x2, Float) => V::Float16x2,
        // The device has no format of three halves: the four it has read one number more, which a program that declares three never sees.
        (F::F16x3, Float) => return Some((V::Float16x4, true)),
        (F::F16x4, Float) => V::Float16x4,
        (F::U8x4Norm, Float) => V::Unorm8x4,
        // ⚠ A byte a number is what a program that declares integers reads of a bone slot, whatever the file calls the bytes.
        (F::U8x4Norm | F::U8x4, Uint) => V::Uint8x4,
        (F::U8x2Norm, Float) => V::Unorm8x2,
        (F::U8x2Norm, Uint) => V::Uint8x2,
        (F::U16Norm, Float) => V::Unorm16,
        (F::U16Norm, Uint) => V::Uint16,
        (F::U16x2Norm, Float) => V::Unorm16x2,
        (F::U16x2Norm, Uint) => V::Uint16x2,
        (F::S10x3Norm | F::I16x2 | F::I16x4, Float) => converted(format)?,
        _ => return None,
    };
    Some((read, false))
}

/// The attribute that reads `element` of a vertex of `stride` bytes as `input` declares it, or why the device reads none.
fn attribute_of(
    element: &Element,
    stride: u32,
    input: &Input,
) -> Result<wgpu::VertexAttribute, Lack> {
    let (format, past) = device_format(element.format, input.kind).ok_or(Lack::Kind)?;
    let size = format.size() as u32;
    // The number read past the element is some other element's bytes, which a program that declares it would take for its own.
    let aligned = element.offset.is_multiple_of(size.min(4));
    let fits = u64::from(element.offset) + u64::from(size) <= u64::from(stride);
    if !aligned || !fits || (past && input.components > 3) {
        return Err(Lack::Misplaced);
    }
    Ok(wgpu::VertexAttribute {
        format,
        offset: u64::from(element.offset),
        shader_location: input.location,
    })
}

/// What an input of the meaning `semantic` reads where a mesh has no element for it.
pub fn default_of(semantic: Option<Semantic>) -> [f32; 4] {
    match semantic {
        Some(Semantic::Normal) => [0.0, 0.0, 1.0, 0.0],
        Some(Semantic::Tangent) => [1.0, 0.0, 0.0, 1.0],
        Some(Semantic::Colour(_)) => [1.0; 4],
        Some(Semantic::BlendWeights) => [1.0, 0.0, 0.0, 0.0],
        Some(Semantic::Position | Semantic::TexCoord(_) | Semantic::BlendIndices) | None => {
            [0.0; 4]
        }
    }
}

/// The vertex buffers of a pipeline that draws a mesh laid out as `layout` with a program of `inputs`: each input from the file's element of its meaning, at the file's offset, and from its default where the file has none the device reads.
// ⚠ A program that declares more numbers than the element holds is given the element as it is: the device fills what is missing with nought, and the fourth with one, as the game's own device does.
pub fn matched(layout: &VertexLayout, inputs: &[Input]) -> Matched {
    let mut matched = Matched {
        stride: u64::from(layout.stride),
        ..Matched::default()
    };
    for input in inputs {
        let element = (input.semantic)
            .and_then(|semantic| layout.elements.iter().find(|e| e.semantic == semantic));
        let read = match element {
            Some(element) => attribute_of(element, layout.stride, input),
            None => Err(Lack::Absent),
        };
        match read {
            Ok(attribute) => matched.attributes.push(attribute),
            Err(why) => {
                let numbers = default_of(input.semantic);
                let format = match input.kind {
                    ScalarKind::Uint => wgpu::VertexFormat::Uint32x4,
                    ScalarKind::Sint => wgpu::VertexFormat::Sint32x4,
                    _ => wgpu::VertexFormat::Float32x4,
                };
                matched.defaults.push(wgpu::VertexAttribute {
                    format,
                    offset: matched.default_bytes.len() as u64,
                    shader_location: input.location,
                });
                for number in numbers {
                    matched.default_bytes.extend(match input.kind {
                        ScalarKind::Uint => (number as u32).to_le_bytes(),
                        ScalarKind::Sint => (number as i32).to_le_bytes(),
                        _ => number.to_le_bytes(),
                    });
                }
                matched.lacking.push(Lacking {
                    location: input.location,
                    semantic: input.semantic,
                    why,
                });
            }
        }
    }
    matched
}

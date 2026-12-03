use naga::ScalarKind;
use or_world::model::{Element, ElementFormat as F, Mesh, Semantic, VertexLayout};
use wgpu::VertexFormat as V;

use super::*;
use crate::game_shaders::pipeline::{
    build_pass_pipeline, entry_of, DrawState, PipelineDesc, Target,
};
use crate::game_shaders::test_pack::{draw_into, element as signed, gpu};

fn element(semantic: Semantic, format: F, offset: u32) -> Element {
    Element {
        semantic,
        format,
        offset,
    }
}

fn input(location: u32, semantic: Semantic, kind: ScalarKind, components: u8) -> Input {
    Input {
        location,
        semantic: Some(semantic),
        kind,
        components,
    }
}

/// A vertex as a skinned mesh of the game lays it: a position, weights and bone slots a byte each, a normal, a colour, a coordinate.
fn skinned() -> VertexLayout {
    VertexLayout {
        stride: 44,
        elements: vec![
            element(Semantic::Position, F::F32x3, 0),
            element(Semantic::BlendWeights, F::U8x4Norm, 12),
            element(Semantic::BlendIndices, F::U8x4Norm, 16),
            element(Semantic::Normal, F::F32x3, 20),
            element(Semantic::Colour(0), F::U8x4Norm, 32),
            element(Semantic::TexCoord(0), F::F32x2, 36),
        ],
    }
}

#[test]
fn each_input_reads_the_files_element_of_its_meaning_at_the_files_offset() {
    use ScalarKind::{Float, Uint};
    let inputs = [
        // Declared in an order that is not the file's, at locations that are not its order either.
        input(3, Semantic::TexCoord(0), Float, 2),
        input(0, Semantic::Position, Float, 3),
        input(5, Semantic::Colour(0), Float, 4),
        input(1, Semantic::BlendIndices, Uint, 4),
        input(2, Semantic::BlendWeights, Float, 4),
        input(4, Semantic::Normal, Float, 3),
    ];
    let matched = matched(&skinned(), &inputs);
    let read: Vec<(u32, V, u64)> = (matched.attributes.iter())
        .map(|a| (a.shader_location, a.format, a.offset))
        .collect();
    assert_eq!(
        read,
        [
            (3, V::Float32x2, 36),
            (0, V::Float32x3, 0),
            (5, V::Unorm8x4, 32),
            // The same four bytes a float program reads as fractions, read as the integers they are.
            (1, V::Uint8x4, 16),
            (2, V::Unorm8x4, 12),
            (4, V::Float32x3, 20),
        ]
    );
    assert_eq!(matched.stride, 44);
    assert!(matched.defaults.is_empty() && matched.lacking.is_empty());
    assert_eq!(matched.buffers().len(), 1);
}

#[test]
fn a_program_that_declares_another_width_than_the_file_holds_is_given_the_element_as_it_is() {
    let layout = skinned();
    // Four numbers of a position stored as three, and two of a colour stored as four: the format is the file's either way.
    let wide = matched(
        &layout,
        &[input(0, Semantic::Position, ScalarKind::Float, 4)],
    );
    assert_eq!(wide.attributes[0].format, V::Float32x3);
    let narrow = matched(
        &layout,
        &[input(0, Semantic::Colour(0), ScalarKind::Float, 2)],
    );
    assert_eq!(narrow.attributes[0].format, V::Unorm8x4);
    assert!(wide.lacking.is_empty() && narrow.lacking.is_empty());
}

#[test]
fn an_input_the_file_has_no_element_for_is_fed_its_default_and_listed() {
    use ScalarKind::{Float, Sint, Uint};
    let layout = VertexLayout {
        stride: 16,
        elements: vec![
            element(Semantic::Position, F::F32x3, 0),
            element(Semantic::BlendIndices, F::U8x4, 12),
        ],
    };
    let inputs = [
        input(0, Semantic::Position, Float, 3),
        input(1, Semantic::Normal, Float, 3),
        input(2, Semantic::Colour(1), Float, 4),
        // Integers a float program cannot read: the device has no format that makes them the numbers they are.
        input(3, Semantic::BlendIndices, Float, 4),
        input(4, Semantic::BlendWeights, Uint, 4),
        Input {
            location: 5,
            semantic: None,
            kind: Sint,
            components: 1,
        },
    ];
    let matched = matched(&layout, &inputs);
    assert_eq!(matched.attributes.len(), 1);
    let lacking: Vec<(u32, Lack)> = (matched.lacking.iter())
        .map(|l| (l.location, l.why))
        .collect();
    assert_eq!(
        lacking,
        [
            (1, Lack::Absent),
            (2, Lack::Absent),
            (3, Lack::Kind),
            (4, Lack::Absent),
            (5, Lack::Absent)
        ]
    );
    let fed: Vec<(u32, V, u64)> = (matched.defaults.iter())
        .map(|a| (a.shader_location, a.format, a.offset))
        .collect();
    assert_eq!(
        fed,
        [
            (1, V::Float32x4, 0),
            (2, V::Float32x4, 16),
            (3, V::Float32x4, 32),
            (4, V::Uint32x4, 48),
            (5, V::Sint32x4, 64)
        ]
    );
    let floats = |at: usize| -> Vec<f32> {
        (matched.default_bytes[at..at + 16].as_chunks::<4>().0.iter())
            .map(|four| f32::from_le_bytes(*four))
            .collect()
    };
    assert_eq!(floats(0), matched::default_of(Some(Semantic::Normal)));
    assert_eq!(floats(16), [1.0; 4]);
    assert_eq!(floats(32), [0.0; 4]);
    // A whole weight on the first bone, as the integer a program that declares integers reads.
    assert_eq!(matched.default_bytes[48..52], 1u32.to_le_bytes());
    assert_eq!(matched.default_bytes.len(), 80);
    let buffers = matched.buffers();
    assert_eq!(buffers.len(), 2);
    assert_eq!(buffers[1].array_stride, 0);
    assert_eq!(buffers[1].step_mode, wgpu::VertexStepMode::Instance);
}

#[test]
fn an_element_the_device_reads_nowhere_is_listed_as_misplaced() {
    let float = |semantic, components| input(0, semantic, ScalarKind::Float, components);
    // Three halves are read as four where two bytes follow them in the vertex.
    let roomy = VertexLayout {
        stride: 12,
        elements: vec![
            element(Semantic::Normal, F::F16x3, 0),
            element(Semantic::TexCoord(0), F::F16x2, 8),
        ],
    };
    let read = matched(&roomy, &[float(Semantic::Normal, 3)]);
    assert_eq!(
        (read.attributes[0].format, read.attributes[0].offset),
        (V::Float16x4, 0)
    );
    // A program that declares the fourth would take the bytes that follow for it.
    let fourth = matched(&roomy, &[float(Semantic::Normal, 4)]);
    assert_eq!(fourth.lacking[0].why, Lack::Misplaced);
    // At the end of its vertex there is no room for the format that reads it.
    let tight = VertexLayout {
        stride: 8,
        elements: vec![element(Semantic::Normal, F::F16x3, 2)],
    };
    let none = matched(&tight, &[float(Semantic::Normal, 3)]);
    assert_eq!(none.lacking[0].why, Lack::Misplaced);
    // Four bytes at an offset the device does not read four bytes at.
    let odd = VertexLayout {
        stride: 8,
        elements: vec![element(Semantic::Colour(0), F::U8x4Norm, 2)],
    };
    let off = matched(&odd, &[float(Semantic::Colour(0), 4)]);
    assert_eq!(off.lacking[0].why, Lack::Misplaced);
}

#[test]
fn an_encoding_the_device_has_no_format_for_is_rewritten_in_its_own_bytes_and_no_other() {
    let layout = VertexLayout {
        stride: 20,
        elements: vec![
            element(Semantic::Position, F::F32x3, 0),
            element(Semantic::Normal, F::S10x3Norm, 12),
            element(Semantic::TexCoord(0), F::I16x2, 16),
        ],
    };
    // A normal of (1, −1, 0.5) in ten bits a number, and a coordinate of (−3, 1024).
    let ten = |number: f32| ((number * 511.0).round() as i32 & 0x3FF) as u32;
    let packed = ten(1.0) | ten(-1.0) << 10 | ten(0.5) << 20 | 1 << 30;
    let mut vertex = Vec::new();
    for number in [1.5f32, -2.0, 3.25] {
        vertex.extend(number.to_le_bytes());
    }
    vertex.extend(packed.to_le_bytes());
    vertex.extend((-3i16).to_le_bytes());
    vertex.extend(1024i16.to_le_bytes());
    let bytes = as_the_device_reads(&layout, &vertex);
    assert_eq!(bytes.len(), vertex.len(), "no vertex grows");
    assert_eq!(bytes[..12], vertex[..12], "the position is the file's");
    let expected = tens_of(packed.to_le_bytes()).map(|n| (n * 127.0).round() as i8 as u8);
    assert_eq!(bytes[12..16], expected);
    assert_eq!(expected.map(|b| b as i8), [127, -127, 64, 127]);
    let halves: Vec<f32> = (bytes[16..20].as_chunks::<2>().0.iter())
        .map(|two| or_io::half::half_to_f32(u16::from_le_bytes(*two)))
        .collect();
    assert_eq!(halves, [-3.0, 1024.0]);
    // What reads them is the format they were rewritten to.
    let inputs = [
        input(0, Semantic::Normal, ScalarKind::Float, 3),
        input(1, Semantic::TexCoord(0), ScalarKind::Float, 2),
    ];
    let read: Vec<V> = (matched(&layout, &inputs).attributes.iter())
        .map(|a| a.format)
        .collect();
    assert_eq!(read, [V::Snorm8x4, V::Float16x2]);
    // A layout of nothing to rewrite is uploaded from the mesh's own bytes.
    let plain = skinned();
    let whole = vec![7u8; 44];
    assert!(matches!(
        as_the_device_reads(&plain, &whole),
        Cow::Borrowed(_)
    ));
}

const VERTEX: &str = "
struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) colour: vec4<f32>,
}
@vertex fn main(
    @location(0) position: vec4<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) normal: vec3<f32>,
) -> Out {
    var out: Out;
    out.position = position;
    out.colour = vec4<f32>(colour.rgb * normal.z, colour.a);
    return out;
}";

const PIXEL: &str = "
@fragment fn main(@location(0) colour: vec4<f32>) -> @location(0) vec4<f32> {
    return colour;
}";

/// The colour each vertex of the mesh a test draws states, as the file's four bytes.
const COLOUR: [u8; 4] = [51, 102, 204, 255];

/// A triangle that covers the target, each vertex a position of three floats, a colour of four bytes and a coordinate.
fn triangle(colour: [u8; 4]) -> Mesh {
    let mut vertices = Vec::new();
    for corner in [[-1.0f32, -1.0], [3.0, -1.0], [-1.0, 3.0]] {
        for number in [corner[0], corner[1], 0.5] {
            vertices.extend(number.to_le_bytes());
        }
        vertices.extend(colour);
        vertices.extend([0u8; 8]);
    }
    Mesh {
        layout: VertexLayout {
            stride: 24,
            elements: vec![
                element(Semantic::Position, F::F32x3, 0),
                element(Semantic::Colour(0), F::U8x4Norm, 12),
                element(Semantic::TexCoord(0), F::F32x2, 16),
            ],
        },
        vertices,
        indices: vec![0, 1, 2],
        surface: Default::default(),
    }
}

const SIZES: Sizes = Sizes {
    page: (1 << 20, 1 << 18),
    most_buffer: 1 << 28,
};

/// The middle pixel of what the program above draws of `mesh`, put in a store after another mesh of its layout, with its layout matched to the program as `layout` lays the file.
fn drawn(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mesh: &Mesh,
    layout: &VertexLayout,
) -> [u8; 4] {
    let parse = |source| naga::front::wgsl::parse_str(source).expect("the WGSL parses");
    let (vertex, pixel) = (parse(VERTEX), parse(PIXEL));
    // What a baked program's reflection says of the three inputs.
    let signature = [
        signed("POSITION", 0, 0, 0b1111),
        signed("COLOR", 0, 1, 0b1111),
        signed("NORMAL", 0, 2, 0b0111),
    ];
    let entry = entry_of(&vertex, naga::ShaderStage::Vertex).expect("a vertex stage");
    let inputs = inputs_of(&vertex, entry, &signature).expect("its inputs");
    let fed = matched(layout, &inputs);
    let target = Target::default();
    let built = build_pass_pipeline(
        device,
        &vertex,
        Some(&pixel),
        &PipelineDesc {
            target,
            draw: DrawState {
                depth_tested: true,
                ..Default::default()
            },
            fed: Some(&fed),
        },
    )
    .expect("the pass builds");
    let mut store = Store::default();
    // Another mesh first, so that the one drawn starts past the first vertex and the first index of its page.
    let other = triangle([255, 0, 0, 255]);
    store.put(device, queue, &SIZES, &other).expect("it is put");
    let stored = store.put(device, queue, &SIZES, mesh).expect("it is put");
    assert_eq!((stored.place.base_vertex, stored.place.first_index), (3, 3));
    let defaults = wgpu::util::DeviceExt::create_buffer_init(
        device,
        &wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &fed.default_bytes,
            usage: wgpu::BufferUsages::VERTEX,
        },
    );
    let (vertices, indices) = store.buffers(&stored).expect("its page");
    let size = 8;
    let rendered = draw_into(device, queue, &target, size, &mut |pass| {
        pass.set_pipeline(&built.pipeline);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_vertex_buffer(1, defaults.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        let first = stored.place.first_index;
        pass.draw_indexed(
            first..first + stored.place.indices,
            stored.place.base_vertex as i32,
            0..1,
        );
    });
    let at = ((size / 2 * size + size / 2) * 4) as usize;
    [0, 1, 2, 3].map(|n| rendered.bytes[at + n])
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_vertex_colour_of_a_models_file_bytes_reaches_a_program_that_outputs_it() {
    const WHAT: &str = "a_vertex_colour_of_a_models_file_bytes_reaches_a_program_that_outputs_it";
    let Some((device, queue)) = gpu(WHAT) else {
        return;
    };
    let mesh = triangle(COLOUR);
    // The position is three floats and the program declares four: the device's fourth is one, or nothing is drawn. The normal the file lacks is its default, whose third number is one, or the colour is black.
    let got = drawn(&device, &queue, &mesh, &mesh.layout);
    assert_eq!(got, COLOUR, "the colour the file states");
    // The colour's element mapped four bytes on reads the coordinate's bytes, which are nought.
    let mut wrong = mesh.layout.clone();
    wrong.elements[1].offset = 16;
    let missed = drawn(&device, &queue, &mesh, &wrong);
    assert_eq!(missed, [0; 4], "the check reads the offset");
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_mesh_is_stored_with_the_meshes_of_its_layout_and_its_room_given_back() {
    const WHAT: &str = "a_mesh_is_stored_with_the_meshes_of_its_layout_and_its_room_given_back";
    let Some((device, queue)) = gpu(WHAT) else {
        return;
    };
    let mut store = Store::default();
    let mesh = triangle(COLOUR);
    let first = store.put(&device, &queue, &SIZES, &mesh).expect("put");
    let second = store.put(&device, &queue, &SIZES, &mesh).expect("put");
    assert_eq!((first.layout, second.layout), (0, 0));
    assert_eq!(first.place.page, second.place.page);
    assert_eq!(store.bytes(&first), 3 * 24 + 3 * 4);
    assert_eq!(store.layout(&first).map(|l| &**l), Some(&mesh.layout));
    // A mesh laid out otherwise has pages of its own.
    let mut bare = mesh.clone();
    bare.layout.elements.truncate(1);
    let third = store.put(&device, &queue, &SIZES, &bare).expect("put");
    assert_eq!((third.layout, store.layouts()), (1, 2));
    let (pages, _) = store.held();
    assert_eq!(pages, 2);
    assert!(store.rewritten().is_empty());
    // A vertex the device cannot step by is refused, and so is a mesh of part of a vertex.
    let mut odd = mesh.clone();
    odd.layout.stride = 22;
    let refused = store.put(&device, &queue, &SIZES, &odd);
    assert_eq!(refused, Err(StoreError::Stride(22)));
    let mut part = mesh.clone();
    part.vertices.pop();
    let refused = store.put(&device, &queue, &SIZES, &part);
    assert_eq!(refused, Err(StoreError::PartVertex));
    // The last mesh of a page lets the page go.
    store.free(first);
    assert_eq!(store.held().0, 2);
    store.free(second);
    assert_eq!(store.held().0, 1);
    // What is rewritten is counted by the encoding the file states.
    let mut packed = mesh.clone();
    packed.layout.elements[1].format = F::S10x3Norm;
    store.put(&device, &queue, &SIZES, &packed).expect("put");
    let counted = store.rewritten()[&F::S10x3Norm];
    assert_eq!((counted.elements, counted.values), (1, 3));
}

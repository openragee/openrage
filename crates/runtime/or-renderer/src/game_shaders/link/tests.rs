use super::*;

fn wgsl(source: &str) -> naga::Module {
    naga::front::wgsl::parse_str(source).expect("the WGSL parses")
}

const VERTEX: &str = "
struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) a: vec4<f32>,
    @location(1) b: vec4<f32>,
    @location(2) c: vec4<f32>,
}
@vertex fn main() -> Out {
    var out: Out;
    return out;
}";

/// How each output location of the vertex entry point is interpolated.
fn outputs(module: &naga::Module) -> Vec<(u32, Option<Interpolation>, Option<Sampling>)> {
    let entry = module
        .entry_points
        .iter()
        .find(|e| e.stage == ShaderStage::Vertex)
        .unwrap();
    let result = entry.function.result.as_ref().unwrap();
    let TypeInner::Struct { members, .. } = &module.types[result.ty].inner else {
        panic!("a struct result");
    };
    members
        .iter()
        .filter_map(|m| match m.binding {
            Some(Binding::Location {
                location,
                interpolation,
                sampling,
                ..
            }) => Some((location, interpolation, sampling)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_vertex_output_takes_the_interpolation_the_pixel_stage_reads_its_location_with() {
    let mut vertex = wgsl(VERTEX);
    let fragment = wgsl(
        "@fragment fn main(
            @location(0) @interpolate(flat) a: vec4<f32>,
            @location(2) @interpolate(linear, centroid) c: vec4<f32>,
        ) -> @location(0) vec4<f32> { return a + c; }",
    );
    // The vertex shader's own: perspective, taken from the centre
    let untouched = Some(Interpolation::Perspective);
    assert!(outputs(&vertex)
        .iter()
        .all(|(_, i, s)| (*i, *s) == (untouched, Some(Sampling::Center))));
    match_interpolation(&mut vertex, &fragment);
    assert_eq!(
        outputs(&vertex),
        vec![
            (0, Some(Interpolation::Flat), None),
            // The pixel stage reads no location 1, so the vertex stage's stays
            (1, untouched, Some(Sampling::Center)),
            (2, Some(Interpolation::Linear), Some(Sampling::Centroid)),
        ]
    );
}

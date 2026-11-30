use super::*;
use crate::spirv_check::{check_with, Reached};
use crate::spirv_testing::fragment_with_a_demote;

/// The machine's device, or a recorded skip: a CI machine may have no adapter.
fn device() -> Option<DeviceCompiler> {
    match DeviceCompiler::open() {
        Ok(device) => Some(device),
        Err(error) => {
            or_test_support::skip_device("the device check", error);
            None
        }
    }
}

#[test]
fn a_translated_module_reaches_the_device_through_the_legalizer() {
    let Some(device) = device() else { return };
    let verdict = check_with(&fragment_with_a_demote(true), Some(&device));
    assert_eq!(verdict.reached, Reached::Compiled, "{:?}", verdict.cause);
}

fn wgsl(source: &str) -> naga::Module {
    naga::front::wgsl::parse_str(source).expect("the WGSL parses")
}

const VERTEX_WRITING_UV: &str = "
struct Out { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex fn main(@location(0) position: vec4<f32>) -> Out {
    var out: Out;
    out.position = position;
    out.uv = position.xy;
    return out;
}";

const FRAGMENT_READING_UV: &str = "
@fragment fn main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(uv, 0.0, 1.0);
}";

#[test]
fn a_fragment_stage_that_reads_a_wider_type_than_the_vertex_stage_writes_is_refused() {
    let Some(device) = device() else { return };
    let reads_vec3 = FRAGMENT_READING_UV
        .replace("vec2<f32>", "vec3<f32>")
        .replace("vec4<f32>(uv, 0.0, 1.0)", "vec4<f32>(uv, 1.0)");
    let result = device.compile_pipeline(&wgsl(VERTEX_WRITING_UV), Some(&wgsl(&reads_vec3)));
    assert!(result.is_err(), "{result:?}");
}

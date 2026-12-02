//! The overlay's programs, which mark what a person picked in a world, and what the game's own shader does not draw of it: its meshes placed as the plain program places them, in a flat tint.

/// The program of the overlay that marks what a person picked: its meshes placed as the world's program places them, in the flat tint [`super::PICK_TINT`] whatever their surface.
pub(super) fn pick_shader() -> String {
    tinted(super::PICK_TINT)
}

/// The program of the overlay that marks what a Shaded frame drew by the game's default effect in place of its own, or did not draw: in the flat tint [`super::REFUSED_TINT`].
pub(super) fn refused_shader() -> String {
    tinted(super::REFUSED_TINT)
}

fn tinted([r, g, b, a]: [f32; 4]) -> String {
    format!(
        "{PICK_STAGES}
@fragment
fn fs_main() -> @location(0) vec4<f32> {{
    return vec4<f32>({r:?}, {g:?}, {b:?}, {a:?});
}}
"
    )
}

const PICK_STAGES: &str = r#"
struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos_ws: vec4<f32>,
    camera_misc: vec4<f32>,
    key_light: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(5) row0:     vec4<f32>,
    @location(6) row1:     vec4<f32>,
    @location(7) row2:     vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> @builtin(position) vec4<f32> {
    let local = vec4<f32>(in.position, 1.0);
    let world = vec3<f32>(dot(in.row0, local), dot(in.row1, local), dot(in.row2, local));
    return camera.view_proj * vec4<f32>(world, 1.0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overlays_programs_are_valid_and_two() {
        for source in [pick_shader(), refused_shader()] {
            let module = naga::front::wgsl::parse_str(&source)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            let flags = naga::valid::ValidationFlags::all();
            naga::valid::Validator::new(flags, naga::valid::Capabilities::all())
                .validate(&module)
                .unwrap_or_else(|e| panic!("{e:?}"));
        }
        assert_ne!(pick_shader(), refused_shader());
    }
}

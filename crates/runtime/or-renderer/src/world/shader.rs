//! The program the world is drawn with in the plain modes: one vertex stage that places an instance, and a fragment stage for a surface with no map, for each way a surface with its colour map is drawn, and for a wireframe. And the overlay's program, which marks what a person picked.

pub(super) const WORLD_SHADER: &str = r#"
// Every field of the viewport's `CameraUniform`, in order: a uniform struct is addressed by byte offset.
struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos_ws: vec4<f32>,
    camera_misc: vec4<f32>,
    key_light: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var colour_map: texture_2d<f32>;
@group(1) @binding(1) var map_smp: sampler;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal:   vec3<f32>,
    @location(2) uv:       vec2<f32>,
    @location(5) row0:     vec4<f32>,
    @location(6) row1:     vec4<f32>,
    @location(7) row2:     vec4<f32>,
    @location(8) tint:     vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) world_pos: vec3<f32>,
    // The colour the instance's surface is multiplied by, and in its alpha how much of the instance its fade leaves, which is no alpha of the surface.
    @location(3) @interpolate(flat) tint: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let local = vec4<f32>(in.position, 1.0);
    let world = vec3<f32>(dot(in.row0, local), dot(in.row1, local), dot(in.row2, local));
    // The rows turn the normal as they turn the surface, which is right for a uniform scale; a non-uniform one shears it slightly.
    out.world_normal = normalize(vec3<f32>(
        dot(in.row0.xyz, in.normal),
        dot(in.row1.xyz, in.normal),
        dot(in.row2.xyz, in.normal),
    ));
    out.uv = in.uv;
    out.world_pos = world;
    out.tint = in.tint;
    out.clip_pos = camera.view_proj * vec4<f32>(world, 1.0);
    return out;
}

// The threshold of a pixel in a 4 by 4 ordered dither: sixteen steps from 1/17 to 16/17, so a fade of one keeps every pixel and a fade of nought none.
fn dither(pixel: vec2<f32>) -> f32 {
    var bayer = array<f32, 16>(
        0.0, 8.0, 2.0, 10.0,
        12.0, 4.0, 14.0, 6.0,
        3.0, 11.0, 1.0, 9.0,
        15.0, 7.0, 13.0, 5.0,
    );
    let at = (u32(pixel.y) & 3u) * 4u + (u32(pixel.x) & 3u);
    return (bayer[at] + 1.0) / 17.0;
}

// Whether the fade of its instance leaves the pixel out.
// ⚠ A fade below nought gives way to children fading in: it keeps the pixels their dither leaves, or the two leave holes.
fn faded(in: VsOut) -> bool {
    let t = dither(in.clip_pos.xy);
    return select(in.tint.a < t, -in.tint.a < 1.0 - t, in.tint.a < 0.0);
}

// Below this a texel of a cutout is not drawn.
const CUTOUT_ALPHA: f32 = 0.5;
// Below this a texel of what blends adds nothing.
const BLEND_ALPHA: f32 = 1.0 / 255.0;

// The key light, the head light and the ambient light of the viewport's plain modes, as a drawable's surface takes them.
fn lit(in: VsOut, front_facing: bool) -> f32 {
    // Culling is off, so a face seen from behind is lit by the normal turned towards the viewer.
    let n = normalize(in.world_normal) * select(-1.0, 1.0, front_facing);
    let view_dir = normalize(camera.camera_pos_ws.xyz - in.world_pos);
    let key = max(dot(n, camera.key_light.xyz), 0.0) * camera.key_light.w;
    let head = max(dot(n, view_dir), 0.0) * 0.30;
    return key + head + 0.15;
}

@fragment
fn fs_solid(in: VsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    if (faded(in)) {
        discard;
    }
    return vec4<f32>(in.tint.rgb * lit(in, front_facing), 1.0);
}

@fragment
fn fs_material(in: VsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let texel = textureSample(colour_map, map_smp, in.uv);
    if (faded(in)) {
        discard;
    }
    return vec4<f32>(texel.rgb * in.tint.rgb * lit(in, front_facing), 1.0);
}

// ⚠ Cut by the map's first level, whatever the screen needs: a smaller level averages a mask of thin leaves under the cut, and a tree a hundred metres off would lose every leaf.
@fragment
fn fs_material_cutout(in: VsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let texel = textureSample(colour_map, map_smp, in.uv);
    let top = textureSampleLevel(colour_map, map_smp, in.uv, 0.0).a;
    if (top < CUTOUT_ALPHA || faded(in)) {
        discard;
    }
    return vec4<f32>(texel.rgb * in.tint.rgb * lit(in, front_facing), 1.0);
}

@fragment
fn fs_material_blend(in: VsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let texel = textureSample(colour_map, map_smp, in.uv);
    if (texel.a < BLEND_ALPHA || faded(in)) {
        discard;
    }
    return vec4<f32>(texel.rgb * in.tint.rgb * lit(in, front_facing), texel.a);
}

// Unlit, as the lines of a drawable's wireframe are.
@fragment
fn fs_wire(in: VsOut) -> @location(0) vec4<f32> {
    if (faded(in)) {
        discard;
    }
    return vec4<f32>(in.tint.rgb, 1.0);
}
"#;

/// The program of the overlay that marks what a person picked: its meshes placed as the world's program places them, in the flat tint [`super::PICK_TINT`] whatever their surface.
pub(super) fn pick_shader() -> String {
    let [r, g, b, a] = super::PICK_TINT;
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

/// What [`tabled`] binds a material by in place of its own map: every material's map in one array, and a record of the place of each material's map, which a draw's instances name.
const TABLE: &str = "struct WorldMaterial { maps: array<u32, 4>, };
@group(1) @binding(0) var world_maps: binding_array<texture_2d<f32>>;
@group(1) @binding(1) var map_smp: sampler;
@group(1) @binding(2) var<storage, read> world_materials: array<WorldMaterial>;
var<private> material_at: u32;
";

/// [`WORLD_SHADER`] reading each instance's material from the table of [`super::table`]: the same stages, the map that of the record the instance names.
pub(super) fn tabled() -> String {
    let mut out = String::with_capacity(WORLD_SHADER.len() + 1024);
    for line in WORLD_SHADER.lines() {
        if line.starts_with("@group(1) @binding(") {
            if line.contains("var colour_map:") {
                out.push_str(TABLE);
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if line.starts_with("fn fs_") {
            out.push_str("    material_at = in.material_id;\n");
        }
        if line.contains("@location(8) tint:") {
            out.push_str("    @location(12) material_id: u32,\n");
        }
        if line.contains("@location(3) @interpolate(flat) tint:") {
            out.push_str("    @location(4) @interpolate(flat) material_id: u32,\n");
        }
        if line.trim_start() == "out.tint = in.tint;" {
            out.push_str("    out.material_id = in.material_id;\n");
        }
    }
    out.replace(
        "(colour_map,",
        "(world_maps[world_materials[material_at].maps[0]],",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_forms_of_the_program_are_valid_and_the_tabled_one_reads_its_map_through_the_table() {
        for source in [WORLD_SHADER.to_string(), tabled(), pick_shader()] {
            let module = naga::front::wgsl::parse_str(&source)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            let flags = naga::valid::ValidationFlags::all();
            naga::valid::Validator::new(flags, naga::valid::Capabilities::all())
                .validate(&module)
                .unwrap_or_else(|e| panic!("{e:?}"));
        }
        let tabled = tabled();
        assert!(!tabled.contains("colour_map"));
        assert_eq!(tabled.matches("material_at = in.material_id;").count(), 5);
        assert_eq!(tabled.matches("material_id: u32").count(), 2);
    }
}

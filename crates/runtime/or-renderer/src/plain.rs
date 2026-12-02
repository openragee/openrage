//! The one program of the plain modes: Solid, Material, the channel views and a world's wireframe, for a drawable's own vertices and for a world's instances alike, under the viewport's key light.

/// The stages of a drawable's meshes (`vs_main` and the `fs_` stages) and of a world's instances (`vs_world` and the `fs_world_` stages), which light a surface by the same arithmetic.
pub(crate) const PLAIN_SHADER: &str = r#"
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

// The key light, the head light and the ambient light of the plain modes. Culling is off, so a face seen from behind is lit by the normal turned towards the viewer.
fn shade(world_normal: vec3<f32>, world_pos: vec3<f32>, front_facing: bool) -> f32 {
    let n = normalize(world_normal) * select(-1.0, 1.0, front_facing);
    let key_dir = camera.key_light.xyz;
    let view_dir = normalize(camera.camera_pos_ws.xyz - world_pos);
    let key = max(dot(n, key_dir), 0.0) * camera.key_light.w;
    let head = max(dot(n, view_dir), 0.0) * 0.30;
    return key + head + 0.15;
}

// ── A drawable's meshes: vertices in the world's own space, each with a colour and a pull towards the camera ──

struct VsIn {
    @location(0) position:   vec3<f32>,
    @location(1) normal:     vec3<f32>,
    @location(2) uv:         vec2<f32>,
    @location(3) colour:     vec4<f32>,
    @location(4) depth_bias: f32,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) colour: vec4<f32>,
    @location(3) world_pos: vec3<f32>,
};

// regression that a constant-NDC bias kept reproducing.
// The renderer pairs this scheme with a *reverse-Z* depth buffer
// (see `perspective_reverse_z_rh` in the host code), which gives
const BIAS_MAX_PULL: f32 = 0.05;
const BIAS_DIST_SCALE: f32 = 0.002;

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let to_camera = camera.camera_pos_ws.xyz - in.position;
    let dist_to_cam = length(to_camera);
    let view_dir = to_camera / max(dist_to_cam, 1e-6);
    let pull_metres = in.depth_bias * min(BIAS_MAX_PULL, dist_to_cam * BIAS_DIST_SCALE);
    let biased_pos = in.position + view_dir * pull_metres;
    out.clip_pos = camera.view_proj * vec4<f32>(biased_pos, 1.0);
    out.world_normal = in.normal;
    out.uv = in.uv;
    out.colour = in.colour;
    out.world_pos = in.position;
    return out;
}

@fragment
fn fs_solid(
    in: VsOut,
    @builtin(front_facing) front_facing: bool,
) -> @location(0) vec4<f32> {
    let s = shade(in.world_normal, in.world_pos, front_facing);
    return vec4<f32>(in.colour.rgb * s, in.colour.a);
}

// Unlit on purpose. The colour slot carries a channel's value rather than a
// colour, and `shade` would scale it by a lighting term the user cannot
// subtract back out by eye.
@fragment
fn fs_channel(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.colour.rgb, 1.0);
}

// Opaque texels write depth in `fs_material`; the rest wait for `fs_material_blend`, which
// writes none, so a translucent shell never hides the surface inside it.
const OPAQUE_ALPHA: f32 = 0.999;

fn material_colour(in: VsOut, front_facing: bool) -> vec4<f32> {
    let tex = textureSample(colour_map, map_smp, in.uv);
    let s = shade(in.world_normal, in.world_pos, front_facing);
    return vec4<f32>(tex.rgb * in.colour.rgb * s, tex.a * in.colour.a);
}

@fragment
fn fs_material(
    in: VsOut,
    @builtin(front_facing) front_facing: bool,
) -> @location(0) vec4<f32> {
    let c = material_colour(in, front_facing);
    if (c.a < OPAQUE_ALPHA) {
        discard;
    }
    return c;
}

@fragment
fn fs_material_blend(
    in: VsOut,
    @builtin(front_facing) front_facing: bool,
) -> @location(0) vec4<f32> {
    let c = material_colour(in, front_facing);
    if (c.a >= OPAQUE_ALPHA) {
        discard;
    }
    return c;
}

// The texture is a tangent-space normal map: it tilts the normal the surface is shaded by and
// colours nothing. Its z is rebuilt from x and y, so a two-channel map reads as a three-channel one.
// No vertex carries a tangent here, so the frame is how the position and the texture coordinate
// change across the pixel; where the coordinate does not change, the normal stays the vertex's.
@fragment
fn fs_bump(
    in: VsOut,
    @builtin(front_facing) front_facing: bool,
) -> @location(0) vec4<f32> {
    let t = textureSample(colour_map, map_smp, in.uv).xy * 2.0 - 1.0;
    let n = normalize(in.world_normal) * select(-1.0, 1.0, front_facing);
    let dp1 = dpdx(in.world_pos);
    let dp2 = dpdy(in.world_pos);
    let duv1 = dpdx(in.uv);
    let duv2 = dpdy(in.uv);
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let tangent = dp2perp * duv1.x + dp1perp * duv2.x;
    let bitangent = dp2perp * duv1.y + dp1perp * duv2.y;
    let longest = max(dot(tangent, tangent), dot(bitangent, bitangent));
    let scale = inverseSqrt(max(longest, 1e-30));
    let z = max(sqrt(max(1.0 - dot(t, t), 0.0)), 0.01);
    let bumped = tangent * (t.x * scale) + bitangent * (t.y * scale) + n * z;
    let s = shade(bumped, in.world_pos, true);
    return vec4<f32>(in.colour.rgb * s, in.colour.a);
}

// ── A world's instances: vertices as their file lays them, in a model's own space, placed by the rows of an instance ──

struct WorldIn {
    @location(0) position: vec3<f32>,
    @location(1) normal:   vec3<f32>,
    @location(2) uv:       vec2<f32>,
    @location(5) row0:     vec4<f32>,
    @location(6) row1:     vec4<f32>,
    @location(7) row2:     vec4<f32>,
    @location(8) tint:     vec4<f32>,
};

struct WorldOut {
    @builtin(position) clip_pos: vec4<f32>,
    // Nought where the mesh states no normal.
    @location(0) world_normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) world_pos: vec3<f32>,
    // The colour the instance's surface is multiplied by, and in its alpha how much of the instance its fade leaves, which is no alpha of the surface.
    @location(3) @interpolate(flat) tint: vec4<f32>,
};

fn placed(in: WorldIn, normal: vec3<f32>) -> WorldOut {
    var out: WorldOut;
    let local = vec4<f32>(in.position, 1.0);
    let world = vec3<f32>(dot(in.row0, local), dot(in.row1, local), dot(in.row2, local));
    // The rows turn the normal as they turn the surface, which is right for a uniform scale; a non-uniform one shears it slightly.
    let turned = vec3<f32>(
        dot(in.row0.xyz, normal),
        dot(in.row1.xyz, normal),
        dot(in.row2.xyz, normal),
    );
    out.world_normal = select(vec3<f32>(0.0), normalize(turned), dot(turned, turned) > 0.0);
    out.uv = in.uv;
    out.world_pos = world;
    out.tint = in.tint;
    out.clip_pos = camera.view_proj * vec4<f32>(world, 1.0);
    return out;
}

@vertex
fn vs_world(in: WorldIn) -> WorldOut {
    return placed(in, in.normal);
}

// A normal its file stores as a fraction of one a number: from nought to one is from −1 to 1.
@vertex
fn vs_world_unit(in: WorldIn) -> WorldOut {
    return placed(in, in.normal * 2.0 - 1.0);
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
fn faded(in: WorldOut) -> bool {
    let t = dither(in.clip_pos.xy);
    return select(in.tint.a < t, -in.tint.a < 1.0 - t, in.tint.a < 0.0);
}

// Below this a texel of a cutout is not drawn.
const CUTOUT_ALPHA: f32 = 0.5;
// Below this a texel of what blends adds nothing.
const BLEND_ALPHA: f32 = 1.0 / 255.0;

// How a surface of a world is lit: by its normal as a drawable's is, and, where its mesh states none, by the way its triangle faces, turned towards the viewer.
fn lit(in: WorldOut, front_facing: bool) -> f32 {
    let across = cross(dpdx(in.world_pos), dpdy(in.world_pos));
    let towards = camera.camera_pos_ws.xyz - in.world_pos;
    let faced = across * select(-1.0, 1.0, dot(across, towards) >= 0.0);
    let flat = select(normalize(towards), faced, dot(faced, faced) > 0.0);
    if (dot(in.world_normal, in.world_normal) > 0.0) {
        return shade(in.world_normal, in.world_pos, front_facing);
    }
    return shade(flat, in.world_pos, true);
}

@fragment
fn fs_world_solid(in: WorldOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let light = lit(in, front_facing);
    if (faded(in)) {
        discard;
    }
    return vec4<f32>(in.tint.rgb * light, 1.0);
}

@fragment
fn fs_world_material(in: WorldOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let texel = textureSample(colour_map, map_smp, in.uv);
    let light = lit(in, front_facing);
    if (faded(in)) {
        discard;
    }
    return vec4<f32>(texel.rgb * in.tint.rgb * light, 1.0);
}

// ⚠ Cut by the map's first level, whatever the screen needs: a smaller level averages a mask of thin leaves under the cut, and a tree a hundred metres off would lose every leaf.
@fragment
fn fs_world_cutout(in: WorldOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let texel = textureSample(colour_map, map_smp, in.uv);
    let top = textureSampleLevel(colour_map, map_smp, in.uv, 0.0).a;
    let light = lit(in, front_facing);
    if (top < CUTOUT_ALPHA || faded(in)) {
        discard;
    }
    return vec4<f32>(texel.rgb * in.tint.rgb * light, 1.0);
}

@fragment
fn fs_world_blend(in: WorldOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let texel = textureSample(colour_map, map_smp, in.uv);
    let light = lit(in, front_facing);
    if (texel.a < BLEND_ALPHA || faded(in)) {
        discard;
    }
    return vec4<f32>(texel.rgb * in.tint.rgb * light, texel.a);
}

// Unlit, as the lines of a drawable's wireframe are.
@fragment
fn fs_world_wire(in: WorldOut) -> @location(0) vec4<f32> {
    if (faded(in)) {
        discard;
    }
    return vec4<f32>(in.tint.rgb, 1.0);
}
"#;

/// What [`tabled`] binds a material by in place of its own map: every material's map in one array, and a record of the place of each material's map, which a draw's instances name.
const TABLE: &str = "struct WorldMaterial { maps: array<u32, 4>, };
@group(1) @binding(0) var world_maps: binding_array<texture_2d<f32>>;
@group(1) @binding(1) var map_smp: sampler;
@group(1) @binding(2) var<storage, read> world_materials: array<WorldMaterial>;
var<private> material_at: u32;
";

/// [`PLAIN_SHADER`] with a world's stages reading each instance's material from the table of the world: the same stages, the map that of the record the instance names.
pub(crate) fn tabled() -> String {
    let mut out = String::with_capacity(PLAIN_SHADER.len() + 1024);
    for line in PLAIN_SHADER.lines() {
        if line.starts_with("@group(1) @binding(") {
            if line.contains("var colour_map:") {
                out.push_str(TABLE);
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if line.starts_with("fn fs_world_") {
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

/// The module of the plain modes on `device`: with a world's materials bound as one table where `tabled`, each by its own group else.
pub(crate) fn module(device: &wgpu::Device, tabled: bool) -> wgpu::ShaderModule {
    let source = match tabled {
        true => self::tabled(),
        false => PLAIN_SHADER.to_string(),
    };
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("viewport-plain-shader"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_forms_of_the_program_are_valid_and_the_tabled_one_reads_its_map_through_the_table() {
        for source in [PLAIN_SHADER.to_string(), tabled()] {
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

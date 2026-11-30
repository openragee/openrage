//! What the passes about GTA VI's own lighting programs share, as WGSL.

/// What the passes about GTA VI's own lighting programs share: the light's block, the editor's
/// surroundings (a probe's nine numbers, a studio to mirror).
// The normal is an octahedral one in the world's space. The colour is linear light: a pixel
// program writes what it samples of a map that states sRGB, scaled, with no transfer of its own.
pub(super) const RESOLVE: &str = r#"struct Light {
    // The way towards the sun or the moon.
    towards: vec4<f32>,
    // What it gives a surface that faces it.
    sun: vec4<f32>,
    // What the sky gives from above, and what the ground gives from below, with one where a
    // smooth surface mirrors a studio.
    sky: vec4<f32>,
    ground: vec4<f32>,
    // Where the camera stands, and which target is shown raw: nought for the lit frame.
    camera: vec4<f32>,
    // From the clip space back to the world.
    unproject: mat4x4<f32>,
    // From the world to the tile the sun's shadow is cast into, then: one where a shadow is
    // cast, and the tangent of half the angle the light's disc is seen under.
    to_shadow: mat4x4<f32>,
    shadow: vec4<f32>,
    // The clouds over the model: the share of the directional light they let through, which
    // the traced rays take into the mask, how far the light's roughness is taken towards one
    // under them, how far a light they hide is taken towards what the surroundings give along
    // its way, and that light's strength.
    clouds: vec4<f32>,
    // The square the ground under the model lies in: the middle of it, how high it lies and
    // half its side, after four words the ground's own pass reads.
    laid: vec4<f32>,
    plane: vec4<f32>,
    // The nine numbers a probe holds of the light from all around, a row each; the first row's
    // last word is one where they are stated.
    around: array<vec4<f32>, 9>,
    // How bright the sky is along each of seventy-two ways over the upper half: six rings of
    // twelve from the top down, four ways a row.
    dome: array<vec4<f32>, 18>,
    // From the world to the clip space.
    project: mat4x4<f32>,
}
@group(0) @binding(0) var colour: texture_2d<f32>;
@group(0) @binding(1) var normal: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_2d;
@group(0) @binding(3) var<uniform> light: Light;
@group(0) @binding(4) var specular: texture_2d<f32>;
@group(0) @binding(5) var ambient: texture_2d<f32>;
// The coat of a clear-coated surface: its roughness, then its own normal, packed as the surface's is.
@group(0) @binding(9) var coat_terms: texture_2d<f32>;
// The lit frame as the game's own programs exposed and toned it.
@group(1) @binding(0) var toned_frame: texture_2d<f32>;

struct Corner {
    @builtin(position) at: vec4<f32>,
    @location(0) clip: vec2<f32>,
}

@vertex fn at_corner(@builtin(vertex_index) i: u32) -> Corner {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return Corner(vec4<f32>(corner, 0.0, 1.0), corner);
}

struct Lit {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

const PI: f32 = 3.14159265;
// What a colour weighs in its luminance.
const LUMINANCE: vec3<f32> = vec3<f32>(0.2125, 0.7154, 0.0721);

// What the sky and the ground give along a way: the one above, the other below.
fn surroundings(way: vec3<f32>) -> vec3<f32> {
    return mix(light.ground.rgb, light.sky.rgb, way.z * 0.5 + 0.5);
}

// What falls on a surface that faces `n` of the light the probe's nine numbers hold, as GTA VI's
// lighting program takes it of a probe.
fn falls_on(n: vec3<f32>) -> vec3<f32> {
    let fallen = 0.886227 * light.around[0].rgb
        + 1.023328 * (light.around[1].rgb * n.y + light.around[2].rgb * n.z + light.around[3].rgb * n.x)
        + 0.858086 * (light.around[4].rgb * n.x * n.y + light.around[5].rgb * n.y * n.z + light.around[7].rgb * n.x * n.z)
        + (0.743125 * n.z * n.z - 0.247708) * light.around[6].rgb
        + 0.429043 * (n.x * n.x - n.y * n.y) * light.around[8].rgb;
    return max(fallen, vec3<f32>(0.0));
}

// How far inside a lamp's edge `inside` stands, softened over `soft`: nought outside, one within.
fn within(inside: f32, soft: f32) -> f32 {
    return smoothstep(-soft, soft, inside);
}

// What a photographer's studio shows along `way` to a surface of `roughness`, as a multiple of
// the light the probe holds evenly: pale walls that brighten upwards over a dark floor, a long
// lamp overhead and a strip lamp to each side, their edges softer as the surface is rougher.
// The editor's own, for a model photographed alone: a model has no surroundings of the game's
// to mirror, and an even light shows no shape in a smooth surface. Its mean over all ways is
// near one, so a rough surface is lit as by the probe.
fn studio_at(way: vec3<f32>, roughness: f32) -> f32 {
    let soft = 0.03 + 1.5 * roughness * roughness;
    let walls = mix(0.12, 0.45 + 0.35 * way.z, within(way.z, soft));
    // The lamp overhead, on the ceiling one unit up: wider along the model than across it.
    let up = max(way.z, 1e-3);
    let over = abs(way.xy) / up;
    let reach = soft * (1.0 + dot(over, over));
    let overhead = within(way.z, soft) * within(0.7 - over.x, reach) * within(1.8 - over.y, reach);
    // A strip to each side, on a wall one unit off: long, and a little over the horizon.
    let off = max(abs(way.x), 1e-3);
    let along = abs(way.y) / off;
    let high = way.z / off;
    let strip = within(2.5 - along, soft * (1.0 + along * along))
        * within(0.14 - abs(high - 0.32), soft * (1.0 + high * high));
    return walls + 5.0 * overhead + 3.0 * strip;
}

// The light that comes to a surface of `roughness` along `way` for its gloss, of what the
// probe's nine numbers hold: the mean over a cone about the way, each way of it weighed by its
// cosine to the cone's axis, as GTA VI takes a reflection it does not trace of a probe. The
// cone opens with the roughness and is never narrower than the angle whose cosine is 0.8; the
// probe's first four numbers are all it takes.
// The editor's own: that the probe is the one the matte light is taken of. The game traces the
// reflection, and where it does not, reads a volume of such probes about the camera.
fn mirrored(way: vec3<f32>, roughness: f32) -> vec3<f32> {
    if light.ground.w > 0.0 {
        return studio_at(way, roughness) * 0.282095 * light.around[0].rgb;
    }
    let r4 = roughness * roughness * roughness * roughness;
    let k = min(0.8, inverseSqrt(1.0 + 9.0 * r4 * r4));
    let even = 0.886227 * (1.0 - k * k) * light.around[0].rgb;
    let leaning = 1.023328 * (1.0 - k * k * k)
        * (light.around[1].rgb * way.y + light.around[2].rgb * way.z + light.around[3].rgb * way.x);
    return max(even + leaning, vec3<f32>(0.0)) / (PI * (1.0 - k * k));
}

fn normal_of(packed_normal: vec4<f32>) -> vec3<f32> {
    let bytes = vec3<u32>(round(packed_normal.yzw * 255.0));
    let packed = bytes.x | (bytes.y << 8u) | (bytes.z << 16u);
    let e = vec2<f32>(f32(packed & 0xFFFu), f32(packed >> 12u)) / 2047.5 - 1.0;
    let n = vec3<f32>(e, 1.0 - abs(e.x) - abs(e.y));
    let fold = max(-n.z, 0.0);
    return normalize(vec3<f32>(n.x + select(fold, -fold, n.x >= 0.0), n.y + select(fold, -fold, n.y >= 0.0), n.z));
}

// The kind GTA VI's tiled lighting picks a pixel's lighting program by: the low five bits of the
// colour target's fourth channel as a byte, cut, not rounded.
fn kind_of(colour_a: f32) -> u32 {
    return u32(colour_a * 255.0) & 31u;
}

// The kind of a surface under a clear coat.
const CLEARCOAT: u32 = 1u;
"#;

//! The program that lights what the targets hold, and the one that meters the lit frame, as WGSL.

/// What the passes about GTA VI's own lighting programs share: the light's block, the editor's
/// surroundings (a probe's nine numbers, a studio to mirror), the writer of the sun's mask from
/// the shadow's tile, and the tone curve the lit frame is shown by.
// The normal is an octahedral one in the world's space. The colour is linear light: a pixel
// program writes what it samples of a map that states sRGB, scaled, with no transfer of its own.
pub(super) const RESOLVE: &str = r#"struct Light {
    // The way towards the sun or the moon.
    towards: vec4<f32>,
    // What it gives a surface that faces it, and the exposure in w.
    sun: vec4<f32>,
    // What the sky gives from above, and what the ground gives from below, with one where a
    // smooth surface mirrors a studio.
    sky: vec4<f32>,
    ground: vec4<f32>,
    // Where the camera stands, and which target is shown raw: nought for the lit frame.
    camera: vec4<f32>,
    // From the clip space back to the world.
    unproject: mat4x4<f32>,
    // GTA VI's metering and tone: one where it runs, how far the directional light's roughness
    // is taken towards one, and the shares of the darkest and the brightest pixels left out.
    tone: vec4<f32>,
    // Two curves from a luminance to stops: scale, offset, added to the luminance, bending.
    curve: vec4<f32>,
    curve_blend: vec4<f32>,
    // The least and the most stops, the stops added, and how far to the second curve.
    stops: vec4<f32>,
    // The key luminance, whether the frame is metered by it, and the scale and the offset that
    // take an exposure to how far from the bright filmic curve to the dark one it stands.
    key: vec4<f32>,
    // The bright filmic curve's seven numbers and the tangent of half the light's disc, then
    // the dark curve's and one where the meter takes the whole frame.
    bright: vec4<f32>,
    bright_end: vec4<f32>,
    dark: vec4<f32>,
    dark_end: vec4<f32>,
    // From the world to the tile the sun's shadow is cast into, then: one where a shadow is
    // cast, how far across the tile it is searched for, the depth a surface is held clear of
    // itself by, and the penumbra a unit of the tile's depth opens, as a share of that search.
    to_shadow: mat4x4<f32>,
    shadow: vec4<f32>,
    // The clouds over the model: the share of the directional light they let through, which
    // the mask's writer takes into the mask, how far the light's roughness is taken towards one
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
// The model's surfaces as the light sees them: the nearest is nought. The mask's first writer
// reads it, and the lighting does not.
@group(0) @binding(6) var shadow_map: texture_depth_2d;
// The coat of a clear-coated surface: its roughness, then its own normal, packed as the surface's is.
@group(0) @binding(9) var coat_terms: texture_2d<f32>;
// The stops the surfaces metered to.
@group(1) @binding(0) var metered_stops: texture_2d<f32>;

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

// The radius of tap `i` of the spiral the shadow is searched on, as a share of the widest.
fn tap_radius(i: i32) -> f32 {
    return pow(f32(3 + 2 * i) / 24.0, 1.5);
}

// One where the tile holds nothing before `deep` at `uv`, nought where something stands there.
fn open_at(uv: vec2<f32>, deep: f32) -> f32 {
    let size = vec2<f32>(textureDimensions(shadow_map));
    let texel = vec2<i32>(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * (size - 1.0));
    return select(0.0, 1.0, textureLoad(shadow_map, texel, 0) >= deep);
}

// The share of the sun's or the moon's light that reaches `world`, on a surface that stands
// `n_l` to it, by the arithmetic GTA VI filters its cascades with: three taps beside the place,
// a search over twelve taps of a spiral for what stands before it, a penumbra as wide as that
// stands far, and the share of the penumbra's disc the taps leave open, ring by ring.
// The editor's own, and no reading of the game's filter: the turn of the spiral by the pixel;
// the 150 degrees from a tap to the next, the game's angles being read and their order not; how
// far the search reaches; the bias; a tap that loads the nearest texel, where the game's
// compares and filters; the one tile about the model, where the game has four cascades about
// its camera; and that the outermost tap, which stands past the search, weighs nothing.
fn sunlit(world: vec3<f32>, n_l: f32, pixel: vec2<f32>) -> f32 {
    if light.shadow.x <= 0.0 {
        return 1.0;
    }
    let clip = light.to_shadow * vec4<f32>(world, 1.0);
    let uv = clip.xy * vec2<f32>(0.5, -0.5) + 0.5;
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return 1.0;
    }
    let size = vec2<f32>(textureDimensions(shadow_map));
    let texel = 1.0 / size;
    // How much deeper the surface lies a unit across the tile.
    let slope = min(sqrt(max(1.0 - n_l * n_l, 0.0)) / max(n_l, 1e-3), 8.0);
    let deep = min(clip.z, 1.0) - light.shadow.z;
    let turn = 6.2831853 * fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    let c = cos(turn);
    let s = sin(turn);
    // A texel holds the depth at its middle: a place anywhere in it lies that much off.
    let lean = texel.x * slope;
    let beside = deep - 3.0 * lean;
    let near = (open_at(uv + texel * vec2<f32>(2.0 * c, 0.5 * s), beside)
        + open_at(uv + texel * vec2<f32>(-s, 0.25 * c), beside)
        + open_at(uv + texel * vec2<f32>(0.5 * c, -0.125 * s), beside)) / 3.0;
    let reach = light.shadow.y;
    var hidden: array<bool, 12>;
    var before = 0.0;
    var weight = 0.0;
    for (var i = 0; i < 12; i++) {
        let r = tap_radius(i);
        let angle = turn + f32(i) * 2.6179939;
        let at = clamp(uv + reach * r * vec2<f32>(cos(angle), sin(angle)), vec2<f32>(0.0), vec2<f32>(1.0));
        let held = textureLoad(shadow_map, vec2<i32>(at * (size - 1.0)), 0);
        hidden[i] = deep - r * reach * slope - lean > held;
        // A tap weighs less the farther it stands, and the last stands past the search, where
        // that would be under nought: it weighs nothing, so the weights never sum to less than
        // one of them and the mean depth is a depth some tap holds.
        let weighs = max(1.0 - r, 0.0);
        if hidden[i] {
            before += weighs * held;
            weight += weighs;
        }
    }
    var penumbra = 0.0;
    if weight > 0.0 {
        penumbra = (deep - before / weight) * light.shadow.w;
    }
    let p = max(clamp(penumbra, 0.0, 1.0), 0.03125);
    let disc = p * p;
    // The middle of the disc by the taps beside the place, then a ring a tap.
    var open = 0.0009765625 * near;
    var inner = 0.0009765625;
    for (var i = 0; i < 12; i++) {
        let outer = tap_radius(i) * tap_radius(i);
        if !hidden[i] {
            open += clamp(min(outer, disc) - inner, 0.0, 1.0);
        }
        inner = outer;
    }
    let share = clamp(open / disc, 0.0, 1.0);
    let squared = share * share;
    return squared + clamp(3.0 * p, 0.0, 1.0) * (squared * (3.0 - 2.0 * share) - squared);
}

// The kind GTA VI's tiled lighting picks a pixel's lighting program by: the low five bits of the
// colour target's fourth channel as a byte, cut, not rounded.
fn kind_of(colour_a: f32) -> u32 {
    return u32(colour_a * 255.0) & 31u;
}

// The kind of a surface under a clear coat.
const CLEARCOAT: u32 = 1u;

// Whether the ray of a pixel meets the ground's square, and how deep on the frame.
struct Met {
    far: f32,
    met: bool,
}

// Where the ray of the pixel at `clip` starts on the frame's near side, and its way.
struct Ray {
    start: vec3<f32>,
    way: vec3<f32>,
}

fn ray_of(clip: vec2<f32>) -> Ray {
    let near = light.unproject * vec4<f32>(clip, 1.0, 1.0);
    let further = light.unproject * vec4<f32>(clip, 0.5, 1.0);
    let start = near.xyz / near.w;
    return Ray(start, normalize(further.xyz / further.w - start));
}

// Where the ray of the pixel at `clip` meets the square the ground lies in, seen from above.
fn ground_at(clip: vec2<f32>) -> Met {
    var none: Met;
    let ray = ray_of(clip);
    let start = ray.start;
    let way = ray.way;
    if way.z >= -1e-5 || start.z <= light.plane.z {
        return none;
    }
    let at = start + way * ((light.plane.z - start.z) / way.z);
    if any(abs(at.xy - light.plane.xy) > vec2<f32>(light.plane.w)) {
        return none;
    }
    let seen = light.project * vec4<f32>(at, 1.0);
    return Met(clamp(seen.z / seen.w, 0.0, 1.0), seen.w > 0.0);
}

// The root of the share of the directional light that reaches the surface the pixel shows: what
// the shadow map leaves of it, times what the clouds let through, as GTA VI's cascade resolve
// multiplies its clouds' shadow into the share before it takes the root. One where the pixel
// shows none. A surface that faces away from the light is filtered as one that faces it at the
// same angle, since a leaf takes the light behind it.
@fragment fn masked(corner: Corner) -> @location(0) vec4<f32> {
    let texel = vec2<i32>(corner.at.xy);
    let far = textureLoad(depth, texel, 0);
    if far <= 0.0 {
        return vec4<f32>(1.0);
    }
    let world = light.unproject * vec4<f32>(corner.clip.x, corner.clip.y, far, 1.0);
    let n = normal_of(textureLoad(normal, texel, 0));
    let n_l = abs(dot(n, light.towards.xyz));
    return vec4<f32>(sqrt(sunlit(world.xyz / world.w, n_l, vec2<f32>(texel)) * light.clouds.x));
}

// What the frame shows of the light `seen`: exposed, toned and encoded.
fn shown_of(seen: vec3<f32>) -> vec3<f32> {
    if light.tone.x > 0.0 {
        let exposure = exp2(textureLoad(metered_stops, vec2<i32>(0), 0).x) * light.sun.w;
        return filmic(seen * exposure, exposure);
    }
    return encoded(toned(seen * light.sun.w));
}

// A filmic curve fitted to the reference one: light past one rolls off and does not clip.
fn toned(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

// The frame shows what is written to it as it is, and a program's colour is linear light.
fn encoded(linear: vec3<f32>) -> vec3<f32> {
    let low = linear * 12.92;
    let high = 1.055 * pow(max(linear, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, linear <= vec3<f32>(0.0031308));
}

fn filmic_raw(x: vec3<f32>, abcd: vec4<f32>, efw: vec4<f32>) -> vec3<f32> {
    return (x * (abcd.x * x + abcd.z * abcd.y) + abcd.w * efw.x) / (x * (abcd.x * x + abcd.y) + abcd.w * efw.y) - efw.x / efw.y;
}

// GTA VI's tone curve of an exposed colour: the filmic curve between the bright and the dark
// one by the exposure, its white taken to one, then a power for the frame.
fn filmic(x: vec3<f32>, exposure: f32) -> vec3<f32> {
    let along = clamp(exposure * light.key.z + light.key.w, 0.0, 1.0);
    let abcd = mix(light.bright, light.dark, along);
    let efw = mix(light.bright_end, light.dark_end, along);
    let white = filmic_raw(vec3<f32>(efw.z), abcd, efw).x;
    let curved = clamp(filmic_raw(max(x, vec3<f32>(0.0)), abcd, efw) / white, vec3<f32>(0.0), vec3<f32>(1.0));
    return pow(curved, vec3<f32>(0.4545));
}
"#;

/// What the lit frame meters to, as WGSL: read after [`RESOLVE`] and the lit frame's own binding.
pub(super) const METER: &str = r#"
// Whether what the targets hold at `clip`, as deep as `far`, is the ground laid under the model:
// the place its ray meets the ground's square lies as deep.
fn on_ground(clip: vec2<f32>, far: f32) -> bool {
    let ground = ground_at(clip);
    return light.plane.w > 0.0 && ground.met && abs(ground.far - far) <= 1e-3 * far;
}

// The surfaces the meter looks at: a lattice of this many a side over the frame.
const LATTICE: i32 = 32;

// How bright a pixel no surface covers is, where the meter takes the whole frame as the game
// sees one: the sky along the ray, or under the horizon what the ground sends up.
fn beyond(clip: vec2<f32>) -> f32 {
    let way = ray_of(clip).way;
    if way.z <= 0.0 {
        return dot(light.ground.rgb, LUMINANCE);
    }
    let ring = min(u32(acos(min(way.z, 1.0)) / (PI / 2.0) * 6.0), 5u);
    let turn = fract(atan2(way.y, way.x) / (2.0 * PI) + 1.0);
    let at = ring * 12u + min(u32(turn * 12.0), 11u);
    return light.dome[at / 4u][at % 4u];
}

// What the lit frame meters to before a forward surface is laid over it, as GTA VI meters a
// frame: each sample's luminance goes to one of 256 bins laid evenly over the logarithm between
// the least and the greatest, the darkest and the brightest shares are left out, the rest
// average, and the average gives the stops by the curves or by the key. Nought where no surface is seen or no tone is stated. The samples
// are the model's surfaces, or every place of the frame where the light asks for the whole.
@fragment fn metered(corner: Corner) -> @location(0) vec4<f32> {
    if light.tone.x <= 0.0 {
        return vec4<f32>(0.0);
    }
    let size = vec2<i32>(textureDimensions(depth));
    var luminances: array<f32, 1024>;
    var count = 0;
    var least = 1e30;
    var most = 0.0;
    for (var y = 0; y < LATTICE; y++) {
        for (var x = 0; x < LATTICE; x++) {
            let texel = (vec2<i32>(x, y) * 2 + 1) * size / (2 * LATTICE);
            let far = textureLoad(depth, texel, 0);
            let whole = light.dark_end.w > 0.0;
            if far <= 0.0 && !whole {
                continue;
            }
            let at = (vec2<f32>(texel) + 0.5) / vec2<f32>(size) * 2.0 - 1.0;
            let clip = vec2<f32>(at.x, -at.y);
            // The ground laid under the model is none of its surfaces: metered only with the
            // whole frame.
            if far > 0.0 && !whole && on_ground(clip, far) {
                continue;
            }
            var luminance = 0.0;
            if far > 0.0 {
                luminance = dot(textureLoad(lit_frame, texel, 0).rgb, LUMINANCE);
            } else {
                luminance = beyond(clip);
            }
            if luminance != luminance {
                continue;
            }
            let held = max(luminance, 1e-6);
            luminances[count] = held;
            count++;
            least = min(least, held);
            most = max(most, held);
        }
    }
    if count == 0 {
        return vec4<f32>(0.0);
    }
    let ratio = select(1.0, most / least, least >= 1e-8);
    let span = max(log(ratio), 1e-8);
    var bins: array<f32, 256>;
    for (var i = 0; i < count; i++) {
        let bin = clamp(255.0 * log(luminances[i] / least) / span, 0.0, 255.0);
        bins[u32(bin)] += 1.0;
    }
    let lows = round(light.tone.z * f32(count));
    let middle_ends = round(f32(count) - (round(light.tone.w * f32(count)) + lows)) + lows;
    var before = 0.0;
    var sum = 0.0;
    var taken = 0.0;
    for (var bin = 0; bin < 256; bin++) {
        var left = bins[bin];
        var reached = before;
        if left > 0.0 && lows > reached {
            left -= min(lows - reached, left);
            reached = lows;
        }
        if left > 0.0 && middle_ends > reached {
            let middle = min(middle_ends - reached, left);
            sum += middle * clamp(least * pow(ratio, f32(bin) / 255.0), least, most);
            taken += middle;
        }
        before += bins[bin];
    }
    let mean = select(0.0, sum / max(taken, 1.0), taken > 0.0);
    var stops = log2(light.key.x / max(mean, 1e-6));
    if light.key.y <= 0.0 {
        let first = light.curve.y - 10.0 + light.curve.w * mean + light.curve.x * log(light.curve.z + mean);
        let second = light.curve_blend.y - 10.0 + light.curve_blend.w * mean + light.curve_blend.x * log(light.curve_blend.z + mean);
        stops = first + light.stops.w * (second - first);
    }
    if stops != stops {
        stops = light.stops.y;
    }
    stops = clamp(clamp(stops, light.stops.x, light.stops.y) + light.stops.z, light.stops.x, light.stops.y);
    return vec4<f32>(stops, 0.0, 0.0, 1.0);
}
"#;

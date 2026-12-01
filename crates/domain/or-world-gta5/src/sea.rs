//! The sea and the lakes of a level as the game's water programs are given them: each sheet of the water file as vertices with the opacity of its corners, and the numbers the game sets the water's registers to.
//!
//! ⚠ The game moves the water on the CPU, its height and its ripples both, and hands its programs the result as textures. None of that is done here: a sheet lies flat at its height.

use or_io::gta5::data::water::{CWaterData, CWaterQuad};
use or_io::gta5::data::watertune::CMainWaterTune;
use or_io::gta5::data::weather::CWeatherTypeFromXmlFile;
use or_world::model::{Element, ElementFormat, Semantic, VertexLayout};

/// The effect the game draws the sheets of its water file with, and its one technique.
pub const EFFECT: &str = "water";
pub const TECHNIQUE: &str = "water";
/// The pass of [`TECHNIQUE`] that draws a flat sheet in one go: it reads the frame behind the sheet and how far that lies, colours what shows through by the water's fog map, and reflects the map of the sky.
// ⚠ The game takes this pass where the water covers little of the picture; where it covers more it runs a fog pass of its own first and reflects a picture drawn for the purpose, neither of which is drawn here.
pub const SINGLE_PASS_FLAT: usize = 6;

/// The stencil a sheet is drawn with: it writes its mark over the material of what it covers, and is not drawn twice where two sheets overlap.
pub const STENCIL_REFERENCE: u32 = 112;
pub const STENCIL_READ: u32 = 119;
pub const STENCIL_WRITE: u32 = 23;

/// The type of a quad the game leaves out.
const LEFT_OUT: u8 = 5;

/// The variable of the water effect's own buffer that lays its fog map over the level.
pub const FOG_PARAMS: &str = "FogParams";
/// The registers every water program shares.
pub const SCALED_TIME: &str = "gScaledTime";
pub const OCEAN_PARAMS0: &str = "gOceanParams0";
pub const OCEAN_PARAMS1: &str = "gOceanParams1";
pub const OCEAN_PARAMS2: &str = "gOceanParams2";
pub const FLOW_PARAMS: &str = "gFlowParams";
pub const FLOW_PARAMS2: &str = "gFlowParams2";
pub const AMBIENT_COLOUR: &str = "gWaterAmbientColor";
pub const DIRECTIONAL_COLOUR: &str = "gWaterDirectionalColor";
/// The size of the picture and one over it, which a water program steps across the depth behind a sheet by.
pub const SCREEN_SIZE: &str = "globalScreenSize";

/// The variables of the time cycle the water is drawn by.
pub const CYCLE_REFLECTION: &str = "water_reflection";
pub const CYCLE_FOG_LIGHT: &str = "water_foglight";
pub const CYCLE_SPECULAR: &str = "water_specular_intensity";
pub const CYCLE_INTERIOR: &str = "water_interior";

/// One sheet of water: its rectangle, its height, and its corners in order about it, each with its opacity of 255.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub height: f32,
    /// Three corners for the half of a rectangle, four for a whole one, counter-clockwise as seen from above.
    pub corners: Vec<([f32; 2], u8)>,
}

/// Why a quad of the water file is no sheet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// Stated invisible.
    pub invisible: usize,
    /// Of the type the game leaves out.
    pub left_out_by_type: usize,
    /// With no width or no depth.
    pub empty: usize,
}

impl LeftOut {
    pub fn total(&self) -> usize {
        self.invisible + self.left_out_by_type + self.empty
    }
}

/// The sheets a water file states, and what it states that is none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sea {
    pub sheets: Vec<Sheet>,
    pub left_out: LeftOut,
}

/// The sheet `quad` states, with `unstated` as the opacity of a quad that states none.
fn sheet_of(quad: &CWaterQuad, unstated: u8) -> Sheet {
    let rectangle = quad.rectangle();
    let ([west, south], [east, north]) = (rectangle.min, rectangle.max);
    // A quad whose first corner states no opacity takes the tuning's for all four.
    let stated = [quad.a1, quad.a2, quad.a3, quad.a4];
    let [a1, a2, a3, a4] = match quad.a1 {
        0 => [unstated; 4],
        _ => stated,
    };
    // The file's corners are the south-west, the south-east, the north-west and the north-east.
    let (sw, se) = (([west, south], a1), ([east, south], a2));
    let (nw, ne) = (([west, north], a3), ([east, north], a4));
    let corners = match quad.r#type {
        0 => vec![sw, se, ne, nw],
        1 => vec![sw, se, nw],
        2 => vec![nw, sw, ne],
        odd if odd % 2 == 1 => vec![ne, nw, se],
        _ => vec![se, ne, sw],
    };
    Sheet {
        min: rectangle.min,
        max: rectangle.max,
        height: quad.z,
        corners,
    }
}

/// The sheets `file` states, a quad with no opacity of its own taking `tune`'s.
pub fn sea_of(file: &CWaterData, tune: &CMainWaterTune) -> Sea {
    let mut sea = Sea::default();
    for quad in &file.water_quads {
        let rectangle = quad.rectangle();
        if quad.r#type == LEFT_OUT {
            sea.left_out.left_out_by_type += 1;
        } else if quad.is_invisible {
            sea.left_out.invisible += 1;
        } else if rectangle.min[0] >= rectangle.max[0] || rectangle.min[1] >= rectangle.max[1] {
            sea.left_out.empty += 1;
        } else {
            sea.sheets.push(sheet_of(quad, tune.water_color[3]));
        }
    }
    sea
}

/// Bytes a vertex of a sheet: its place, a texture coordinate the programs do not read, and its opacity in every channel of its colour.
pub const VERTEX_BYTES: u32 = 24;

/// How the vertices of [`Mesh`] are laid out.
pub fn vertex_layout() -> VertexLayout {
    VertexLayout {
        stride: VERTEX_BYTES,
        elements: vec![
            Element {
                semantic: Semantic::Position,
                format: ElementFormat::F32x3,
                offset: 0,
            },
            Element {
                semantic: Semantic::TexCoord(0),
                format: ElementFormat::F32x2,
                offset: 12,
            },
            Element {
                semantic: Semantic::Colour(0),
                format: ElementFormat::U8x4Norm,
                offset: 20,
            },
        ],
    }
}

/// The sheets of a sea as one mesh, and where the triangles of each lie in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<u8>,
    pub indices: Vec<u32>,
    /// For each sheet, in their order, the first of its indices and how many it has.
    pub runs: Vec<(u32, u32)>,
}

/// `sheets` as a mesh laid out by [`vertex_layout`], in the level's own coordinates.
pub fn mesh_of(sheets: &[Sheet]) -> Mesh {
    let mut mesh = Mesh::default();
    for sheet in sheets {
        let first_vertex = (mesh.vertices.len() / VERTEX_BYTES as usize) as u32;
        for ([x, y], opacity) in &sheet.corners {
            for number in [*x, *y, sheet.height, 0.0, 0.0] {
                mesh.vertices.extend_from_slice(&number.to_le_bytes());
            }
            mesh.vertices.extend_from_slice(&[*opacity; 4]);
        }
        let first_index = mesh.indices.len() as u32;
        // A fan about the first corner.
        for third in 2..sheet.corners.len() as u32 {
            mesh.indices
                .extend([first_vertex, first_vertex + third - 1, first_vertex + third]);
        }
        mesh.runs
            .push((first_index, mesh.indices.len() as u32 - first_index));
    }
    mesh
}

/// What the day gives the water, as its time cycle states it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CycleWater {
    /// [`CYCLE_REFLECTION`].
    pub reflection: f32,
    /// [`CYCLE_FOG_LIGHT`].
    pub fog_light: f32,
    /// [`CYCLE_SPECULAR`].
    pub specular: f32,
    /// [`CYCLE_INTERIOR`].
    pub interior: f32,
}

/// [`FOG_PARAMS`]: the south-west corner of the rectangle the fog map is laid over, and one over its width and its depth.
pub fn fog_params(tune: &CMainWaterTune) -> [f32; 4] {
    let over = |min: f32, max: f32| match max - min {
        span if span != 0.0 => 1.0 / span,
        _ => 0.0,
    };
    [
        tune.fog_min[0],
        tune.fog_min[1],
        over(tune.fog_min[0], tune.fog_max[0]),
        over(tune.fog_min[1], tune.fog_max[1]),
    ]
}

/// How rough the ripples are under `weather` in a wind of `wind`, from nought to one: its own roughness, moved towards that times the wind by how far the wind moves it, and held between its least and its most.
pub fn ripple_bumpiness(weather: &CWeatherTypeFromXmlFile, wind: f32) -> f32 {
    let own = weather.ripple_bumpiness;
    let moved = own + (own * wind - own) * weather.ripple_bumpiness_wind_scale;
    let (least, most) = (weather.ripple_min_bumpiness, weather.ripple_max_bumpiness);
    // A weather that states no bounds holds nothing.
    match least <= most {
        true => moved.clamp(least, most),
        false => moved,
    }
}

/// [`OCEAN_PARAMS0`], [`OCEAN_PARAMS1`] and [`OCEAN_PARAMS2`]: how rough and how wide the ripples are, how strong and how tight the sun's glint is; how much the water reflects, how far the sun pierces its fog, nought, and how rough the sea is; and that a vertex of the moving grid is shifted by its slope.
pub fn ocean_params(
    tune: &CMainWaterTune,
    weather: &CWeatherTypeFromXmlFile,
    wind: f32,
    cycle: &CycleWater,
) -> [[f32; 4]; 3] {
    [
        [
            ripple_bumpiness(weather, wind),
            tune.ripple_scale,
            cycle.specular,
            tune.specular_falloff,
        ],
        [
            cycle.reflection,
            tune.fog_pierce_intensity,
            0.0,
            weather.ocean_bumpiness,
        ],
        [1.0, 0.0, 0.0, 0.0],
    ]
}

/// [`SCALED_TIME`] at `seconds` of the game's clock for a view from `near` to `far`: a tenth of the seconds, how bright the water's fog is, and the two numbers that turn a depth of the view into a distance.
pub fn scaled_time(seconds: f32, fog_light: f32, near: f32, far: f32) -> [f32; 4] {
    let span = far / (far - near);
    [seconds / 10.0, fog_light, -near * span, span]
}

/// The share of the interior's ambient light the water takes where the cycle says it stands indoors.
const INTERIOR_AMBIENT: f32 = 0.27 * 0.27 * 2.0;

/// [`DIRECTIONAL_COLOUR`] and [`AMBIENT_COLOUR`]: the sun's colour times its strength, and the natural ambient light from below and above added up, each moved towards indoors by what the cycle states; the fourth of the ambient is the scale of the foam.
pub fn water_colours(
    directional: [f32; 3],
    natural: [[f32; 3]; 2],
    interior: [[f32; 3]; 2],
    cycle: &CycleWater,
    tune: &CMainWaterTune,
) -> [[f32; 4]; 2] {
    let indoors = cycle.interior;
    let sun = directional.map(|c| c * (1.0 - indoors));
    let mut ambient = [0.0; 3];
    for (channel, slot) in ambient.iter_mut().enumerate() {
        let outside = natural[0][channel] + natural[1][channel];
        let inside = (interior[0][channel] + interior[1][channel]) * INTERIOR_AMBIENT;
        *slot = outside + (inside - outside) * indoors;
    }
    [
        [sun[0], sun[1], sun[2], 0.0],
        [ambient[0], ambient[1], ambient[2], tune.ocean_foam_scale],
    ]
}

/// The game's flow timer runs at twice the clock, and a flow map is read at two times half a turn apart, each fading in and out so that neither is seen to jump back.
const FLOW_SPEED: f32 = 2.0;

/// [`SCREEN_SIZE`] for a picture `width` by `height` pixels.
pub fn screen_size(width: f32, height: f32) -> [f32; 4] {
    let (width, height) = (width.max(1.0), height.max(1.0));
    [width, height, 1.0 / width, 1.0 / height]
}

/// [`FLOW_PARAMS`] at `seconds` of the game's clock: the two times a flow map is read at, a turn of two apart and each from minus one to one, and how much of each shows, so that neither is seen to jump back.
pub fn flow_params(seconds: f32) -> [f32; 4] {
    let run = seconds * FLOW_SPEED;
    let time = |shift: f32| (run + shift).rem_euclid(2.0) - 1.0;
    let (first, second) = (time(0.0), time(1.0));
    let (shows_first, shows_second) = (1.0 - first.abs(), 1.0 - second.abs());
    let length = (shows_first * shows_first + shows_second * shows_second).sqrt();
    [first, second, shows_first / length, shows_second / length]
}

/// The index the water bends light by where the game sets no other.
pub const REFRACTION_INDEX: f32 = 1.22;

/// [`FLOW_PARAMS2`] at `hours` of the day: nought, the index the water bends light by, nought, and where the shadows of the clouds have drifted to.
pub fn flow_params2(hours: f32) -> [f32; 4] {
    let drift = (hours / 24.0 * FLOW_SPEED).rem_euclid(1.0);
    [0.0, REFRACTION_INDEX, 0.0, drift]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(kind: u8, corners: [u8; 4]) -> CWaterQuad {
        let mut quad = CWaterQuad::default();
        (quad.min_x, quad.max_x, quad.min_y, quad.max_y) = (-10, 30, 5, 25);
        (quad.r#type, quad.z) = (kind, 2.5);
        [quad.a1, quad.a2, quad.a3, quad.a4] = corners;
        quad
    }

    fn file(quads: Vec<CWaterQuad>) -> CWaterData {
        let mut file = CWaterData::default();
        file.water_quads = quads;
        file
    }

    fn tune() -> CMainWaterTune {
        CMainWaterTune {
            water_color: [1, 2, 3, 77],
            ripple_scale: 0.04,
            ocean_foam_scale: 0.05,
            specular_falloff: 1118.0,
            fog_pierce_intensity: 2.5,
            fog_min: [-4000.0, -3500.0],
            fog_max: [4500.0, 8500.0],
            ..CMainWaterTune::default()
        }
    }

    #[test]
    fn a_whole_quad_is_four_corners_and_a_half_keeps_the_corner_its_type_names() {
        let file = file((0..5).map(|kind| quad(kind, [10, 20, 30, 40])).collect());
        let sea = sea_of(&file, &tune());
        assert_eq!(sea.left_out, LeftOut::default());
        let (sw, se) = (([-10.0, 5.0], 10), ([30.0, 5.0], 20));
        let (nw, ne) = (([-10.0, 25.0], 30), ([30.0, 25.0], 40));
        assert_eq!(sea.sheets[0].corners, [sw, se, ne, nw]);
        // Each half holds the corner it keeps and the two beside it, and the water file's own rule says the middle of that triangle is water.
        for (at, kept) in [(1, sw), (2, nw), (3, ne), (4, se)] {
            let sheet = &sea.sheets[at];
            assert_eq!(sheet.corners.len(), 3);
            assert_eq!(sheet.corners[0], kept, "type {at}");
            let middle =
                |axis: usize| sheet.corners.iter().map(|(p, _)| p[axis]).sum::<f32>() / 3.0;
            assert!(
                file.water_quads[at].covers(middle(0), middle(1)),
                "type {at}"
            );
            assert_eq!(sheet.height, 2.5);
        }
    }

    #[test]
    fn a_quad_that_states_no_opacity_takes_the_tunings_and_what_is_no_sheet_is_counted() {
        let (mut hidden, mut flat) = (quad(0, [9; 4]), quad(0, [9; 4]));
        hidden.is_invisible = true;
        flat.max_x = -10;
        let file = file(vec![
            quad(0, [0, 20, 30, 40]),
            hidden,
            quad(5, [9; 4]),
            flat,
        ]);
        let sea = sea_of(&file, &tune());
        assert_eq!(sea.sheets.len(), 1);
        assert!(sea.sheets[0].corners.iter().all(|(_, a)| *a == 77));
        let counted = LeftOut {
            invisible: 1,
            left_out_by_type: 1,
            empty: 1,
        };
        assert_eq!((sea.left_out, sea.left_out.total()), (counted, 3));
    }

    #[test]
    fn a_mesh_holds_each_sheet_as_a_fan_with_its_opacity_in_its_colour() {
        let file = file(vec![quad(0, [10, 20, 30, 40]), quad(1, [10, 20, 30, 40])]);
        let sea = sea_of(&file, &tune());
        let mesh = mesh_of(&sea.sheets);
        let layout = vertex_layout();
        assert_eq!(mesh.vertices.len(), 7 * layout.stride as usize);
        assert_eq!(mesh.indices, [0, 1, 2, 0, 2, 3, 4, 5, 6]);
        assert_eq!(mesh.runs, [(0, 6), (6, 3)]);
        // The third vertex is the north-east corner of the whole quad.
        let third = &mesh.vertices[2 * 24..3 * 24];
        let number = |at: usize| f32::from_le_bytes(third[at..at + 4].try_into().unwrap());
        assert_eq!([number(0), number(4), number(8)], [30.0, 25.0, 2.5]);
        assert_eq!(third[20..24], [40; 4]);
        let ends = (layout.elements.iter()).map(|e| e.offset + e.format.size());
        assert_eq!(ends.max(), Some(layout.stride));
    }

    #[test]
    fn the_registers_of_the_water_are_what_the_tuning_the_weather_and_the_cycle_state() {
        let tune = tune();
        // One over the width and the depth of the rectangle, worked out here.
        assert_eq!(
            fog_params(&tune),
            [-4000.0, -3500.0, 1.0 / 8500.0, 1.0 / 12000.0]
        );
        let weather = CWeatherTypeFromXmlFile {
            ripple_bumpiness: 0.5,
            ripple_min_bumpiness: 0.3,
            ripple_max_bumpiness: 0.7,
            ripple_bumpiness_wind_scale: 0.5,
            ocean_bumpiness: 0.25,
            ..CWeatherTypeFromXmlFile::default()
        };
        // In still air the roughness falls by half of itself, and is held to its least.
        assert_eq!(ripple_bumpiness(&weather, 0.0), 0.3);
        // In a wind of one it is its own.
        assert_eq!(ripple_bumpiness(&weather, 1.0), 0.5);
        // Past its most it is held to it.
        assert_eq!(ripple_bumpiness(&weather, 3.0), 0.7);
        let cycle = CycleWater {
            reflection: 0.8,
            fog_light: 0.6,
            specular: 3.0,
            interior: 0.25,
        };
        let [first, second, third] = ocean_params(&tune, &weather, 1.0, &cycle);
        assert_eq!(first, [0.5, 0.04, 3.0, 1118.0]);
        assert_eq!(second, [0.8, 2.5, 0.0, 0.25]);
        assert_eq!(third, [1.0, 0.0, 0.0, 0.0]);
        // A view from one metre to a thousand and one, at twenty seconds.
        let time = scaled_time(20.0, 0.6, 1.0, 1001.0);
        assert_eq!(time, [2.0, 0.6, -1.001, 1.001]);
        let [sun, ambient] = water_colours(
            [4.0, 2.0, 1.0],
            [[0.1, 0.2, 0.3], [0.3, 0.2, 0.1]],
            [[1.0, 1.0, 1.0], [1.0, 1.0, 1.0]],
            &cycle,
            &tune,
        );
        // A quarter indoors: three quarters of the sun, and the ambient a quarter of the way to twice 0.1458 of the interior's.
        assert_eq!(sun, [3.0, 1.5, 0.75, 0.0]);
        let inside = 2.0 * (0.27 * 0.27 * 2.0);
        for channel in 0..3 {
            let wanted = 0.4 + (inside - 0.4) * 0.25;
            assert!((ambient[channel] - wanted).abs() < 1e-6, "{ambient:?}");
        }
        assert_eq!(ambient[3], 0.05);
        assert_eq!(
            screen_size(1600.0, 900.0),
            [1600.0, 900.0, 1.0 / 1600.0, 1.0 / 900.0]
        );
        // A quarter of a second in, the run is a half: the first time stands at minus a half and the second at a half, and each shows alike.
        let flow = flow_params(0.25);
        let even = 0.5 / (0.5f32 * 0.5 + 0.5 * 0.5).sqrt();
        assert_eq!(flow, [-0.5, 0.5, even, even]);
        // As the first time comes round to jump back, none of it shows.
        let jump = flow_params(1.0);
        assert_eq!((jump[0], jump[2], jump[3]), (-1.0, 0.0, 1.0));
        assert_eq!(flow_params2(18.0), [0.0, REFRACTION_INDEX, 0.0, 0.5]);
    }
}

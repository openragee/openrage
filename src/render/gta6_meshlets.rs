//! The active GTA VI drawable for its own mesh and pixel programs: each geometry of the level
//! Solid draws with its two data blocks as the file stores them, its material's constants and
//! textures, and what the editor fills of the buffers the game fills when it runs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use crate::state::gta6_weapon_parts::Part;
use or_cli::{Gta6Fed as Fed, Gta6Feed as Filled, Gta6ShadingPass, Gta6Stage as Stage};
use or_io::gta5::shaders::spirv_pack::ConstantBuffer;
use or_io::gta6::headerless::{Drawable, Geometry, Model, ParameterValue, Shader};
use or_io::hash::string_hash_str;
use or_renderer::game_shaders::mesh::Image;
use or_renderer::game_shaders::meshlets::{Feed, FrameFeed, MeshletSurface, ROW, VERTICES};

use super::gta6_layers::Material;
use crate::state::gta6_resource::{drawable_of, effect_name};
use crate::state::gta6_shaders::layer_index::{self as gta6_layer_index, Index};
use crate::state::{gta6_shaders, AppState, DocPayload};

/// The words a buffer read by address states before its first element: its element size, then
/// dwords of 32 bits read as unsigned numbers.
const DWORDS: u32 = (4 << 8) | 32;

/// Whether a geometry of the drawable last made into surfaces still awaited its programs.
static AWAITED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the drawable [`meshlets`] last read still awaits the translation of a program: a
/// picture taken then lacks what that program draws.
pub(crate) fn awaits_programs() -> bool {
    AWAITED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The effect of the geometry a windscreen's wipers clear.
const WIPER_MASK: &str = "windshield_wipermask";

/// The effects whose own passes were last handed to the device, and those a device was lost
/// under: such an effect draws as Material until the program is started again.
type Under = (Vec<u32>, BTreeSet<u32>);
static UNDER: Mutex<Under> = Mutex::new((Vec::new(), BTreeSet::new()));

fn lose((drawing, lost): &mut Under) {
    lost.extend(drawing.drain(..));
}

/// Keep the effects last handed to the device from one made after it: the device was lost
/// while it drew them.
pub(crate) fn device_lost() {
    lose(&mut UNDER.lock().unwrap_or_else(|p| p.into_inner()));
}

/// The active GTA VI drawable drawn by its own programs.
pub(crate) struct Meshlets {
    pub surfaces: Vec<MeshletSurface>,
    /// Each surface's place among the meshes the model view draws, and its effect's name.
    pub of: Vec<(usize, String)>,
    /// The bindings only the game fills, which the editor leaves at nought.
    pub zeroed: usize,
    /// The geometries its programs do not draw, each by its place among the meshes the model
    /// view draws, and why the first is not: they draw as Material in the same frame.
    pub rest: Vec<usize>,
    pub why: Option<String>,
    /// Whether a worker still decodes a map of its: the surfaces bind the blank texel there.
    pub decoding: bool,
}

fn bytes_of(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// `bytes` after the header a buffer read by address states, where the binding has one.
pub(super) fn headed(header: Option<u32>, bytes: &[u8]) -> Vec<u8> {
    let mut out = match header {
        Some(stride) => bytes_of(&[stride, DWORDS, 0, 0]),
        None => Vec::new(),
    };
    out.extend_from_slice(bytes);
    out
}

/// Whether `name` is the layout's name of the parameter a drawable states by `hash`: `0x` and
/// the hash, or a name that hashes to it.
fn names(name: &str, hash: u32) -> bool {
    name.eq_ignore_ascii_case(&format!("0x{hash:08X}")) || string_hash_str(name) == hash
}

/// The bytes of a material's constant buffer: each constant the shader sets, at the place the
/// layout gives the variable of its hash.
fn material_bytes(layout: &ConstantBuffer, shader: &Shader) -> Vec<u8> {
    let mut bytes = vec![0; layout.size as usize];
    for parameter in &shader.parameters {
        let ParameterValue::Constant { words, .. } = &parameter.value else {
            continue;
        };
        let Some(variable) = (layout.variables.iter()).find(|v| names(&v.name, parameter.hash))
        else {
            continue;
        };
        let value = bytes_of(words);
        let at = variable.offset as usize;
        let end = (at + value.len()).min(bytes.len());
        if at < end {
            bytes[at..end].copy_from_slice(&value[..end - at]);
        }
    }
    bytes
}

/// The heap a pass picks its textures from: number `i` picks entry `i + 1`, and entry nought is
/// a white texel, which every number the editor leaves at nought picks. `texture` finds the image
/// of a texture parameter by its hash.
fn heap(
    pass: &Gta6ShadingPass,
    texture: &mut dyn FnMut(u32) -> Option<Arc<Image>>,
) -> Vec<Option<Arc<Image>>> {
    let numbered = || pass.mesh.textures.iter().chain(&pass.pixel.textures);
    let last = numbered().map(|(number, _)| *number).max();
    let mut images = vec![None; last.map_or(1, |last| last as usize + 2)];
    for (number, hash) in numbered() {
        let entry = &mut images[*number as usize + 1];
        if entry.is_none() {
            *entry = texture(*hash).or_else(|| neutral(*hash));
        }
    }
    images
}

/// The bytes of decoded maps kept between models, past which they are all let go.
const DECODED_BYTES: usize = 1 << 30;

/// A map as far as it is decoded: nothing while a worker decodes it.
type Decoding = Arc<std::sync::Mutex<Option<Option<Arc<Image>>>>>;

/// The first level of the texture of `key`, decoded once a session, on a worker: a frame never
/// waits for a map, and a model opened again, or another that wears the same maps, decodes
/// nothing. `Err` while the worker decodes it; `stored` gives the level as its pack stores it.
// ponytail: past the cap every map is let go at once; let go the least lately used when a
// session that opens many models shows the decode again.
pub(super) fn decoded(
    key: u64,
    stored: impl FnOnce() -> Option<super::gta6_maps::Stored>,
) -> Result<Option<Arc<Image>>, ()> {
    use std::collections::HashMap;
    static DECODED: std::sync::Mutex<Option<HashMap<u64, Decoding>>> = std::sync::Mutex::new(None);
    let mut guard = DECODED.lock().unwrap_or_else(|p| p.into_inner());
    let kept = guard.get_or_insert_with(HashMap::new);
    if let Some(slot) = kept.get(&key) {
        return slot
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or(());
    }
    // A map no pack read so far holds is asked for again: its pack may be read by then.
    let Some(stored) = stored() else {
        return Ok(None);
    };
    let bytes = |slot: &Decoding| match &*slot.lock().unwrap_or_else(|p| p.into_inner()) {
        Some(Some(image)) => image.rgba.len(),
        _ => 0,
    };
    if kept.values().map(bytes).sum::<usize>() > DECODED_BYTES {
        kept.clear();
    }
    let slot = Decoding::default();
    kept.insert(key, Arc::clone(&slot));
    drop(guard);
    super::gta6_maps::decode(move || {
        struct Settle(Decoding);
        impl Drop for Settle {
            fn drop(&mut self) {
                let mut guard = self.0.lock().unwrap_or_else(|p| p.into_inner());
                if guard.is_none() {
                    *guard = Some(None);
                }
            }
        }
        let guard = Settle(slot);
        let image = stored.decode().map(Arc::new);
        *guard.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(image);
    });
    Err(())
}

/// Whether no worker still decodes the map of any of `keys`; none is started.
pub(crate) fn all_in(keys: &[u64]) -> bool {
    keys.iter().all(|key| decoded(*key, || None).is_ok())
}

/// The texel a map no pack holds is read as, where a white one is not neutral: a normal map
/// bends no normal (a program takes the square root of what its two channels leave of one), and
/// a specular map states no metal (a program keeps one less its red of the diffuse colour).
// One image of each a session: a scene reads a texture by the image it is, and binds this one once.
fn neutral(hash: u32) -> Option<Arc<Image>> {
    static NEUTRAL: std::sync::OnceLock<[Arc<Image>; 2]> = std::sync::OnceLock::new();
    let texel = |rgba: Vec<u8>| {
        Arc::new(Image {
            width: 1,
            height: 1,
            rgba,
            srgb: false,
        })
    };
    // ⚠ A weapon's wear map is no black: under 3 of 255 in its blue the program writes no colour
    // at all, which draws the part a black mirror. A half is the blue that leaves a layer as it is.
    static WEAR: std::sync::OnceLock<Arc<Image>> = std::sync::OnceLock::new();
    let [bump, specular] =
        NEUTRAL.get_or_init(|| [texel(vec![128, 128, 255, 255]), texel(vec![0, 0, 0, 255])]);
    match hash {
        h if h == string_hash_str("BumpTex") || h == VEHICLE_BUMP => Some(Arc::clone(bump)),
        h if h == WEAPON_WEAR => Some(Arc::clone(WEAR.get_or_init(|| texel(vec![0, 0, 128, 255])))),
        // A part with no map of layer numbers is all its first layer: the blank white entry is its last.
        h if h == string_hash_str("SpecularTex") || h == MATERIAL_ID => Some(Arc::clone(specular)),
        _ => None,
    }
}

/// A weapon part's wear map, which the files name by this hash alone.
const WEAPON_WEAR: u32 = 0x739E_3D0D;

/// A weapon part's map of layer numbers, `MaterialId`.
const MATERIAL_ID: u32 = 0x8ADB_8480;

/// The normal map of a vehicle's paint, which the files name by this hash alone.
const VEHICLE_BUMP: u32 = 0x84C6_9350;

/// The type field of a two-dimensional image's descriptor.
const IMAGE_2D: u32 = 9;

/// The dwords of `heap` as the console states an image: eight an entry, the width less one in
/// the top two bits of the second dword and the low fourteen of the third, the height less one
/// above them, and the type in the top four bits of the fourth; one level. An entry of `rows`
/// no image fills states the row of blank texels bound there: a program that loads a palette's
/// texel at a row times the width counts the rows from the size, and none takes it past the end.
fn heap_words(heap: &[Option<Arc<Image>>], rows: &[u32]) -> Vec<u8> {
    let mut words = Vec::with_capacity(heap.len() * 8);
    for (entry, image) in (0u32..).zip(heap) {
        let is_row = rows.contains(&entry);
        let blank = match is_row {
            true => (ROW, 1),
            false => (1, 1),
        };
        let (width, height) = image.as_ref().map_or(blank, |i| match is_row {
            true => (i.width.saturating_mul(i.height).max(1), 1),
            false => (i.width, i.height),
        });
        let (w, h) = (width.max(1) - 1, height.max(1) - 1);
        let size = ((w >> 2) & 0x3FFF) | ((h & 0x3FFF) << 14);
        words.extend([0, (w & 3) << 30, size, IMAGE_2D << 28, 0, 0, 0, 0]);
    }
    bytes_of(&words)
}

/// The heap entries a pass reads as a row of texels: number `i` picks entry `i + 1`.
fn rows_of(pass: &Gta6ShadingPass) -> Vec<u32> {
    let numbers = pass.mesh.rows.iter().chain(&pass.pixel.rows);
    numbers.map(|number| number + 1).collect()
}

/// One record of texture-coordinate transforms that moves nothing: rows 0 to 3 give u back
/// (`1 * u + 0 * v + 0`) and rows 4 to 7 give v.
fn uv_transforms() -> [u32; 24] {
    let mut floats = [0f32; 24];
    for pair in 0..4 {
        floats[3 * pair] = 1.0;
        floats[3 * (4 + pair) + 1] = 1.0;
    }
    floats.map(f32::to_bits)
}

/// The entries of a table whose buffers a stage binds as one buffer of dwords.
const TABLE_ENTRIES: usize = 256;

/// A table's buffers as the one buffer a stage reads them from: the dword each entry's buffer
/// starts at, then the buffers. Every entry starts at the same run of noughts past the starts.
fn empty_table() -> Vec<u32> {
    let mut words = vec![TABLE_ENTRIES as u32; TABLE_ENTRIES];
    words.extend([0; 8]);
    words
}

/// The matrices a buffer of them is filled with: a skeleton has at most as many bones.
const MATRICES: usize = 256;

/// What fills each binding of `stage` for `geometry` drawn with `shader`, its textures picked
/// from `heap`, with `record` as the record its material's numbers head. Also how many
/// bindings are left at nought.
fn feeds(
    stage: &Stage,
    geometry: &Geometry,
    shader: &Shader,
    heap: &[Option<Arc<Image>>],
    rows: &[u32],
    record: Option<&[u32]>,
    out: &mut BTreeMap<(u32, u32), Feed>,
) -> usize {
    let mut zeroed = 0;
    for Fed {
        group,
        binding,
        feed,
        header,
    } in &stage.feeds
    {
        let filled = match feed {
            Filled::VertexData => Feed::Bytes(headed(*header, &geometry.vertex_data)),
            Filled::Meshlets => Feed::Bytes(headed(*header, &geometry.index_data)),
            Filled::View(layout) => Feed::View {
                bytes: vec![0; layout.size as usize],
                view_proj: (layout.variables.iter())
                    .find(|v| v.name == "gViewProj")
                    .map(|v| v.offset as usize),
            },
            Filled::Material(layout) => Feed::Bytes(material_bytes(layout, shader)),
            // Every bone at rest, or the object where it stands, now and the frame before.
            Filled::Placement => {
                let identity = glam::Mat4::IDENTITY.to_cols_array();
                let each: Vec<u8> = identity.iter().flat_map(|f| f.to_le_bytes()).collect();
                Feed::Bytes(headed(*header, &each.repeat(MATRICES)))
            }
            Filled::UvTransforms => Feed::Bytes(headed(
                *header,
                &bytes_of(&uv_transforms()).repeat(MATRICES),
            )),
            Filled::Bones => {
                let rest = [1f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
                let each: Vec<u8> = rest.iter().flat_map(|f| f.to_le_bytes()).collect();
                Feed::Bytes(headed(*header, &each.repeat(MATRICES)))
            }
            Filled::Instance => {
                let mut floats = [0f32; 72];
                for row in 0..3 {
                    floats[4 + 4 * row] = 1.0;
                }
                let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
                Feed::Bytes(headed(*header, &bytes))
            }
            Filled::InstanceRecords => Feed::Bytes(headed(
                *header,
                &super::gta6_instances::records(super::gta6_instances::IN_PLACE[0]),
            )),
            Filled::Numbers => {
                let last = stage.textures.iter().map(|(number, _)| *number).max();
                let mut words = vec![0u32; last.map_or(0, |last| last as usize + 1)];
                for (number, _) in &stage.textures {
                    words[*number as usize] = number + 1;
                }
                Feed::Bytes(headed(*header, &bytes_of(&words)))
            }
            // Entry nought is the blank one: number `i` picks entry `i + 1`.
            Filled::Listed(listed) => {
                let last = listed.iter().map(|(dword, _)| *dword).max();
                let mut words = vec![0u32; last.map_or(0, |last| last as usize + 1)];
                let aid = or_renderer::game_shaders::meshlets::record_aid();
                if let Some(record) = aid.as_deref().or(record) {
                    words.resize(words.len().max(record.len()), 0);
                    words[..record.len()].copy_from_slice(record);
                }
                for (dword, number) in listed {
                    words[*dword as usize] = number + 1;
                }
                Feed::Bytes(headed(*header, &bytes_of(&words)))
            }
            Filled::Heap { .. } => Feed::Textures(heap.to_vec()),
            Filled::Blank | Filled::White => Feed::Textures(vec![None]),
            Filled::Stated(bytes) => Feed::Bytes(headed(*header, bytes)),
            Filled::Frame(frame) => Feed::Frame(frame_feed(*frame)),
            Filled::HeapWords => Feed::Bytes(heap_words(heap, rows)),
            Filled::Texture(number) => {
                Feed::Textures(vec![heap.get(*number as usize + 1).cloned().flatten()])
            }
            // ⚠ A buffer read by address states its element size and its format before its
            // first element, whatever fills it: a stage divides by what the format states, and
            // with both at nought a vehicle's skinned stage left every vertex at the origin.
            Filled::Zero(game) => {
                zeroed += usize::from(game.is_some());
                match header {
                    Some(_) => Feed::Bytes(headed(*header, &[])),
                    None => continue,
                }
            }
            Filled::HeapBuffers => Feed::Bytes(bytes_of(&empty_table())),
            Filled::Sampler => continue,
            Filled::Terrain(part) => match super::gta6_terrain::feed(*part, *header) {
                Some(feed) => feed,
                None => continue,
            },
            // A ped's component: `super::gta6_ped::fill` feeds them from the drawable's join.
            Filled::PedComponent | Filled::PedTexture(_) => continue,
            // Fed by `game_textures` from the install's texture archive.
            Filled::GameTexture(_) => continue,
            // At rest; `super::gta6_ped::fill_skin` feeds a ped's from the loaded skin tones.
            Filled::SkinTones => Feed::Bytes(headed(
                *header,
                &or_cli::gta6_ped_skin::SkinToneRecord::AT_REST.bytes(),
            )),
            Filled::ObjectData => Feed::Bytes(headed(
                *header,
                &or_cli::gta6_ped_layers::object_data_at_rest(),
            )),
        };
        out.insert((*group, *binding), filled);
    }
    zeroed
}

/// What the renderer fills a binding with that the binder says the frame fills.
pub(super) fn frame_feed(frame: or_cli::Gta6Frame) -> FrameFeed {
    use or_cli::Gta6Frame as Frame;
    match frame {
        Frame::DirectionalLight => FrameFeed::DirectionalLight,
        Frame::AmbientMap => FrameFeed::AmbientMap,
        Frame::ViewLighting => FrameFeed::ViewLighting,
        Frame::EnvironmentFit => FrameFeed::EnvironmentFit,
        Frame::ProbeRadiance => FrameFeed::ProbeRadiance,
        Frame::ProbeVisibility => FrameFeed::ProbeVisibility,
        Frame::Target(at) => FrameFeed::Target(at),
        Frame::Depth => FrameFeed::Depth,
        Frame::SunMask => FrameFeed::SunMask,
        Frame::ViewRecord => FrameFeed::ViewRecord,
        Frame::Falloff => FrameFeed::Falloff,
        Frame::AroundMatte => FrameFeed::AroundMatte,
        Frame::AroundGloss => FrameFeed::AroundGloss,
        Frame::AroundGlossUnder => FrameFeed::AroundGlossUnder,
        Frame::NoLights => FrameFeed::NoLights,
        Frame::Kept(hash) => FrameFeed::Kept(hash),
        Frame::Compared(hash) => FrameFeed::Compared(hash),
    }
}

/// Whether `pass` reads a record a material's texture numbers head.
fn reads_a_record(pass: &Gta6ShadingPass) -> bool {
    let mut feeds = pass.mesh.feeds.iter().chain(&pass.pixel.feeds);
    feeds.any(|fed| matches!(fed.feed, Filled::Listed(_)))
}

/// The record of the layered material `worn`, its layers' textures added to `heap`: `tile` finds
/// the image of one by its key, and one it does not find is the blank entry.
// ponytail: the game numbers a default texture where a layer names none, which is not read yet;
// such a layer takes the blank entry.
fn record_of(
    worn: &(Arc<Index>, Material),
    heap: &mut Vec<Option<Arc<Image>>>,
    tile: &mut dyn FnMut(u64) -> Option<Arc<Image>>,
) -> Vec<u32> {
    let mut numbers = BTreeMap::new();
    // A record numbers a layer's seven textures in turn: the tile's map, the tile's normal, then
    // five more. A tile's map or normal no pack holds takes a texel that leaves the layer as its
    // rows state it, and not the blank white one, which is the light shade of a full metal.
    // A stand-in map's blue is the metal share its layer states as a float.
    let draft = super::gta6_layers::record(&worn.1, &worn.0.layered, &mut |_| 0);
    let mut asked = 0usize;
    let mut stand_ins: BTreeMap<(bool, u8), u32> = BTreeMap::new();
    // A pass binds an entry for every texture a record can number, so the room never runs out
    // for one material; it is held to all the same, as what the pass bound.
    let room = heap.len() + or_cli::GTA6_LAYER_TILE_ENTRIES as usize;
    super::gta6_layers::record(&worn.1, &worn.0.layered, &mut |key| {
        let (layer, place) = (asked / 7, asked % 7);
        asked += 1;
        let held = match key {
            0 => None,
            key => match numbers.get(&key) {
                Some(number) => Some(*number),
                None if heap.len() >= room => None,
                None => tile(key).map(|image| {
                    heap.push(Some(image));
                    let number = heap.len() as u32 - 1;
                    numbers.insert(key, number);
                    number
                }),
            },
        };
        match (held, place) {
            (Some(number), _) => number,
            (None, 0 | 1) => {
                let metal = (255.0 * super::gta6_layers::metal_share(&draft, layer)).round() as u8;
                let which = (place == 1, if place == 1 { 0 } else { metal });
                let entry = stand_ins.get(&which).copied();
                entry
                    .or_else(|| {
                        (heap.len() < room).then(|| {
                            heap.push(Some(tile_stand_in(which.0, which.1)));
                            stand_ins.insert(which, heap.len() as u32 - 1);
                            heap.len() as u32 - 1
                        })
                    })
                    .unwrap_or(0)
            }
            (None, _) => 0,
        }
    })
}

/// The texel a layer's tile takes where no pack holds its map, or its normal.
// ponytail: an estimate. A tile's map is its roughness in red, which of the layer's three shades
// in green (a half is the colour itself) and its metal share in blue: this one is a mid roughness
// of the colour itself, of the metal share `metal`. Where the textures live is not found.
fn tile_stand_in(normal: bool, metal: u8) -> Arc<Image> {
    let rgba = match normal {
        true => vec![128, 128, 255, 255],
        false => vec![128, 128, metal, 255],
    };
    Arc::new(Image {
        width: 1,
        height: 1,
        rgba,
        srgb: false,
    })
}

/// The primitives of the largest of the first `meshlets` meshlets of a geometry's index data:
/// a meshlet's record is sixteen bytes from the twelfth on, and its first dword holds the
/// vertices less one in its low seven bits and the primitives less one in the seven above.
/// `None` where the data ends before a record.
fn largest_meshlet(index_data: &[u8], meshlets: u32) -> Option<u32> {
    let primitives = |meshlet: usize| {
        let record = index_data.get(12 + 16 * meshlet..)?.first_chunk::<4>()?;
        Some(((u32::from_le_bytes(*record) >> 7) & 0x7F) + 1)
    };
    (0..meshlets as usize).try_fold(0, |most, meshlet| Some(most.max(primitives(meshlet)?)))
}

/// The surface of `geometry` drawn by `pass`, and how many of its bindings are left at nought.
/// `worn` is the layered material the drawable wears, and `tile` finds a texture of its layers.
fn surface(
    pass: &Arc<Gta6ShadingPass>,
    geometry: &Geometry,
    shader: &Shader,
    texture: &mut dyn FnMut(u32) -> Option<Arc<Image>>,
    worn: Option<&(Arc<Index>, Material)>,
    tile: &mut dyn FnMut(u64) -> Option<Arc<Image>>,
) -> Option<(MeshletSurface, usize)> {
    // The meshlet count is the low half of the index data's first word.
    let head = geometry.index_data.first_chunk::<4>()?;
    let meshlets = u32::from_le_bytes(*head) & 0xFFFF;
    let mut filled = BTreeMap::new();
    let mut heap = heap(pass, texture);
    // Before a record's textures are pushed: the terrain's defaults are at entries of their own.
    super::gta6_terrain::extend_heap(pass, &mut heap);
    let record = worn.map(|worn| record_of(worn, &mut heap, tile));
    let record = record.as_deref();
    let rows = rows_of(pass);
    let zeroed = feeds(
        &pass.mesh,
        geometry,
        shader,
        &heap,
        &rows,
        record,
        &mut filled,
    ) + feeds(
        &pass.pixel,
        geometry,
        shader,
        &heap,
        &rows,
        record,
        &mut filled,
    );
    let surface = MeshletSurface {
        vertex: Arc::clone(&pass.mesh.module),
        fragment: Arc::clone(&pass.pixel.module),
        feeds: filled,
        meshlets,
        // Data cut short of a record is drawn as a group has threads: nothing of it is lost.
        primitives: largest_meshlet(&geometry.index_data, meshlets).unwrap_or(VERTICES / 3),
        forward: (pass.forward.as_ref()).map(|blend| forward::forward_of(blend, geometry)),
        // ⚠ A terrain cell's own program winds the faces turned to the eye clockwise on the screen.
        two_sided: super::gta6_terrain::reads_a_tile(pass),
    };
    (meshlets > 0).then_some((surface, zeroed))
}

/// Have workers start on every map the active GTA VI drawable's shaders name, before its
/// programs are translated: the two take about as long, and neither waits for the other.
pub(crate) fn start_decoding(state: &AppState) {
    let Some(doc) = state.active_document() else {
        return;
    };
    let DocPayload::Gta6Drawable(resource) = &doc.payload else {
        return;
    };
    let selection = state.selection.selected(doc.id);
    if drawable_of(resource, selection).is_none() {
        return;
    }
    each_shown(state, &mut |drawable, _, _| {
        let shaders = drawable.shaders.iter();
        for key in shaders.flat_map(|shader| shader.texture_keys.iter().flatten()) {
            let _ = decoded(*key, || super::gta6_maps::stored(state, selection, *key));
        }
    });
}

/// The active GTA VI drawable, and the models of its level the view draws.
pub(crate) fn drawn_level(state: &AppState) -> Option<(&Drawable, &[Model])> {
    let doc = state.active_document()?;
    let DocPayload::Gta6Drawable(resource) = &doc.payload else {
        return None;
    };
    let drawable = drawable_of(resource, state.selection.selected(doc.id))?;
    let held = |level: usize| {
        (drawable.levels.get(level))
            .and_then(Option::as_ref)
            .filter(|models| !models.is_empty())
    };
    let models = held(state.preview_scene.lod).or_else(|| held(0))?;
    Some((drawable, models.as_slice()))
}

/// Each geometry the model view draws of `models`, in the order it uploads their meshes: those
/// whose positions read, of the models drawn in the main view.
pub(crate) fn drawn(models: &[Model]) -> impl Iterator<Item = &Geometry> {
    or_io::gta6::headerless::main_view_models(models)
        .flat_map(|model| model.geometries.iter().flatten())
        .filter(|geometry| geometry.positions.is_ok())
}

/// What the active GTA VI drawable's geometries wear: each one's effect with the streams it
/// holds, which its shading pass is picked by. Empty where the document shows no such drawable.
pub(crate) fn worn(state: &AppState) -> Vec<gta6_shaders::Worn> {
    let mut worn = Vec::new();
    each_shown(state, &mut |drawable, models, _| {
        worn.extend(worn_by(drawable, models))
    });
    worn
}

/// The parts drawn beside the active document's own drawable, where a run fitted some: a
/// vehicle's wheels, each on its bone.
static BESIDE: Mutex<Option<Arc<Vec<Part>>>> = Mutex::new(None);

/// Have `parts` drawn beside the own drawable of the document shown from now on, or none.
pub(crate) fn show_beside(parts: Option<Vec<Part>>) {
    *BESIDE.lock().unwrap_or_else(|p| p.into_inner()) = parts.map(Arc::new);
}

/// Whether the view frames the parts beside the document's drawable with it: a ped's parts,
/// which make the figure, and not a vehicle's wheels.
static FRAMED_WHOLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Have the parts [`show_beside`] keeps framed with the document's drawable, or not.
pub(crate) fn frame_beside(whole: bool) {
    FRAMED_WHOLE.store(whole, std::sync::atomic::Ordering::Relaxed);
}

/// The parts [`show_beside`] kept, where the view frames them with the document's drawable.
pub(crate) fn framed_beside() -> Option<Arc<Vec<Part>>> {
    beside().filter(|_| FRAMED_WHOLE.load(std::sync::atomic::Ordering::Relaxed))
}

/// The parts [`show_beside`] kept.
pub(crate) fn beside() -> Option<Arc<Vec<Part>>> {
    BESIDE.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// The models of the level of `drawable` the view draws at `lod`: that level's, else the first's.
fn level_of(drawable: &Drawable, lod: usize) -> Option<&[Model]> {
    let held = |level: usize| {
        (drawable.levels.get(level))
            .and_then(Option::as_ref)
            .filter(|models| !models.is_empty())
    };
    held(lod).or_else(|| held(0)).map(Vec::as_slice)
}

/// What [`each_shown`] hands each drawable to: the drawable, the models of its level, its place.
pub(crate) type Shown<'a> = dyn FnMut(&Drawable, &[Model], [f32; 12]) + 'a;

/// Each drawable the view draws of the active GTA VI document, with the models of its level and
/// where it is placed, a row-major 3x4 matrix: the parts drawn in place of a weapon's own mesh,
/// each on its point, else the document's own drawable where it stands.
pub(crate) fn each_shown(state: &AppState, each: &mut Shown<'_>) {
    let parts =
        (state.active_document()).and_then(|doc| super::gta6_drawable::parts_drawn(state, doc));
    let parts = match parts {
        Some(parts) => parts,
        None => {
            let Some((drawable, models)) = drawn_level(state) else {
                return;
            };
            each(drawable, models, super::gta6_instances::IN_PLACE[0]);
            match beside() {
                Some(parts) => parts,
                None => return,
            }
        }
    };
    for part in parts.iter() {
        let shown = drawable_of(&part.resource, None)
            .and_then(|drawable| Some((drawable, level_of(drawable, state.preview_scene.lod)?)));
        if let Some((drawable, models)) = shown {
            let rows = part.place.transpose().to_cols_array();
            let mut placement = [0.0; 12];
            placement.copy_from_slice(&rows[..12]);
            each(drawable, models, placement);
        }
    }
}

/// [`worn`], of the geometries of `models` the view draws of `drawable`.
pub(crate) fn worn_by(drawable: &Drawable, models: &[Model]) -> Vec<gta6_shaders::Worn> {
    let worn = |geometry: &Geometry| {
        let shader = drawable.shaders.get(usize::from(geometry.shader))?;
        let held = or_cli::gta6_held_streams(&geometry.vertex_data);
        Some((shader.name_hash, held))
    };
    drawn(models).filter_map(worn).collect()
}

/// The active GTA VI drawable for its own mesh and pixel programs. `None` where the document
/// shows none; `Err` says why all of it draws as Material: the first geometry whose effect has
/// no pass the renderer can be handed, with the effect's name.
pub(crate) fn meshlets(state: &AppState) -> Option<Result<Meshlets, String>> {
    drawn_level(state)?;
    let selection = state.selection.selected(state.active_document()?.id);
    let stored = |key: u64| super::gta6_maps::stored(state, selection, key);
    let lost = UNDER.lock().unwrap_or_else(|p| p.into_inner()).1.clone();
    AWAITED.store(false, std::sync::atomic::Ordering::Relaxed);
    // Every drawable shown, its meshes numbered after those of the ones before it.
    let mut merged: Option<Option<(Meshlets, Vec<u32>)>> = None;
    let mut before = 0;
    each_shown(state, &mut |drawable, models, placement| {
        let name = drawable.name.as_str();
        let sources = Sources {
            shading: &gta6_shaders::shading,
            map: &|key| decoded(key, || stored(key)),
            layered: &|| gta6_layer_index::worn_as(state, name, true),
            lost: &lost,
            ped: &|| crate::state::gta6_shaders::ped_assets::worn(state, name),
            tile: &|| crate::state::gta6_shaders::terrain_tile::worn(state),
            game_texture: &|name| crate::state::gta6_shaders::global_textures::worn(state, name),
            skin_tones: &|| crate::state::gta6_shaders::ped_assets::skin_tones::worn(state),
        };
        let made = meshlets_of(drawable, models, &sources, placement).map(|(mut made, effects)| {
            made.of.iter_mut().for_each(|(mesh, _)| *mesh += before);
            made.rest.iter_mut().for_each(|mesh| *mesh += before);
            (made, effects)
        });
        before += drawn(models).count();
        merged = Some(match (merged.take(), made) {
            (None, made) => made,
            (Some(Some((mut all, mut effects))), Some((made, more))) => {
                all.surfaces.extend(made.surfaces);
                all.of.extend(made.of);
                all.rest.extend(made.rest);
                all.zeroed += made.zeroed;
                all.why = all.why.or(made.why);
                all.decoding |= made.decoding;
                effects.extend(more);
                Some((all, effects))
            }
            _ => None,
        });
    });
    let (mut out, effects) = merged??;
    UNDER.lock().unwrap_or_else(|p| p.into_inner()).0 = effects;
    match (out.surfaces.is_empty(), out.why.take()) {
        (true, Some(why)) => Some(Err(why)),
        (true, None) => None,
        (false, why) => {
            out.why = why;
            Some(Ok(out))
        }
    }
}

/// What the surfaces of a drawable are made from besides the drawable.
pub(crate) struct Sources<'s> {
    /// The pass that draws a geometry of this vertex data with the effect of this hash
    /// ([`gta6_shaders::shading`]).
    pub shading: &'s dyn Fn(u32, &[u8]) -> gta6_shaders::Shading,
    /// The map of a key, decoded; `Err` while a worker decodes it.
    pub map: &'s dyn Fn(u64) -> Result<Option<Arc<Image>>, ()>,
    /// The layered material the drawable wears, asked for by the first pass that reads a record.
    pub layered: &'s dyn Fn() -> Option<(Arc<Index>, Material)>,
    /// The effects a device was lost under.
    pub lost: &'s BTreeSet<u32>,
    /// What the drawable joins to as a ped's part, asked for by the first pass fed of a component.
    pub ped: &'s dyn Fn() -> Option<crate::state::gta6_shaders::ped_assets::Worn>,
    /// The terrain tile the drawable is a cell of, asked for by the first pass fed of a tile's.
    pub tile: &'s dyn Fn() -> Option<Arc<crate::state::gta6_shaders::terrain_tile::Tile>>,
    /// The slices of the game's own texture of a name; `Err` while a worker reads it.
    pub game_texture: &'s dyn Fn(u32) -> Result<Option<GameSlices>, ()>,
    /// The install's skin tones, asked for by the first pass that reads the table of their
    /// records; `Err` while a worker reads them.
    pub skin_tones: &'s dyn Fn() -> Result<Option<Arc<SkinTones>>, ()>,
}

type SkinTones = or_io::gta6::skin_tones::SkinTones;

type GameSlices = crate::state::gta6_shaders::global_textures::Slices;

/// Feed each binding of `pass` the game binds a texture of its own dictionaries to with that
/// texture from `found`, a volume; one still read sets `decoding`, and one no dictionary holds is
/// left at nought.
fn game_textures(
    pass: &Gta6ShadingPass,
    found: &dyn Fn(u32) -> Result<Option<GameSlices>, ()>,
    decoding: &std::cell::Cell<bool>,
    feeds: &mut BTreeMap<(u32, u32), Feed>,
) {
    for fed in pass.mesh.feeds.iter().chain(&pass.pixel.feeds) {
        let Filled::GameTexture(name) = fed.feed else {
            continue;
        };
        match found(name) {
            Ok(Some(volume)) => {
                feeds.insert((fed.group, fed.binding), Feed::Volume(volume));
            }
            Ok(None) => {}
            Err(()) => decoding.set(true),
        }
    }
}

/// Have `surface`, drawn by `pass`, stand where `placement` puts it, a row-major 3x4 matrix: its
/// object's matrix and each bone's at rest are that one. A surface in place is left as it is.
fn stand(pass: &Gta6ShadingPass, surface: &mut MeshletSurface, placement: [f32; 12]) {
    if placement == super::gta6_instances::IN_PLACE[0] {
        return;
    }
    let mut rows = [0f32; 16];
    rows[..12].copy_from_slice(&placement);
    rows[15] = 1.0;
    let whole = glam::Mat4::from_cols_array(&rows)
        .transpose()
        .to_cols_array();
    let bytes = |floats: &[f32]| -> Vec<u8> {
        let each: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        each.repeat(MATRICES)
    };
    // A stage that reads the object's matrix is placed by it alone: its bones stay at rest under it.
    let feeds = || pass.mesh.feeds.iter().chain(&pass.pixel.feeds);
    // A stage that places its instances by their records is placed by those alone.
    if feeds().any(|fed| fed.feed == Filled::InstanceRecords) {
        return;
    }
    let by_object = feeds().any(|fed| fed.feed == Filled::Placement);
    for fed in feeds() {
        let stood = match fed.feed {
            Filled::Placement => bytes(&whole),
            Filled::Bones if !by_object => bytes(&placement),
            _ => continue,
        };
        let stood = Feed::Bytes(headed(fed.header, &stood));
        surface.feeds.insert((fed.group, fed.binding), stood);
    }
}

/// The typed `u32` bone-index remap table a skinned ped mesh stage indexes by vertex bone index
/// when its draw-word remap offset is zero (`cb4_[7].y != 0xFFFF_FFFF`). Leaving it empty causes
/// bounds-checked storage loads to return 0 and collapse every vertex onto bone 0.
const BONE_REMAP: u32 = 0x0D29_BC56;

/// Apply `pose`'s per-palette bone skinning matrices to every `Filled::Bones` binding of `surface`,
/// and bind an identity remap table (`0..matrices`) to `BONE_REMAP` so vertex bone indices reach
/// their palette slots directly.
fn pose_surface(
    pass: &Gta6ShadingPass,
    surface: &mut MeshletSurface,
    drawable: &Drawable,
    model: &Model,
    pose: &super::gta6_ped_pose::PedPose,
) {
    let feeds = || pass.mesh.feeds.iter().chain(&pass.pixel.feeds);
    if !feeds().any(|fed| fed.feed == Filled::Bones) {
        return;
    }
    let matrices = match &model.palette {
        Ok(or_io::gta6::headerless::Palette::Hashes(hashes)) => MATRICES.max(hashes.len()),
        _ => MATRICES,
    };
    let bone_bytes = pose.palette_bytes(drawable, model, matrices);
    let remap_words: Vec<u32> = (0..matrices as u32).collect();
    let remap_bytes = bytes_of(&remap_words);
    for fed in feeds() {
        match fed.feed {
            Filled::Bones => {
                let filled = Feed::Bytes(headed(fed.header, &bone_bytes));
                surface.feeds.insert((fed.group, fed.binding), filled);
            }
            Filled::Zero(Some(BONE_REMAP)) => {
                let filled = Feed::Bytes(headed(fed.header, &remap_bytes));
                surface.feeds.insert((fed.group, fed.binding), filled);
            }
            _ => {}
        }
    }
}

/// Pack the part feeds of each stage buffer merged to fit a device budget into one buffer at
/// `merged.at`, matching `or_shader_front::rdna_bind::budget::within`.
fn merge_feeds(merged: &[or_cli::Gta6MergedBuffer], feeds: &mut BTreeMap<(u32, u32), Feed>) {
    for group in merged {
        let mut parts: Vec<Option<Feed>> = group
            .parts
            .iter()
            .map(|part| feeds.remove(&part.was))
            .collect();
        let combined = match group.listed {
            None => {
                let total = group
                    .parts
                    .iter()
                    .map(|p| (p.offset + p.bytes) as usize)
                    .max()
                    .unwrap_or(0);
                let mut whole = vec![0u8; total];
                let mut view_proj: Option<Option<usize>> = None;
                for (part, feed) in group.parts.iter().zip(parts.drain(..)) {
                    let raw = match feed {
                        Some(Feed::Bytes(bytes)) => bytes,
                        Some(Feed::View {
                            bytes,
                            view_proj: at,
                        }) => {
                            let shifted = at.map(|offset| part.offset as usize + offset);
                            view_proj = Some(view_proj.flatten().or(shifted));
                            bytes
                        }
                        _ => continue,
                    };
                    let start = part.offset as usize;
                    let copy = raw.len().min(part.bytes as usize);
                    whole[start..start + copy].copy_from_slice(&raw[..copy]);
                }
                match view_proj {
                    Some(view_proj) => Feed::View {
                        bytes: whole,
                        view_proj,
                    },
                    None => Feed::Bytes(whole),
                }
            }
            Some(element) => {
                let stride = (element as usize).max(4);
                let mut chunks: Vec<Vec<u8>> = Vec::with_capacity(parts.len());
                for feed in parts.drain(..) {
                    let mut raw = match feed {
                        Some(Feed::Bytes(bytes) | Feed::View { bytes, .. }) => bytes,
                        _ => Vec::new(),
                    };
                    let padded = raw.len().max(stride).next_multiple_of(stride);
                    raw.resize(padded, 0);
                    chunks.push(raw);
                }
                let header_elems = chunks.len() + 1;
                let total_bytes: usize =
                    header_elems * stride + chunks.iter().map(Vec::len).sum::<usize>();
                let mut whole = vec![0u8; total_bytes];
                let mut next = header_elems as u32;
                for (slot, chunk) in chunks.iter().enumerate() {
                    let at = slot * stride;
                    whole[at..at + 4].copy_from_slice(&next.to_le_bytes());
                    next += (chunk.len() / stride) as u32;
                }
                let end_at = chunks.len() * stride;
                whole[end_at..end_at + 4].copy_from_slice(&next.to_le_bytes());
                let mut cursor = header_elems * stride;
                for chunk in chunks {
                    whole[cursor..cursor + chunk.len()].copy_from_slice(&chunk);
                    cursor += chunk.len();
                }
                Feed::Bytes(whole)
            }
        };
        feeds.insert(group.at, combined);
    }
}

/// The geometries of `models` the view draws of `drawable` as surfaces of their own passes, with
/// `why` the first that is none is not, and the effects they draw with. `None` where a geometry
/// names a shader the drawable does not list.
// ⚠ A geometry's pass is asked for by its own vertex data, which is what [`worn_by`] reads the
// streams it asked a job for from: another geometry's would hand it a pass it cannot draw by.
pub(crate) fn meshlets_of(
    drawable: &Drawable,
    models: &[Model],
    from: &Sources<'_>,
    placement: [f32; 12],
) -> Option<(Meshlets, Vec<u32>)> {
    let mut out = Meshlets {
        surfaces: Vec::new(),
        of: Vec::new(),
        zeroed: 0,
        rest: Vec::new(),
        why: None,
        decoding: false,
    };
    let decoding = std::cell::Cell::new(false);
    // The layered material the drawable wears, asked for by the first pass that reads a record.
    let mut worn: Option<Option<(Arc<Index>, Material)>> = None;
    let mut ped = None;
    let mut terrain_tile = None;
    let mut skin_tones: Option<Option<Arc<SkinTones>>> = None;
    let map = |key: u64| {
        (from.map)(key).unwrap_or_else(|()| {
            decoding.set(true);
            None
        })
    };
    let mut tile = map;
    let mut effects = Vec::new();
    let active_pose = super::gta6_ped_pose::active();
    let geometries = or_io::gta6::headerless::main_view_models(models)
        .flat_map(|model| {
            model
                .geometries
                .iter()
                .flatten()
                .filter(|geometry| geometry.positions.is_ok())
                .map(move |geometry| (model, geometry))
        })
        .enumerate();
    for (mesh, (model, geometry)) in geometries {
        let shader = drawable.shaders.get(usize::from(geometry.shader))?;
        let effect = effect_name(shader.name_hash);
        // A windscreen's wiper mask is what the glass's program reads, and no surface of its own.
        if effect.eq_ignore_ascii_case(WIPER_MASK) {
            continue;
        }
        let pass = match (from.shading)(shader.name_hash, &geometry.vertex_data) {
            _ if from.lost.contains(&shader.name_hash) => Err(tr!(
                "{effect}: the graphics device was lost while its own passes drew, so it draws as Material until OpenRage is started again",
                effect = effect,
            )),
            Some(Ok(pass)) => Ok(pass),
            Some(Err(why)) => Err(format!("{effect}: {why}")),
            None => {
                AWAITED.store(true, std::sync::atomic::Ordering::Relaxed);
                Err(tr!(
                    "{effect}: its programs are not translated yet",
                    effect = effect,
                ))
            }
        };
        let pass = &match pass {
            Ok(pass) => pass,
            Err(why) => {
                out.rest.push(mesh);
                out.why.get_or_insert(why);
                continue;
            }
        };
        let mut texture = |hash: u32| {
            let slot = (shader.parameters.iter()).find_map(|p| match p.value {
                ParameterValue::Texture { slot } if p.hash == hash => Some(slot),
                _ => None,
            })?;
            map((*shader.texture_keys.get(usize::from(slot))?)?)
        };
        let worn = match reads_a_record(pass) {
            true => worn.get_or_insert_with(|| (from.layered)()).as_ref(),
            false => None,
        };
        let mut drawn = surface(pass, geometry, shader, &mut texture, worn, &mut tile);
        if let Some((surface, _)) = drawn.as_mut() {
            game_textures(pass, from.game_texture, &decoding, &mut surface.feeds);
            super::gta6_paint::fill(pass, &drawable.name, &mut surface.feeds);
            let stages = || pass.mesh.feeds.iter().chain(&pass.pixel.feeds);
            if stages().any(|fed| fed.feed == Filled::SkinTones) {
                let tones = skin_tones.get_or_insert_with(|| {
                    (from.skin_tones)().unwrap_or_else(|()| {
                        decoding.set(true);
                        None
                    })
                });
                super::gta6_ped::fill_skin(pass, tones.as_deref(), &mut surface.feeds);
            }
            let joined = super::gta6_ped::joined_for(pass, &mut ped, from.ped, &decoding);
            let mut ped_map = map;
            // A palette is one of the game's own textures, of one slice, whose rows are colours.
            // ponytail: copied at each prepare; keep the image once peds are shown every frame.
            let mut palette = |name: u32| match (from.game_texture)(name) {
                Ok(Some(volume)) if !volume.half && volume.depth == 1 => Some(Arc::new(Image {
                    width: volume.width,
                    height: volume.height,
                    rgba: volume.texels.clone(),
                    srgb: true,
                })),
                Ok(_) => None,
                Err(()) => {
                    decoding.set(true);
                    None
                }
            };
            super::gta6_ped::fill(pass, joined, &mut ped_map, &mut palette, &mut surface.feeds);
            if super::gta6_terrain::reads_a_tile(pass) {
                let tile = terrain_tile.get_or_insert_with(|| (from.tile)()).clone();
                let mut tile_map = map;
                let feeds = &mut surface.feeds;
                let fed = super::gta6_terrain::fill(pass, tile.as_deref(), &mut tile_map, feeds);
                if let Err(why) = fed {
                    out.rest.push(mesh);
                    out.why.get_or_insert(format!("{effect}: {why}"));
                    continue;
                }
            }
        }
        if let Some((surface, zeroed)) = drawn {
            let mut surface = surface;
            stand(pass, &mut surface, placement);
            if let Some(pose) = active_pose.as_deref() {
                pose_surface(pass, &mut surface, drawable, model, pose);
            }
            for mut surface in super::gta6_instances::placed(pass, surface, &[placement]) {
                merge_feeds(&pass.merged, &mut surface.feeds);
                out.surfaces.push(surface);
                out.of.push((mesh, effect.clone()));
            }
            out.zeroed += zeroed;
            effects.push(shader.name_hash);
        }
        // A forward technique's later passes draw the geometry again after it, in their order.
        let mut later = pass.then.clone();
        while let Some(next) = later {
            if let Some((mut surface, _)) =
                surface(&next, geometry, shader, &mut texture, None, &mut tile)
            {
                if let Some(pose) = active_pose.as_deref() {
                    pose_surface(&next, &mut surface, drawable, model, pose);
                }
                merge_feeds(&next.merged, &mut surface.feeds);
                out.surfaces.push(surface);
                out.of.push((mesh, effect.clone()));
            }
            later = next.then.clone();
        }
    }
    out.decoding = decoding.get();
    Some((out, effects))
}

#[path = "gta6_forward.rs"]
mod forward;

#[cfg(test)]
mod tests {
    use super::*;
    use or_io::gta5::shaders::spirv_pack::Variable;
    use or_io::gta6::headerless::Parameter;

    fn variable(name: &str, offset: u32) -> Variable {
        Variable {
            name: name.to_owned(),
            offset,
            size: 16,
            used: true,
            scalar: "float".to_owned(),
            rows: 1,
            columns: 4,
            elements: 0,
        }
    }

    #[test]
    fn a_constant_lands_where_the_layout_puts_the_variable_of_its_hash() {
        let named = string_hash_str("gSomething");
        let layout = ConstantBuffer {
            name: "material".to_owned(),
            size: 32,
            variables: vec![variable("0x0000ABCD", 16), variable("gSomething", 0)],
        };
        let constant = |hash: u32, words: Vec<u32>| Parameter {
            hash,
            value: ParameterValue::Constant {
                buffer: 0,
                offset: 0,
                words,
            },
        };
        let shader = Shader {
            name_hash: 1,
            texture_keys: Vec::new(),
            parameters: vec![
                constant(0xABCD, vec![1, 2, 3, 4, 5]),
                constant(named, vec![7]),
                // No variable of the layout is of this hash.
                constant(0x1234, vec![9]),
            ],
        };
        let bytes = material_bytes(&layout, &shader);
        // The fifth word of the first constant lies past the buffer and is left out.
        assert_eq!(bytes, bytes_of(&[7, 0, 0, 0, 1, 2, 3, 4]));
        assert_eq!(
            headed(Some(64), &[1, 2]),
            [bytes_of(&[64, DWORDS, 0, 0]), vec![1, 2]].concat()
        );
        assert_eq!(headed(None, &[1, 2]), [1, 2]);
    }

    fn pass(streams: &[u32]) -> Arc<Gta6ShadingPass> {
        let stage = |streams: &[u32]| Stage {
            approximations: Default::default(),
            module: Arc::default(),
            feeds: Vec::new(),
            textures: Vec::new(),
            streams: streams.iter().copied().collect(),
            rows: Vec::new(),
        };
        Arc::new(Gta6ShadingPass {
            mesh: stage(streams),
            pixel: stage(&[]),
            linked: Default::default(),
            forward: None,
            merged: Vec::new(),
            then: None,
        })
    }

    #[test]
    fn a_surface_states_the_primitives_of_the_largest_meshlet_its_index_data_records() {
        // The head (bit 31 and the count), two words, then four words a meshlet: the first
        // holds the vertices less one, the primitives less one and a radius above them.
        let index_data = |primitives: &[u32], cut: usize| {
            let mut words = vec![0x8000_0000 | primitives.len() as u32, 0, 0];
            for (meshlet, primitives) in primitives.iter().enumerate() {
                let vertices = [0x7F, 0, 0x55][meshlet % 3];
                words.extend([vertices | (primitives - 1) << 7 | 0xFFFF << 16, !0, !0, !0]);
            }
            let mut bytes = bytes_of(&words);
            bytes.truncate(bytes.len() - cut);
            bytes
        };
        let stated = |primitives: &[u32], cut: usize| {
            let geometry = Geometry {
                shader: 0,
                vertex_count: 0,
                channels: Vec::new(),
                triangles: Vec::new(),
                positions: Ok(Vec::new()),
                vertices: Default::default(),
                vertex_data: Vec::new(),
                index_data: index_data(primitives, cut),
            };
            let shader = Shader {
                name_hash: 1,
                texture_keys: Vec::new(),
                parameters: Vec::new(),
            };
            let (surface, _) = surface(
                &pass(&[]),
                &geometry,
                &shader,
                &mut |_| None,
                None,
                &mut |_| None,
            )?;
            Some((surface.meshlets, surface.primitives))
        };
        assert_eq!(stated(&[5, 77, 12], 0), Some((3, 77)));
        assert_eq!(stated(&[1], 0), Some((1, 1)));
        assert_eq!(stated(&[3, 128], 0), Some((2, 128)));
        assert_eq!(stated(&[26, 2, 9, 4], 0), Some((4, 26)));
        // Cut inside its last record's first dword, it is drawn as a group has threads.
        assert_eq!(stated(&[5, 77], 13), Some((2, VERTICES / 3)));
        assert_eq!(stated(&[], 0), None, "no meshlet, no surface");
    }

    #[test]
    fn a_terrain_stage_is_given_the_default_record_its_texel_and_no_feedback() {
        use or_cli::gta6_terrain::{DefaultTexture, Terrain, TileRecord};
        let fed = |binding: u32, part: Terrain, header: Option<u32>| Fed {
            group: 1,
            binding,
            feed: Filled::Terrain(part),
            header,
        };
        let stage = Stage {
            feeds: vec![
                fed(0, Terrain::Record, Some(372)),
                fed(1, Terrain::Texture(DefaultTexture::Flat), None),
                fed(2, Terrain::Feedback, None),
            ],
            ..pass(&[]).mesh.clone()
        };
        let geometry = Geometry {
            shader: 0,
            vertex_count: 0,
            channels: Vec::new(),
            triangles: Vec::new(),
            positions: Ok(Vec::new()),
            vertices: Default::default(),
            vertex_data: Vec::new(),
            index_data: Vec::new(),
        };
        let shader = Shader {
            name_hash: 1,
            texture_keys: Vec::new(),
            parameters: Vec::new(),
        };
        let mut out = BTreeMap::new();
        assert_eq!(
            feeds(&stage, &geometry, &shader, &[], &[], None, &mut out),
            0
        );
        let Some(Feed::Bytes(record)) = out.get(&(1, 0)) else {
            panic!("the record is not bound");
        };
        assert_eq!(record.len(), 16 + std::mem::size_of::<TileRecord>());
        let at = 16 + std::mem::offset_of!(TileRecord, weights);
        let weights = u32::from_le_bytes(record[at..at + 4].try_into().unwrap());
        assert_eq!(weights, DefaultTexture::Clear.entry());
        let Some(Feed::Textures(texel)) = out.get(&(1, 1)) else {
            panic!("the texture is not bound");
        };
        let rgba = texel[0].as_ref().map(|image| image.rgba.clone());
        assert_eq!(rgba, Some(DefaultTexture::Flat.texel().to_vec()));
        assert!(!out.contains_key(&(1, 2)), "the feedback binds nothing");
    }

    #[test]
    fn merge_feeds_packs_constant_buffers_and_shifts_view_proj_offset() {
        let mut feeds = BTreeMap::from([
            ((0, 1), Feed::Bytes(vec![0xAA; 16])),
            (
                (0, 4),
                Feed::View {
                    bytes: vec![0xBB; 80],
                    view_proj: Some(16),
                },
            ),
        ]);
        let merged = vec![or_cli::Gta6MergedBuffer {
            at: (0, 1),
            parts: vec![
                or_cli::Gta6MergedPart {
                    was: (0, 1),
                    offset: 0,
                    bytes: 16,
                },
                or_cli::Gta6MergedPart {
                    was: (0, 4),
                    offset: 16,
                    bytes: 80,
                },
            ],
            listed: None,
            calls: 0,
        }];
        merge_feeds(&merged, &mut feeds);
        assert!(!feeds.contains_key(&(0, 4)));
        let Some(Feed::View { bytes, view_proj }) = feeds.get(&(0, 1)) else {
            panic!("expected merged Feed::View at (0, 1)");
        };
        assert_eq!(*view_proj, Some(32));
        assert_eq!(bytes.len(), 96);
        assert_eq!(&bytes[..16], &[0xAA; 16]);
        assert_eq!(&bytes[16..96], &[0xBB; 80]);
    }

    #[test]
    fn merge_feeds_packs_listed_storage_buffers_with_element_offsets() {
        let mut feeds = BTreeMap::from([
            ((0, 2), Feed::Bytes(11u32.to_le_bytes().to_vec())),
            ((0, 5), Feed::Bytes(Vec::new())),
        ]);
        let merged = vec![or_cli::Gta6MergedBuffer {
            at: (0, 2),
            parts: vec![
                or_cli::Gta6MergedPart {
                    was: (0, 2),
                    offset: 0,
                    bytes: 0,
                },
                or_cli::Gta6MergedPart {
                    was: (0, 5),
                    offset: 1,
                    bytes: 0,
                },
            ],
            listed: Some(4),
            calls: 2,
        }];
        merge_feeds(&merged, &mut feeds);
        assert!(!feeds.contains_key(&(0, 5)));
        let Some(Feed::Bytes(bytes)) = feeds.get(&(0, 2)) else {
            panic!("expected merged Feed::Bytes at (0, 2)");
        };
        let words: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .collect();
        // Header: part 0 at 3, part 1 at 4, end at 5; then part 0 (11) and padded empty part 1 (0).
        assert_eq!(words, [3, 4, 5, 11, 0]);
    }
}

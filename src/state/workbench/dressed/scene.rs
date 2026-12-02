//! The CPU scene data the dressed ped and standalone previews carry into the viewport: parts,
//! decoded textures, levels of detail, skinning and debug-channel colours.
//!
//! The state builds these values from files and hands them to the renderer, which uploads meshes
//! and prepares game-shader surfaces without pulling the renderer into `state`.

use std::sync::Arc;

use glam::{Mat4, Vec3};
use or_anim::SkinnedMesh;
use or_renderer::game_shaders::mesh::{Material, Surface};
use or_renderer::MeshVertex;

/// The surfaces and materials the game's own passes draw a drawable with.
pub type Surfaces = Arc<Vec<(Surface, Material)>>;

/// `surfaces` held to bone `bone` of the skeleton by a full weight, which a pose of the skeleton carries them by.
pub fn hold_to_bone(surfaces: &mut [(Surface, Material)], bone: usize) {
    for (surface, _) in surfaces {
        let count = surface.positions.len();
        surface.weights = vec![[1.0, 0.0, 0.0, 0.0]; count];
        surface.joints = vec![[bone as u16, 0, 0, 0]; count];
    }
}

/// One mesh's vertices and indices.
pub struct Geometry {
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
}

/// The levels of detail a drawable can have models at: high, medium, low and very low.
pub const LEVELS: usize = 4;

const LEVEL_NAMES: [&str; LEVELS] = [
    tr_key!("High"),
    tr_key!("Medium"),
    tr_key!("Low"),
    tr_key!("Very low"),
];

/// What level `at` of detail is called, in the language in use.
pub fn level_name(at: usize) -> &'static str {
    crate::i18n::tr(LEVEL_NAMES[at])
}

/// What a set of meshes costs to draw.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub vertices: usize,
    pub triangles: usize,
    /// How many parts the figures add.
    pub parts: usize,
}

impl Counts {
    pub fn of(geometry: &[Geometry]) -> Self {
        Self {
            vertices: geometry.iter().map(|g| g.vertices.len()).sum(),
            triangles: geometry.iter().map(|g| g.indices.len() / 3).sum(),
            parts: 1,
        }
    }

    pub fn add(&mut self, other: Counts) {
        self.vertices += other.vertices;
        self.triangles += other.triangles;
        self.parts += other.parts;
    }
}

/// What the debug views of the dressed ped show of one mesh that its plain vertices do not carry: the colours the first vertex colour and the first tangent of each vertex are drawn in, where the mesh has the channel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Aux {
    pub colour: Option<Vec<[f32; 4]>>,
    pub tangent: Option<Vec<[f32; 4]>>,
}

/// One level of a [`Model`].
pub struct Level<'a> {
    /// The level these meshes are of, which is not the one asked for where the file has no models there.
    pub lod: usize,
    pub geometry: &'a Arc<Vec<Geometry>>,
    /// The skinning of each mesh, by the same index.
    pub skins: &'a [Option<Arc<SkinnedMesh>>],
    /// The data of the debug views for each mesh, by the same index; none where the model was made without any.
    pub aux: &'a [Arc<Aux>],
}

/// The meshes of one model file at each level of detail it has models at, with the skinning of each.
#[derive(Default)]
pub struct Model {
    levels: [Option<Arc<Vec<Geometry>>>; LEVELS],
    skins: [Vec<Option<Arc<SkinnedMesh>>>; LEVELS],
    aux: [Vec<Arc<Aux>>; LEVELS],
    /// What the game's own passes draw the file with: its first drawable's surfaces and materials, lacking the texture it is worn with.
    shaded: Option<Surfaces>,
}

impl Model {
    /// A model of these meshes by level, each with its skinning where the file states one; a level with no mesh is a level the file has none at.
    pub fn new(levels: [Vec<(Geometry, Option<SkinnedMesh>)>; LEVELS]) -> Self {
        let mut model = Self::default();
        for (at, level) in levels.into_iter().enumerate() {
            if level.is_empty() {
                continue;
            }
            let (geometry, skins): (Vec<_>, Vec<_>) = level.into_iter().unzip();
            model.levels[at] = Some(Arc::new(geometry));
            model.skins[at] = skins.into_iter().map(|s| s.map(Arc::new)).collect();
        }
        model
    }

    /// This model with the data of the debug views of each mesh of each level, in the order of the meshes `new` was given.
    pub fn with_aux(mut self, aux: [Vec<Aux>; LEVELS]) -> Self {
        self.aux = aux.map(|level| level.into_iter().map(Arc::new).collect());
        self
    }

    /// This model with the surfaces the game's passes draw it with.
    pub fn with_shaded(mut self, shaded: Option<Surfaces>) -> Self {
        self.shaded = shaded;
        self
    }

    /// The surfaces and materials the game's passes draw the file with, none for a file that holds no drawable.
    pub fn shaded(&self) -> Option<&Surfaces> {
        self.shaded.as_ref()
    }

    /// Whether the file has models at exactly level `lod`.
    pub fn holds(&self, lod: usize) -> bool {
        self.levels.get(lod).is_some_and(Option::is_some)
    }

    /// Level `lod`, else the first level the file has models at, as the Model workspace draws a level a drawable lacks; none for a file with no models.
    pub fn at(&self, lod: usize) -> Option<Level<'_>> {
        let lod = if self.holds(lod) { lod } else { 0 };
        let lod = if self.holds(lod) {
            lod
        } else {
            (0..LEVELS).find(|l| self.holds(*l))?
        };
        Some(Level {
            lod,
            geometry: self.levels[lod].as_ref()?,
            skins: &self.skins[lod],
            aux: &self.aux[lod],
        })
    }
}

/// A texture decoded to the pixels a mesh samples.
pub struct Diffuse {
    /// Names these pixels: a texture read again gets another.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub srgb: bool,
}

/// The meshes of one drawable with the texture they are drawn with.
pub struct ScenePart {
    pub geometry: Arc<Vec<Geometry>>,
    pub diffuse: Option<Arc<Diffuse>>,
    /// Multiplies the texture, as a vertex colour does.
    pub tint: [f32; 3],
    /// How far the part is raised, in metres.
    pub lift: f32,
    /// The id of the garment that wears it, none for the ped's own drawable.
    pub garment: Option<String>,
}

/// Everything the viewport draws for the dressed ped.
pub struct DressedScene {
    /// Changes whenever what is drawn does.
    pub key: u64,
    pub parts: Vec<ScenePart>,
    pub centre: Vec3,
    pub radius: f32,
    /// What the garments worn cost at each level of detail, whatever level is drawn; a garment with no model at a level costs its first.
    pub levels: [Counts; LEVELS],
    /// How many garments worn hold models at exactly each level.
    pub held: [usize; LEVELS],
    /// The skinning of each geometry of each part, by the same indices; empty for a scene that is not posed.
    skins: Vec<Vec<Option<Arc<SkinnedMesh>>>>,
    /// The data of the debug views for each geometry of each part, by the same indices; empty for a scene made without any.
    aux: Vec<Vec<Option<Arc<Aux>>>>,
    /// The surfaces the game's passes draw each part with, by the same indices; empty for a scene made without any.
    shaded: Vec<Option<Surfaces>>,
}

impl DressedScene {
    pub fn new(key: u64, parts: Vec<ScenePart>) -> Self {
        let (centre, radius) = bounds(&parts);
        Self {
            key,
            parts,
            centre,
            radius,
            levels: Default::default(),
            held: Default::default(),
            skins: Vec::new(),
            aux: Vec::new(),
            shaded: Vec::new(),
        }
    }

    pub fn with_levels(mut self, levels: [Counts; LEVELS], held: [usize; LEVELS]) -> Self {
        self.levels = levels;
        self.held = held;
        self
    }

    /// How many of the parts are a garment's, which the ped's own drawables are not.
    pub fn garments(&self) -> usize {
        self.parts.iter().filter(|p| p.garment.is_some()).count()
    }

    pub fn with_skins(mut self, skins: Vec<Vec<Option<Arc<SkinnedMesh>>>>) -> Self {
        self.skins = skins;
        self
    }

    pub fn with_aux(mut self, aux: Vec<Vec<Option<Arc<Aux>>>>) -> Self {
        self.aux = aux;
        self
    }

    /// This scene with the surfaces the game's passes draw each part with, by the order of the parts.
    pub fn with_shaded(mut self, shaded: Vec<Option<Surfaces>>) -> Self {
        self.shaded = shaded;
        self
    }

    /// The per-part game-shader surfaces attached to this scene, in part order.
    pub(crate) fn shaded_parts(&self) -> &[Option<Surfaces>] {
        &self.shaded
    }

    /// What the debug views show of mesh `geometry` of part `part`, none for a mesh made without any.
    pub fn aux(&self, part: usize, geometry: usize) -> Option<&Aux> {
        self.aux.get(part)?.get(geometry)?.as_deref()
    }

    /// What every part drawn costs.
    pub fn drawn(&self) -> Counts {
        let mut total = Counts::default();
        for part in &self.parts {
            total.add(Counts::of(&part.geometry));
        }
        total
    }

    /// Whether mesh `geometry` of part `part` has a skin to pose.
    pub fn is_skinned_mesh(&self, part: usize, geometry: usize) -> bool {
        (self.skins.get(part)).is_some_and(|skins| skins.get(geometry).is_some_and(Option::is_some))
    }

    /// The vertices of mesh `geometry` of part `part` with its skin at `skin`, none for a mesh the file does not skin.
    ///
    /// ⚠ The lift of the part is not applied: the bridge raises what it draws.
    pub fn posed(&self, part: usize, geometry: usize, skin: &[Mat4]) -> Option<Vec<MeshVertex>> {
        let skinning = self.skins.get(part)?.get(geometry)?.as_ref()?;
        let rest = self.parts.get(part)?.geometry.get(geometry)?;
        let (mut positions, mut normals) = (Vec::new(), Vec::new());
        skinning.skin_into(skin, &mut positions, &mut normals);
        Some(
            rest.vertices
                .iter()
                .zip(positions.iter().zip(&normals))
                .map(|(vertex, (position, normal))| MeshVertex {
                    position: *position,
                    normal: *normal,
                    ..*vertex
                })
                .collect(),
        )
    }
}

/// The sphere that holds every part, lifted as it is drawn; a unit sphere at the origin where there is nothing.
fn bounds(parts: &[ScenePart]) -> (Vec3, f32) {
    let mut least = Vec3::splat(f32::MAX);
    let mut most = Vec3::splat(f32::MIN);
    for part in parts {
        for vertex in part.geometry.iter().flat_map(|g| &g.vertices) {
            let at = Vec3::from(vertex.position) + Vec3::Z * part.lift;
            least = least.min(at);
            most = most.max(at);
        }
    }
    if least.x > most.x {
        return (Vec3::ZERO, 1.0);
    }
    let centre = (least + most) / 2.0;
    (centre, ((most - least).length() / 2.0).max(0.1))
}

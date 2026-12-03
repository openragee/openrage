pub(crate) mod gta6_constant_types;
pub(crate) mod gta6_edit;
pub(crate) mod gta6_effect_facts;
pub(crate) mod gta6_effects;
pub(crate) mod gta6_export;
pub(crate) mod gta6_fragment;
pub(crate) mod gta6_fragment_records;
pub(crate) mod gta6_gltf_import;
pub(crate) mod gta6_head;
pub(crate) mod gta6_material_declared;
pub(crate) mod gta6_material_layout;
pub(crate) mod gta6_morph;
pub(crate) mod gta6_selected;
pub(crate) mod gta6_shaders;
pub(crate) mod gta6_summaries;
pub(crate) mod gta6_weapon_parts;

/// Per-instance drawable, shader, ped, and terrain caches owned by
/// [`crate::state::gta6::session::Gta6Session`].
#[derive(Clone, Default)]
pub(crate) struct DrawableSession {
    install_read: gta6_effects::InstallReadCache,
    heads: gta6_head::HeadsCache,
    weapon_parts: gta6_weapon_parts::WeaponPartsCache,
    gltf_imports: gta6_gltf_import::GltfImportsCache,
    shaders: gta6_shaders::ShadersCache,
    global_textures: gta6_shaders::global_textures::GlobalTexturesCache,
    layer_index: gta6_shaders::layer_index::LayerIndexCache,
    terrain_tile: gta6_shaders::terrain_tile::TerrainTileCache,
    timecycle: gta6_shaders::timecycle::TimecycleCache,
    ped_assets: gta6_shaders::ped_assets::PedAssetsCache,
    skin_tones: gta6_shaders::ped_assets::skin_tones::SkinTonesCache,
}

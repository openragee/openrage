//! Body skin moved from a donor into a garment and out again, pushed under the cloth, and the
//! cloth given the bucket of the stock cutout material.

use or_interchange::doctor::graft::{
    cutout, graft_skin, retuck, skin_shaders, unskin, GraftOptions,
};
use or_io::codec::mesh::{GrcDataSize, GrcFvfChannel, VertexLayout, VertexReader};
use or_io::decl::{Gen8, Hash32};
use or_io::gta5::drawable::gen8;
use or_io::gta5::gen8::{EntryData, GrcInstanceDataEntry};
use or_io::gta5::{
    GrmGeometry, GrmModel, GrmShaderGroup, RmcDrawable, RmcLod, SpdAABB, TextureSlot,
};

/// The prefix of the skin's texture.
const SKIN: &str = "mp_fm_skin";
const CLOTH_TEXTURE: &str = "lowr_diff_000_a_uni";
const SKIN_TEXTURE: &str = "mp_fm_skin_lo_000";
/// The textures of a garment that draws cloth and skin.
const DRESSED: [&str; 2] = [CLOTH_TEXTURE, SKIN_TEXTURE];

fn fvf(channels: &[(GrcFvfChannel, GrcDataSize)]) -> gen8::GrcFvf {
    let mut fvf = gen8::GrcFvf::default();
    for &(channel, size) in channels {
        fvf.fvf |= 1 << channel as u32;
        fvf.channel_sizes |= (size as u64) << (channel as u64 * 4);
    }
    fvf.channel_count = channels.len() as u8;
    fvf.fvf_size = VertexLayout::of(fvf.fvf, fvf.channel_sizes).packed_stride() as u8;
    fvf
}

/// The triangles `indices` over `positions`, every vertex facing `normal`, its texture coordinates its `x` and `z`.
fn geometry(positions: &[[f32; 3]], normal: [f32; 3], indices: &[u16]) -> GrmGeometry<Gen8> {
    let channels = [
        (GrcFvfChannel::Position, GrcDataSize::Float3),
        (GrcFvfChannel::Normal, GrcDataSize::Float3),
        (GrcFvfChannel::Tex0, GrcDataSize::Float2),
    ];
    let mut data = Vec::new();
    for p in positions {
        let [x, y, z] = *p;
        for value in [x, y, z, normal[0], normal[1], normal[2], x, z] {
            data.extend_from_slice(&value.to_le_bytes());
        }
    }
    let mut out = GrmGeometry::<Gen8> {
        primitive_type: 3,
        vertex_buffer: Box::new(gen8::GrcVertexBuffer {
            data,
            fvf: Some(Box::new(fvf(&channels))),
            ..Default::default()
        }),
        index_buffer: Box::new(gen8::GrcIndexBuffer {
            indices: indices.to_vec(),
            ..Default::default()
        }),
        ..Default::default()
    };
    out.take_counts_from_runs();
    out
}

/// One triangle facing up at the height `z`.
fn triangle(z: f32) -> GrmGeometry<Gen8> {
    let corners = [[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z]];
    geometry(&corners, [0.0, 0.0, 1.0], &[0, 1, 2])
}

/// A shader that binds `texture` by name.
fn shader(texture: &str) -> Box<gen8::GrcInstanceData> {
    Box::new(gen8::GrcInstanceData {
        basis_hash: Hash32::of("ped"),
        entries: vec![GrcInstanceDataEntry {
            register: 0,
            name_hash: Hash32::of("DiffuseSampler"),
            data: EntryData::Texture(TextureSlot::Reference(Box::new(
                gen8::GrcTextureReference::named(texture),
            ))),
        }],
        ..Default::default()
    })
}

/// A drawable of one model at its highest level: shaders that bind `textures`, and geometries each with the shader it draws with.
fn drawable(textures: &[&str], geometries: Vec<(GrmGeometry<Gen8>, u16)>) -> RmcDrawable<Gen8> {
    let mut out = RmcDrawable::<Gen8> {
        shader_group: Some(Box::new(GrmShaderGroup {
            shaders: textures.iter().copied().map(shader).collect(),
            ..Default::default()
        })),
        ..Default::default()
    };
    let count = geometries.len();
    let (geometries, shader_indices): (Vec<_>, Vec<_>) = geometries.into_iter().unzip();
    out.lod_group.lods[0] = RmcLod {
        models: vec![Box::new(GrmModel {
            aabbs: vec![SpdAABB::default(); or_io::codec::mesh::aabb_slots(count)],
            shader_indices,
            geometries: geometries.into_iter().map(Box::new).collect(),
            ..Default::default()
        })],
        ..Default::default()
    }
    .into();
    out
}

/// A garment of cloth alone, at height 0.
fn garment() -> RmcDrawable<Gen8> {
    drawable(&[CLOTH_TEXTURE], vec![(triangle(0.0), 0)])
}

/// A garment of cloth at height 0 that draws skin at height 2 already.
fn dressed() -> RmcDrawable<Gen8> {
    drawable(&DRESSED, vec![(triangle(0.0), 0), (triangle(2.0), 1)])
}

/// A donor of cloth at height 1 and skin at height 2.
fn donor() -> RmcDrawable<Gen8> {
    drawable(
        &["uppr_diff_000_a_uni", SKIN_TEXTURE],
        vec![(triangle(1.0), 0), (triangle(2.0), 1)],
    )
}

fn options() -> GraftOptions<'static> {
    GraftOptions {
        prefix: SKIN,
        ..GraftOptions::default()
    }
}

/// The height of the first vertex of each geometry of the first model of the highest level.
fn heights(drawable: &RmcDrawable<Gen8>) -> Vec<f32> {
    let mut out = Vec::new();
    for g in &drawable.lod_group.lods[0].models[0].geometries {
        let reader = VertexReader::new(&*g.vertex_buffer).expect("readable");
        out.push(reader.positions().next().expect("a vertex")[2]);
    }
    out
}

#[test]
fn the_shaders_that_bind_a_texture_of_a_prefix_are_found_whatever_its_case() {
    let donor = donor();
    assert_eq!(skin_shaders(&donor, "MP_FM_SKIN"), vec![1]);
    assert_eq!(skin_shaders(&donor, "nothing, uppr_"), vec![0]);
    assert_eq!(skin_shaders(&donor, "uppr_,mp_fm_skin"), vec![0, 1]);
    assert!(skin_shaders(&garment(), SKIN).is_empty());
}

#[test]
fn a_graft_moves_the_donors_skin_geometries_and_their_shaders_into_the_garment() {
    let (mut garment, mut donor) = (garment(), donor());
    let report = graft_skin(&mut garment, &mut donor, &options()).expect("a donor with skin");
    assert_eq!(report.shaders, 1);
    assert_eq!(report.levels, ["High: 1 geometry, 1 triangles"]);
    assert_eq!(heights(&garment), vec![0.0, 2.0]);
    let model = &garment.lod_group.lods[0].models[0];
    assert_eq!(model.shader_indices, vec![0, 1]);
    assert_eq!(skin_shaders(&garment, SKIN), vec![1]);
    assert_eq!(heights(&donor), vec![1.0], "the donor keeps its cloth");
    assert!(skin_shaders(&donor, SKIN).is_empty());
}

#[test]
fn taking_the_skin_out_of_a_grafted_garment_leaves_the_garment_it_was() {
    let (mut garment, mut donor) = (garment(), donor());
    graft_skin(&mut garment, &mut donor, &options()).expect("a donor with skin");
    let (_, lines) = unskin(&mut garment, SKIN, None).expect("a graft of ours comes out");
    assert_eq!(lines, ["level 0: 1 skin geometries taken out"]);
    assert_eq!(heights(&garment), vec![0.0]);
    let model = &garment.lod_group.lods[0].models[0];
    assert_eq!(model.shader_indices, vec![0]);
    let shaders = garment.shader_group.as_deref().map(|g| g.shaders.len());
    assert_eq!(shaders, Some(1));
}

#[test]
fn a_donor_with_no_skin_and_a_garment_that_has_some_are_refused() {
    let refused = graft_skin(&mut garment(), &mut garment(), &options())
        .expect_err("a donor with no skin has none to give");
    let said = refused.to_string();
    assert!(
        said.contains("no texture whose name starts with mp_fm_skin"),
        "{said}"
    );

    let (mut dressed, mut donor) = (dressed(), donor());
    let refused =
        graft_skin(&mut dressed, &mut donor, &options()).expect_err("a garment is grafted once");
    let said = refused.to_string();
    assert!(said.contains("already draws with a skin"), "{said}");
    assert_eq!(heights(&donor), vec![1.0, 2.0], "nothing was taken");
}

#[test]
fn retucking_pushes_skin_that_pokes_through_the_cloth_a_margin_under_it() {
    const CLOTH_Y: f32 = -0.01;
    const MARGIN: f32 = 0.003;
    // A strip of skin facing +y at y = 0, a centimetre in front of a sheet of cloth that covers it.
    let strip = [
        [-0.005, 0.0, 0.0],
        [0.005, 0.0, 0.0],
        [0.005, 0.0, 0.1],
        [-0.005, 0.0, 0.1],
    ];
    let skin = geometry(&strip, [0.0, 1.0, 0.0], &[0, 1, 2, 0, 2, 3]);
    let sheet = [
        [-1.0, CLOTH_Y, -1.0],
        [1.0, CLOTH_Y, -1.0],
        [0.0, CLOTH_Y, 2.0],
    ];
    let cloth = geometry(&sheet, [0.0, 1.0, 0.0], &[0, 1, 2]);
    let mut garment = drawable(&DRESSED, vec![(cloth, 0), (skin, 1)]);

    retuck(&mut garment, SKIN, MARGIN).expect("the skin is tucked in");
    let skin = &garment.lod_group.lods[0].models[0].geometries[1];
    let reader = VertexReader::new(&*skin.vertex_buffer).expect("readable");
    let ys: Vec<f32> = reader.positions().map(|p| p[1]).collect();
    assert!(!ys.is_empty());
    assert!(
        ys.iter().all(|y| *y <= CLOTH_Y - MARGIN + 1e-5),
        "a skin vertex is less than the margin under the cloth: {ys:?}"
    );
}

#[test]
fn retucking_a_garment_with_no_skin_is_refused() {
    let refused = retuck(&mut garment(), SKIN, 0.003).expect_err("there is no skin to tuck in");
    let said = refused.to_string();
    assert!(
        said.contains("no texture whose name starts with mp_fm_skin"),
        "{said}"
    );
}

#[test]
fn the_cloth_takes_the_stock_cutout_materials_bucket_and_the_skin_keeps_its_own() {
    let (mut dressed, mut stock) = (dressed(), garment());
    let group = stock.shader_group.as_deref_mut().expect("a group");
    group.shaders[0].draw_bucket = 3;

    let lines = cutout(&mut dressed, &stock, SKIN).expect("the cloth is the stock effect");
    assert_eq!(lines, ["shader 0: bucket 0 -> 3"]);
    let group = dressed.shader_group.as_deref().expect("a group");
    let buckets: Vec<u8> = group.shaders.iter().map(|s| s.draw_bucket).collect();
    assert_eq!(buckets, vec![3, 0]);
}

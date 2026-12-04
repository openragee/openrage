use super::*;
use or_io::gta5::shaders::sgd5::{Sgd5Pass, Sgd5Table};

fn dwords(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A DXBC container of `parts`, each padded to whole dwords.
fn container(parts: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let table_end = 32 + 4 * parts.len();
    let (mut offsets, mut body) = (Vec::new(), Vec::new());
    for (tag, data) in parts {
        offsets.push((table_end + body.len()) as u32);
        body.extend_from_slice(*tag);
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(data);
        while !body.len().is_multiple_of(4) {
            body.push(0);
        }
    }
    let mut out = b"DXBC".to_vec();
    out.extend_from_slice(&[0x3C; 16]);
    out.extend(dwords(&[
        1,
        (table_end + body.len()) as u32,
        parts.len() as u32,
    ]));
    out.extend(dwords(&offsets));
    out.extend(body);
    out
}

/// A program of `kind` (0 pixel, 1 vertex) whose DXIL part holds an `XDAT` payload and whose one
/// input is `semantic`.
fn xdat(kind: u32, semantic: &[u8]) -> Vec<u8> {
    let mut dxil = dwords(&[(kind << 16) | 0x66, 8, 0x4C49_5844, 0x0106, 16, 8]);
    dxil.extend_from_slice(b"XDAT\x01\x02\x03\x04");
    let psv = dwords(&[28, 0, 0, 0, 0, 0, 0, 0, 0]);
    let mut isg = dwords(&[1, 8, 0, 40, 0, 0, 3, kind, 0x0F, 0]);
    isg.extend_from_slice(semantic);
    isg.push(0);
    container(&[(b"DXIL", dxil), (b"PSV0", psv), (b"ISG1", isg)])
}

/// `bytes` as one stored raw DEFLATE block.
fn stored(bytes: &[u8]) -> Vec<u8> {
    let len = bytes.len() as u16;
    let mut out = vec![0x01];
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&(!len).to_le_bytes());
    out.extend_from_slice(bytes);
    out
}

const BASE: u64 = 0x40;
const EFFECT: &[u8] = b"standard_t";

/// An archive holding one container at [`BASE`] with a vertex and a pixel program, and the
/// container as read: one effect whose only pass runs both.
fn archive(dir: &Path) -> (PathBuf, ShaderSource, [Sgd5Program; 2]) {
    let vertex = stored(&xdat(1, b"BLENDINDICES"));
    let pixel = stored(&xdat(0, b"TEXCOORD"));
    let (vertex_at, pixel_at) = (0x10, 0x10 + vertex.len() + 0x08);
    let mut bytes = vec![0xA5; BASE as usize + pixel_at + pixel.len() + 0x10];
    let place = |at: usize, stream: &[u8], bytes: &mut Vec<u8>| {
        let from = BASE as usize + at;
        bytes[from..from + stream.len()].copy_from_slice(stream);
    };
    place(vertex_at, &vertex, &mut bytes);
    place(pixel_at, &pixel, &mut bytes);
    let path = dir.join("shaders.rpf");
    std::fs::write(&path, &bytes).unwrap();

    let program = |bank: usize, at: usize, stream: &[u8], inflated: usize| Sgd5Program {
        bank: Some(bank),
        index: Some(0),
        name: format!("bank{bank}"),
        kind: 0,
        key: 0,
        at: at - 4,
        stream: at..at + stream.len(),
        inflated_len: inflated,
        variables: Sgd5Table::default(),
    };
    let programs = [
        program(0, vertex_at, &vertex, xdat(1, b"BLENDINDICES").len()),
        program(1, pixel_at, &pixel, xdat(0, b"TEXCOORD").len()),
    ];
    let effect = Sgd5Effect {
        name: String::from_utf8_lossy(EFFECT).into_owned(),
        at: 0,
        word: 0,
        programs: [vec![0], vec![0], vec![], vec![], vec![], vec![]],
        state_counts: [0; 4],
        techniques: Vec::new(),
        passes: vec![Sgd5Pass {
            name: "p0".into(),
            programs: [1, 1, 0, 0, 0, 0],
        }],
        bound: Vec::new(),
        parameters: Sgd5Table::default(),
        second: Sgd5Table::default(),
        layout_flag: 0,
        layout_refs: Vec::new(),
        layouts: Vec::new(),
    };
    let file = Sgd5File {
        head_word: 0,
        layouts: Vec::new(),
        globals: Sgd5Table::default(),
        bank_counts: [Some(1), Some(1), Some(0), Some(0), Some(0), Some(0)],
        programs: programs.to_vec(),
        gaps: Vec::new(),
        effect_count: Some(1),
        effects: vec![effect],
    };
    let source = ShaderSource {
        archive: path.clone(),
        base: BASE,
        file,
        whole: true,
    };
    (path, source, programs)
}

fn input(source: ShaderSource, wanted: Vec<u32>) -> Input {
    Input {
        sources: vec![Arc::new(source)],
        keys: HashMap::new(),
        known: HashSet::new(),
        wanted: wanted.into_iter().map(|hash| (hash, 0)).collect(),
        shading: HashMap::new(),
        stages: Stages::default(),
        install: None,
        hardware: false,
    }
}

#[test]
fn an_effect_s_programs_are_read_by_seek_translated_once_and_kept_as_a_pack_of_refusals() {
    let dir = tempfile::tempdir().unwrap();
    let (path, source, programs) = archive(dir.path());
    let hash = name_hash32(EFFECT);
    let absent = hash ^ 0x5555_AAAA;
    let found = work(
        input(source, vec![hash, absent]),
        &Cancel::new(),
        &Progress::new(),
    )
    .unwrap();

    // The keys the front end gives the two streams read alone.
    let bytes = std::fs::read(&path).unwrap();
    let key_of = |p: &Sgd5Program| {
        let from = BASE as usize + p.stream.start;
        translate_gta6_program(p, &bytes[from..from + p.stream.len()], None)
            .unwrap()
            .key
    };
    let (vertex, pixel) = (key_of(&programs[0]), key_of(&programs[1]));
    assert_ne!(vertex, pixel);
    let read: Vec<(&str, usize)> = (found.done.iter())
        .map(|(key, done)| (key.as_str(), done.program.source_bytes as usize))
        .collect();
    assert_eq!(
        read,
        vec![
            (vertex.as_str(), xdat(1, b"BLENDINDICES").len()),
            (pixel.as_str(), xdat(0, b"TEXCOORD").len())
        ]
    );
    assert_eq!(found.done[0].1.stage, ShaderStage::Vertex);
    assert_eq!(found.done[1].1.stage, ShaderStage::Pixel);
    assert!(found.keys.iter().any(|((p, b, at), (k, skinned))| {
        p == &path && *b == BASE && *at == programs[0].at && k == &vertex && *skinned
    }));

    // Its vertex program reads blend indices, so its one pass is the skinned technique's.
    assert_eq!(found.effects.len(), 1);
    let (named, effect) = &found.effects[0];
    assert_eq!(*named, hash);
    assert_eq!(effect.name.as_bytes(), EFFECT);
    let techniques: Vec<&str> = effect.techniques.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(techniques, vec!["drawskinned"]);
    let stages = &effect.techniques[0].passes[0].stages;
    assert_eq!(stages[&ShaderStage::Vertex], vertex);
    assert_eq!(stages[&ShaderStage::Pixel], pixel);

    let mut shaders = Shaders::default();
    assert_eq!(merge(&mut shaders, found), (0, 2));
    let (number, pack) = shaders.pack.clone().unwrap();
    assert_eq!(number, 1);
    assert_eq!(pack.root(), None);
    let Err(or_renderer::game_shaders::pack::PackError::NotTranslated { reason, .. }) =
        pack.module(&vertex)
    else {
        panic!("a program with no bitcode gave a module");
    };
    assert!(reason.contains("XDAT"), "{reason}");
    assert_eq!(pack.manifest().effects.len(), 1);

    let Status::Done { refused, first } = status_of(&shaders, &[hash, absent]) else {
        panic!("the effect read is not done");
    };
    assert_eq!(refused, 2);
    assert!(first.is_some_and(|why| why.contains("XDAT")));
    assert_eq!(status_of(&shaders, &[absent]), Status::NoSource);

    // A program read before is not read again: its key comes from what is kept.
    let (_, source, _) = archive(dir.path());
    let mut again = input(source, vec![hash]);
    again.keys = shaders.keys.clone();
    again.known = shaders.done.keys().cloned().collect();
    let found = work(again, &Cancel::new(), &Progress::new()).unwrap();
    assert!(found.done.is_empty() && found.keys.is_empty());
    assert_eq!(found.effects[0].1.techniques[0].passes[0].stages.len(), 2);
    assert_eq!(merge(&mut shaders, found), (0, 0));
    assert_eq!(shaders.pack.as_ref().map(|(n, _)| *n), Some(2));
}

/// The passes of a made-up effect: each the bytes of its mesh program's container and of its pixel
/// program's.
type Listed<'a> = &'a [(&'a [u8], &'a [u8])];

/// An archive holding one container at [`BASE`], and the container as read: each effect of
/// `effects` by its name, with one technique for each of its passes, a pass the bytes of its mesh
/// program's container and of its pixel program's.
fn shaded(dir: &Path, effects: &[(&str, Listed)]) -> ShaderSource {
    use or_io::gta5::shaders::sgd5::Sgd5Technique;
    let mut bytes = vec![0xA5; BASE as usize + 0x10];
    let mut programs: Vec<Sgd5Program> = Vec::new();
    let mut read = Vec::new();
    for (name, passes) in effects {
        let mut listed = [vec![], vec![], vec![], vec![], vec![], vec![]];
        for (bank, container) in passes
            .iter()
            .flat_map(|(mesh, pixel)| [(0, mesh), (1, pixel)])
        {
            let (stream, at) = (stored(container), bytes.len() - BASE as usize);
            bytes.extend_from_slice(&stream);
            bytes.extend_from_slice(&[0xA5; 8]);
            let index = programs.iter().filter(|p| p.bank == Some(bank)).count() as u32;
            listed[bank].push(index);
            programs.push(Sgd5Program {
                bank: Some(bank),
                index: Some(index),
                name: format!("bank{bank}"),
                kind: 0,
                key: 0,
                at: at - 4,
                stream: at..at + stream.len(),
                inflated_len: container.len(),
                variables: Sgd5Table::default(),
            });
        }
        let technique = |i: usize| Sgd5Technique {
            name: format!("t{i}"),
            flag: false,
            index: 0,
            passes: 1,
        };
        let pass = |i: usize| Sgd5Pass {
            name: format!("p{i}"),
            programs: [i as u8 + 1, i as u8 + 1, 0, 0, 0, 0],
        };
        read.push(Sgd5Effect {
            name: (*name).to_owned(),
            at: 0,
            word: 0,
            programs: listed,
            state_counts: [0; 4],
            techniques: (0..passes.len()).map(technique).collect(),
            passes: (0..passes.len()).map(pass).collect(),
            bound: Vec::new(),
            parameters: Sgd5Table::default(),
            second: Sgd5Table::default(),
            layout_flag: 0,
            layout_refs: Vec::new(),
            layouts: Vec::new(),
        });
    }
    let path = dir.join("shaders.rpf");
    std::fs::write(&path, &bytes).unwrap();
    let count = |bank: usize| programs.iter().filter(|p| p.bank == Some(bank)).count() as _;
    let bank_counts = [
        Some(count(0)),
        Some(count(1)),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ];
    ShaderSource {
        archive: path,
        base: BASE,
        file: Sgd5File {
            head_word: 0,
            layouts: Vec::new(),
            globals: Sgd5Table::default(),
            bank_counts,
            programs,
            gaps: Vec::new(),
            effect_count: Some(effects.len() as _),
            effects: read,
        },
        whole: true,
    }
}

/// A stand-in for the translator. A mesh program's container is `M`, the streams it reads alone
/// and, after a nought, those it reads besides as its pass's stage; a pixel program's is `P`, or
/// `X` for one that is refused. A stage's module holds one type, named by the container.
#[derive(Default)]
struct Told {
    read: AtomicUsize,
    pixels: AtomicUsize,
    passes: AtomicUsize,
    /// How many mesh programs are read at this moment, and the most that were at once.
    now: AtomicUsize,
    most: AtomicUsize,
    slow: bool,
}

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

/// The blend the stand-in gives a forward pass, a pixel program's container `F`.
const LAID: or_gta6_shaders::rdna_bind::forward::Blend =
    or_gta6_shaders::rdna_bind::forward::Blend {
        colour: [
            or_gta6_shaders::rdna_bind::forward::Factor::One,
            or_gta6_shaders::rdna_bind::forward::Factor::OneMinusSourceAlpha,
        ],
        alpha: [
            or_gta6_shaders::rdna_bind::forward::Factor::Zero,
            or_gta6_shaders::rdna_bind::forward::Factor::One,
        ],
        writes: 0b0111,
        faces: or_gta6_shaders::rdna_bind::forward::Faces::Front,
    };

impl Translate for Told {
    /// Whether the pixel stage is a forward one.
    type Pixel = bool;

    fn shades(&self, mesh: &[u8], pixel: &[u8]) -> bool {
        mesh[0] == b'M' && matches!(pixel[0], b'P' | b'X')
    }

    fn forward(&self, mesh: &[u8], pixel: &[u8]) -> bool {
        mesh[0] == b'M' && pixel[0] == b'F'
    }

    fn streams(&self, mesh: &[u8], _: &Sgd5Table, _: &Sgd5Table) -> Result<BTreeSet<u32>, String> {
        self.read.fetch_add(1, SeqCst);
        if self.slow {
            self.most
                .fetch_max(self.now.fetch_add(1, SeqCst) + 1, SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(60));
            self.now.fetch_sub(1, SeqCst);
        }
        let alone = mesh[1..].iter().take_while(|slot| **slot != 0);
        Ok(alone.map(|slot| u32::from(*slot)).collect())
    }

    fn pixel(&self, pixel: &[u8], _: &Sgd5Table, _: &Sgd5Table) -> Result<bool, String> {
        self.pixels.fetch_add(1, SeqCst);
        match pixel[0] {
            b'X' => Err("pixel program: refused".to_owned()),
            other => Ok(other == b'F'),
        }
    }

    fn mesh(
        &self,
        mesh: &[u8],
        _: &Sgd5Table,
        _: &Sgd5Table,
        forward: &bool,
    ) -> Result<Gta6ShadingPass, String> {
        self.passes.fetch_add(1, SeqCst);
        use wgpu::naga;
        let stage = |streams: BTreeSet<u32>| or_gta6_shaders::rdna_bind::shading::Stage {
            approximations: Default::default(),
            module: {
                let mut module = naga::Module::default();
                let named = naga::Type {
                    name: Some(format!("{streams:?}")),
                    inner: naga::TypeInner::Scalar(naga::Scalar::F32),
                };
                module.types.insert(named, naga::Span::UNDEFINED);
                Arc::new(module)
            },
            feeds: Vec::new(),
            textures: Vec::new(),
            streams,
            rows: Vec::new(),
        };
        let streams = mesh[1..].iter().filter(|slot| **slot != 0);
        Ok(Gta6ShadingPass {
            mesh: stage(streams.map(|slot| u32::from(*slot)).collect()),
            pixel: stage(BTreeSet::new()),
            linked: Default::default(),
            forward: forward.then_some(LAID),
            merged: Vec::new(),
            then: None,
        })
    }
}

/// The streams a geometry holds, a bit a slot.
fn holding(slots: &[u32]) -> u32 {
    slots.iter().fold(0, |held, slot| held | 1 << slot)
}

/// A request for `worn` as a frame makes it: the job [`request`] starts for it, run to its end by
/// `translate` and taken into `s` as [`poll`] takes it. Whether it started one.
fn looked_for(s: &mut Shaders, translate: &Told, worn: &[Worn]) -> bool {
    let Some((input, wanted)) = asked(s, worn, || None, false) else {
        return false;
    };
    let found = work_with(translate, input, &Cancel::new(), &Progress::new());
    took(s, &wanted, found).unwrap();
    true
}

/// The vertex data of a geometry that holds a stream in each of `slots`: the table of streams at
/// its head.
fn vertex_data(slots: &[usize]) -> Vec<u8> {
    let mut vertex_data = vec![0u8; 4 * 23];
    for slot in slots {
        vertex_data[4 * slot] = 1;
    }
    vertex_data
}

#[test]
fn two_geometries_that_wear_one_effect_with_other_streams_are_each_drawn_by_the_pass_asked_for_theirs(
) {
    use or_io::gta6::headerless::{Drawable, Geometry, Model, Palette, Shader};
    use or_renderer::gta6::meshlets::{meshlets_of, worn_by, Sources};
    let dir = tempfile::tempdir().unwrap();
    let passes: Listed = &[(b"M\x01\x02\x03", b"P"), (b"M\x01\x02\x03\x06\x08", b"P")];
    let mut s = Shaders::default();
    keep(
        &mut s,
        vec![Arc::new(shaded(dir.path(), &[("layered_t", passes)]))],
    );
    let hash = name_hash32(b"layered_t");
    // A geometry of one meshlet of one primitive: the head of its index data, then the record.
    let index_data: Vec<u8> = [0x8000_0001u32, 0, 0, 0, !0, !0, !0]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect();
    let geometry = |slots: &[usize]| Geometry {
        shader: 0,
        vertex_count: 0,
        channels: Vec::new(),
        triangles: Vec::new(),
        positions: Ok(Vec::new()),
        vertices: Default::default(),
        vertex_data: vertex_data(slots),
        index_data: index_data.clone(),
    };
    let model = Model {
        geometries: vec![Ok(geometry(&[1, 2, 3])), Ok(geometry(&[1, 2, 3, 6, 8]))],
        palette: Ok(Palette::Own),
        matrix_index: 0,
        render_mask: 1,
    };
    let drawable = Drawable {
        name: String::new(),
        box_min: [0.0; 3],
        box_max: [0.0; 3],
        shaders: vec![Shader {
            name_hash: hash,
            texture_keys: Vec::new(),
            parameters: Vec::new(),
        }],
        levels: [Some(vec![model]), None, None, None],
        lod_distances: [0.0; 4],
        bound: None,
        embedded: None,
        extra_skeletons: Vec::new(),
    };
    let models = drawable.levels[0].as_deref().unwrap();

    // What a frame asks a job for: the effect once for each set of streams a geometry holds.
    let worn = worn_by(&drawable, models);
    let (plain, skinned) = (holding(&[1, 2, 3]), holding(&[1, 2, 3, 6, 8]));
    assert_eq!(worn, [(hash, plain), (hash, skinned)]);
    let told = Told::default();
    assert!(looked_for(&mut s, &told, &worn));
    assert_eq!(told.passes.load(SeqCst), 2);

    // And what the frame is then handed: each geometry's surface by the pass of its own streams.
    let lost = BTreeSet::new();
    let sources = Sources {
        shading: &|hash, vertex_data| shading_in(&s, hash, vertex_data),
        effect_name: &|hash| format!("hash_{hash:08X}"),
        map: &|_| Ok(None),
        layered: &|| None,
        lost: &lost,
        unmade: &|why, effect| format!("{effect}: {why:?}"),
        ped: &|| None,
        tile: &|| None,
        skin_tones: &|| Ok(None),
        game_texture: &|_| Ok(None),
    };
    let overrides = or_renderer::gta6::overrides::Gta6DrawOverrides::default();
    let mut terrain = or_renderer::gta6::terrain::TerrainCache::default();
    let mut awaited = false;
    let (meshlets, effects) = meshlets_of(
        &drawable,
        models,
        &sources,
        or_renderer::gta6::instances::IN_PLACE[0],
        &overrides,
        &mut terrain,
        &mut awaited,
    )
    .expect("its shader");
    assert!(!awaited);
    assert_eq!((meshlets.rest.as_slice(), &meshlets.why), (&[][..], &None));
    assert_eq!(effects, [hash, hash]);
    // The stand-in names the one type of a mesh stage by the streams its pass reads.
    let reads = |at: usize| {
        let (_, named) = meshlets.surfaces[at].vertex.types.iter().next()?;
        named.name.clone()
    };
    assert_eq!(reads(0).as_deref(), Some("{1, 2, 3}"));
    assert_eq!(reads(1).as_deref(), Some("{1, 2, 3, 6, 8}"));
}

/// The streams the mesh stage of the pass a geometry holding `held` is handed reads.
fn handed(s: &Shaders, hash: u32, held: u32) -> Option<Result<Vec<u32>, String>> {
    Some(picked(s, hash, held)?.map(|pass| pass.mesh.streams.iter().copied().collect()))
}

/// Which passes of the effect are translated.
fn translated(s: &Shaders, hash: u32) -> Vec<bool> {
    let passes = s.shading[&hash].as_ref().unwrap();
    let whole = |pass: &Candidate| matches!(pass.pass, Some(Ok(_)));
    passes.iter().map(whole).collect()
}

#[test]
fn a_refused_pass_gives_way_to_the_one_drawn_were_every_pass_translated() {
    let dir = tempfile::tempdir().unwrap();
    let passes: Listed = &[
        (b"M\x01\x02\x03", b"X"),
        (b"M\x01\x02", b"P"),
        (b"M\x01\x02\x03", b"P"),
    ];
    let refused: Listed = &[(b"M\x01", b"X"), (b"M\x01\x02", b"X")];
    let mut s = Shaders::default();
    let source = shaded(dir.path(), &[("first_t", passes), ("none_t", refused)]);
    keep(&mut s, vec![Arc::new(source)]);
    let (hash, none) = (name_hash32(b"first_t"), name_hash32(b"none_t"));
    let told = Told::default();
    looked_for(&mut s, &told, &[(hash, holding(&[1, 2, 3])), (none, 0)]);
    // The first pass is refused by its pixel program; of the two left, the third reads more.
    assert_eq!(translated(&s, hash), [false, false, true]);
    assert_eq!(
        handed(&s, hash, holding(&[1, 2, 3])),
        Some(Ok(vec![1, 2, 3]))
    );
    // An effect every pass of which is refused says why, once each was tried.
    let why = "pixel program: refused".to_owned();
    assert_eq!(handed(&s, none, 0), Some(Err(why)));
    // No mesh stage is linked to a pixel stage that was refused.
    assert_eq!(told.passes.load(SeqCst), 1);
}

#[test]
fn switching_hardware_adapter_flag_rebinds_previously_tried_effects() {
    let dir = tempfile::tempdir().unwrap();
    let passes: Listed = &[(b"M\x01\x02", b"P")];
    let mut s = Shaders::default();
    keep(
        &mut s,
        vec![Arc::new(shaded(dir.path(), &[("switch_t", passes)]))],
    );
    let hash = name_hash32(b"switch_t");
    let worn = [(hash, holding(&[1, 2]))];
    let told = Told::default();
    assert!(looked_for(&mut s, &told, &worn));
    // Asking again with the same adapter kind does not rebind.
    assert!(asked(&mut s, &worn, || None, false).is_none());
    // Switching to a hardware adapter clears prior bindings and passes `hardware = true`.
    let (input, wanted) = asked(&mut s, &worn, || None, true)
        .expect("switching adapter kind triggers a fresh translation");
    assert!(input.hardware);
    assert_eq!(wanted, worn);
    assert!(s.shading.is_empty());
}

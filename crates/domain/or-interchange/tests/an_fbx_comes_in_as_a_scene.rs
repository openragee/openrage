//! A binary FBX read into a scene, on documents the suite writes node by node as a modelling tool does.

use std::io::Cursor;

use fbxcel::low::FbxVersion;
use fbxcel::writer::v7400::binary::{FbxFooter, Writer};
use or_interchange::{fbx, LodSlot, Scene};

enum V {
    Id(i64),
    I(i32),
    D(f64),
    S(String),
    Ds(Vec<f64>),
    Is(Vec<i32>),
}

struct Node {
    name: &'static str,
    values: Vec<V>,
    children: Vec<Node>,
}

fn n(name: &'static str, values: Vec<V>, children: Vec<Node>) -> Node {
    Node {
        name,
        values,
        children,
    }
}

fn s(text: &str) -> V {
    V::S(text.to_string())
}

fn write_node(writer: &mut Writer<Cursor<Vec<u8>>>, node: &Node) {
    {
        let mut attributes = writer.new_node(node.name).unwrap();
        for value in &node.values {
            match value {
                V::Id(v) => attributes.append_i64(*v).unwrap(),
                V::I(v) => attributes.append_i32(*v).unwrap(),
                V::D(v) => attributes.append_f64(*v).unwrap(),
                V::S(v) => attributes.append_string_direct(v).unwrap(),
                V::Ds(v) => attributes
                    .append_arr_f64_from_iter(None, v.iter().copied())
                    .unwrap(),
                V::Is(v) => attributes
                    .append_arr_i32_from_iter(None, v.iter().copied())
                    .unwrap(),
            }
        }
    }
    for child in &node.children {
        write_node(writer, child);
    }
    writer.close_node().unwrap();
}

fn document(nodes: &[Node]) -> Vec<u8> {
    let mut writer = Writer::new(Cursor::new(Vec::new()), FbxVersion::V7_4).unwrap();
    for node in nodes {
        write_node(&mut writer, node);
    }
    writer.finalize(&FbxFooter::default()).unwrap().into_inner()
}

/// A `Properties70` of `P` nodes, each a name, its three descriptors and its numbers.
fn properties(rows: &[(&str, &[f64])]) -> Node {
    n(
        "Properties70",
        vec![],
        rows.iter()
            .map(|(name, numbers)| {
                let mut values = vec![s(name), s("Vector3D"), s("Vector"), s("A")];
                values.extend(numbers.iter().map(|v| V::D(*v)));
                n("P", values, vec![])
            })
            .collect(),
    )
}

/// The settings of Blender's default export: Z up, a front along -Y, X across, in centimetres.
fn blender_settings() -> Node {
    settings(2, 1, 1, -1, 0, 1, 1.0)
}

fn settings(
    up: i32,
    up_sign: i32,
    front: i32,
    front_sign: i32,
    coord: i32,
    coord_sign: i32,
    unit: f64,
) -> Node {
    let int = |name: &str, v: i32| {
        n(
            "P",
            vec![s(name), s("int"), s("Integer"), s(""), V::I(v)],
            vec![],
        )
    };
    n(
        "GlobalSettings",
        vec![],
        vec![n(
            "Properties70",
            vec![],
            vec![
                int("UpAxis", up),
                int("UpAxisSign", up_sign),
                int("FrontAxis", front),
                int("FrontAxisSign", front_sign),
                int("CoordAxis", coord),
                int("CoordAxisSign", coord_sign),
                n(
                    "P",
                    vec![
                        s("UnitScaleFactor"),
                        s("double"),
                        s("Number"),
                        s(""),
                        V::D(unit),
                    ],
                    vec![],
                ),
            ],
        )],
    )
}

fn layer(name: &'static str, mapping: &str, reference: &str, data: &[(&'static str, V)]) -> Node {
    let mut children = vec![
        n("Version", vec![V::I(101)], vec![]),
        n("Name", vec![s("")], vec![]),
        n("MappingInformationType", vec![s(mapping)], vec![]),
        n("ReferenceInformationType", vec![s(reference)], vec![]),
    ];
    for (key, value) in data {
        let value = match value {
            V::Ds(v) => V::Ds(v.clone()),
            V::Is(v) => V::Is(v.clone()),
            _ => unreachable!("a layer holds arrays"),
        };
        children.push(n(key, vec![value], vec![]));
    }
    n(name, vec![V::I(0)], children)
}

fn geometry(
    id: i64,
    name: &str,
    vertices: Vec<f64>,
    polygons: Vec<i32>,
    layers: Vec<Node>,
) -> Node {
    let mut children = vec![
        n("Vertices", vec![V::Ds(vertices)], vec![]),
        n("PolygonVertexIndex", vec![V::Is(polygons)], vec![]),
    ];
    children.extend(layers);
    n(
        "Geometry",
        vec![V::Id(id), s(&format!("{name}\0\u{1}Geometry")), s("Mesh")],
        children,
    )
}

fn model(id: i64, name: &str, subclass: &str, rows: &[(&str, &[f64])]) -> Node {
    n(
        "Model",
        vec![V::Id(id), s(&format!("{name}\0\u{1}Model")), s(subclass)],
        vec![n("Version", vec![V::I(232)], vec![]), properties(rows)],
    )
}

/// `child` is connected to `parent`, which is the direction every FBX connection of an object reads.
fn connect(child: i64, parent: i64) -> Node {
    n("C", vec![s("OO"), V::Id(child), V::Id(parent)], vec![])
}

/// The six faces of a cube of half-width `half`, each a quad with its own normal and the same four coordinates.
struct Cube {
    vertices: Vec<f64>,
    polygons: Vec<i32>,
    normals: Vec<f64>,
    uvs: Vec<f64>,
    uv_index: Vec<i32>,
}

fn cube(half: f64) -> Cube {
    let mut out = Cube {
        vertices: Vec::new(),
        polygons: Vec::new(),
        normals: Vec::new(),
        uvs: vec![0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0],
        uv_index: Vec::new(),
    };
    for i in 0..8 {
        for axis in 0..3 {
            out.vertices
                .push(if i >> axis & 1 == 1 { half } else { -half });
        }
    }
    let point = |axis: usize, sign: i32, u: i32, v: i32| -> i32 {
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut bits = [0; 3];
        bits[axis] = i32::from(sign > 0);
        bits[a] = i32::from(u > 0);
        bits[b] = i32::from(v > 0);
        bits[0] | bits[1] << 1 | bits[2] << 2
    };
    for axis in 0..3 {
        for sign in [1, -1] {
            // Counter-clockwise seen from outside: (u, v) in the cyclic order, reversed for the far side.
            let mut ring = [(-1, -1), (1, -1), (1, 1), (-1, 1)];
            if sign < 0 {
                ring.reverse();
            }
            for (corner, (u, v)) in ring.iter().enumerate() {
                let last = corner == 3;
                let p = point(axis, sign, *u, *v);
                out.polygons.push(if last { !p } else { p });
                let mut normal = [0.0; 3];
                normal[axis] = f64::from(sign);
                out.normals.extend(normal);
                out.uv_index.push(corner as i32);
            }
        }
    }
    out
}

/// A cube as Blender writes one: normals and coordinates mapped by polygon vertex.
fn cube_file(settings: Node, unit_half: f64) -> Vec<u8> {
    let cube = cube(unit_half);
    document(&[
        settings,
        n(
            "Objects",
            vec![],
            vec![
                geometry(
                    10,
                    "Cube",
                    cube.vertices.clone(),
                    cube.polygons.clone(),
                    vec![
                        layer(
                            "LayerElementNormal",
                            "ByPolygonVertex",
                            "Direct",
                            &[("Normals", V::Ds(cube.normals.clone()))],
                        ),
                        layer(
                            "LayerElementUV",
                            "ByPolygonVertex",
                            "IndexToDirect",
                            &[
                                ("UV", V::Ds(cube.uvs.clone())),
                                ("UVIndex", V::Is(cube.uv_index.clone())),
                            ],
                        ),
                    ],
                ),
                model(20, "Cube", "Mesh", &[]),
            ],
        ),
        n("Connections", vec![], vec![connect(10, 20), connect(20, 0)]),
    ])
}

fn load(bytes: &[u8]) -> Scene {
    fbx::load(bytes).unwrap_or_else(|e| panic!("the FBX was refused: {e}"))
}

fn refusal(bytes: &[u8]) -> String {
    match fbx::load(bytes) {
        Ok(_) => panic!("the FBX was read and was expected to be refused"),
        Err(e) => e.to_string(),
    }
}

/// Whether a triangle's right-hand-rule facing agrees with the normals its vertices state, which is
/// what says the winding survived the transform into the drawable's space.
fn faces_agree(scene: &Scene) -> bool {
    scene.primitives().all(|p| {
        p.indices.as_chunks::<3>().0.iter().all(|t| {
            let at = |i: u32| p.positions[i as usize];
            let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
            let edge =
                |from: [f32; 3], to: [f32; 3]| [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
            let (u, v) = (edge(a, b), edge(b, c));
            let facing = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let normal = p.normals[t[0] as usize];
            facing[0] * normal[0] + facing[1] * normal[1] + facing[2] * normal[2] > 0.0
        })
    })
}

#[test]
fn a_cube_as_blender_writes_it_comes_in_as_one_mesh_in_metres() {
    // Half a metre either side, as centimetres, which is what the file's unit says.
    let scene = load(&cube_file(blender_settings(), 50.0));

    assert_eq!(scene.objects.len(), 1);
    let object = &scene.objects[0];
    assert_eq!(object.meshes.len(), 1);
    assert_eq!(object.meshes[0].name, "Cube");
    assert_eq!(object.meshes[0].primitives.len(), 1);
    let p = &object.meshes[0].primitives[0];

    // Six quads are twelve triangles, and every corner states a normal of its own, so no
    // vertex is shared: 24.
    assert_eq!(p.triangle_count(), 12);
    assert_eq!(p.vertex_count(), 24);
    assert_eq!(p.normals.len(), 24);
    for position in &p.positions {
        assert!(
            position.iter().all(|c| (c.abs() - 0.5).abs() < 1e-6),
            "{position:?}"
        );
    }
    assert!(p.normals.iter().all(|n| {
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        (length - 1.0).abs() < 1e-5
    }));
    assert!(
        faces_agree(&scene),
        "the winding disagrees with the normals"
    );

    // One set of coordinates, on the channel the first one takes, with V turned over.
    assert_eq!(p.uvs.len(), 1);
    assert_eq!(p.uv_channels, vec![6]);
    assert!(p.uvs[0]
        .iter()
        .all(|uv| (0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1])));
    // The first corner states (0, 0), which is the bottom left of the image and so V = 1 from the top.
    assert_eq!(p.uvs[0][0], [0.0, 1.0]);
    assert_eq!(object.meshes[0].lod, LodSlot::Level(0));
    assert!(scene.dropped.is_empty(), "{:?}", scene.dropped);
}

#[test]
fn a_left_handed_file_is_mirrored_and_its_winding_is_turned_with_it() {
    // The same axes with the front reversed make the triple left-handed.
    let bytes = cube_file(settings(2, 1, 1, 1, 0, 1, 1.0), 50.0);
    let scene = load(&bytes);
    assert!(faces_agree(&scene), "a mirrored file came in inside out");
}

#[test]
fn a_file_that_is_not_a_binary_fbx_of_a_version_it_reads_is_refused_by_name() {
    assert!(refusal(b"; FBX 7.3.0 project file\n").contains("ASCII"));
    assert!(refusal(b"GIF89a").contains("not a binary FBX"));
    assert!(refusal(b"").contains("not a binary FBX"));

    let mut old = cube_file(blender_settings(), 50.0);
    // The version word follows the 23-byte header.
    old[23..27].copy_from_slice(&6100u32.to_le_bytes());
    let why = refusal(&old);
    assert!(why.contains("6.1") && why.contains("7.1"), "{why}");

    // Cut short, it does not parse and does not panic.
    let whole = cube_file(blender_settings(), 50.0);
    assert!(refusal(&whole[..whole.len() / 2]).contains("does not parse"));
}

#[test]
fn a_polygon_naming_a_point_the_mesh_does_not_have_is_refused() {
    let bytes = document(&[
        blender_settings(),
        n(
            "Objects",
            vec![],
            vec![
                geometry(10, "Bad", vec![0.0; 9], vec![0, 1, !7], vec![]),
                model(20, "Bad", "Mesh", &[]),
            ],
        ),
        n("Connections", vec![], vec![connect(10, 20)]),
    ]);
    let why = refusal(&bytes);
    assert!(why.contains("control point 7 of 3"), "{why}");
}

#[test]
fn a_cycle_of_parents_and_a_very_deep_chain_are_read_without_overflowing() {
    let mesh = |extra_models: Vec<Node>, links: Vec<Node>| {
        let mut objects = vec![
            geometry(
                10,
                "Pin",
                vec![0.0, 0.0, 0.0, 100.0, 0.0, 0.0, 0.0, 100.0, 0.0],
                vec![0, 1, !2],
                vec![],
            ),
            model(
                20,
                "Pin",
                "Mesh",
                &[("Lcl Translation", &[0.0, 0.0, 100.0])],
            ),
        ];
        objects.extend(extra_models);
        let mut connections = vec![connect(10, 20)];
        connections.extend(links);
        load(&document(&[
            blender_settings(),
            n("Objects", vec![], objects),
            n("Connections", vec![], connections),
        ]))
    };

    // The mesh hangs from a model that hangs from the mesh.
    let cycle = mesh(
        vec![model(
            30,
            "Loop",
            "Null",
            &[("Lcl Translation", &[100.0, 0.0, 0.0])],
        )],
        vec![connect(20, 30), connect(30, 20)],
    );
    assert_eq!(cycle.primitives().count(), 1);

    // Twenty thousand models deep: far past any rig, and a recursion that would not come back.
    let chain: Vec<Node> = (0..20_000)
        .map(|i| {
            model(
                100 + i,
                "Link",
                "Null",
                &[("Lcl Translation", &[1.0, 0.0, 0.0])],
            )
        })
        .collect();
    let mut links: Vec<Node> = (0..19_999).map(|i| connect(100 + i, 101 + i)).collect();
    links.push(connect(20, 100));
    assert_eq!(mesh(chain, links).primitives().count(), 1);
}

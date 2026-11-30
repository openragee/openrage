use super::*;

const OWNER: u32 = 0x7D8F_3DB3;

/// A cloth head of type `kind` over its root of `root` bytes, its block map after the root.
fn head(kind: u8, root: usize) -> Image {
    let mut img = Image::default();
    img.alloc(root);
    let map = img.alloc(0x10);
    img.bytes[map + 8] = 1;
    img.bytes[map + 9] = u8::from(kind == 3);
    img.ptr(0x08, map);
    img.bytes[0x1A] = kind;
    img.u32(0x1C, OWNER);
    img
}

/// The array of 16-byte `records` past the root, stated at `at`.
fn array16(img: &mut Image, at: usize, records: &[[u32; 4]]) {
    let target = img.alloc(16 * records.len());
    for (i, r) in records.iter().enumerate() {
        for (k, w) in r.iter().enumerate() {
            img.u32(target + 16 * i + 4 * k, *w);
        }
    }
    img.ptr(at, target);
    img.u16(at + 8, records.len() as u16);
    img.u16(at + 10, records.len() as u16);
}

fn f(x: f32) -> u32 {
    x.to_bits()
}

const VERTICES: [[f32; 4]; 3] = [
    [0.0, 0.0, 0.0, 1.0],
    [1.0, 0.0, 0.0, 0.5],
    [0.0, 2.0, 0.0, 0.25],
];

fn edges_body() -> Image {
    let mut img = head(2, 0x7A0);
    let vertices: Vec<[u32; 4]> = VERTICES.iter().map(|v| v.map(f)).collect();
    array16(&mut img, 0x28, &vertices);
    let edges = [
        [1 << 16, f(1.0), f(0.5), 7],
        [1 | 2 << 16, f(5f32.sqrt()), f(0.25), 9],
        [0, f(1.0), 0, 0],
    ];
    array16(&mut img, 0x38, &edges);
    img
}

#[test]
fn a_type_2_cloth_reads_its_vertices_and_edges_and_the_scan_s_role_reaches_it() {
    let img = edges_body();
    let signature = Rpf9Signature::of(&img.bytes, img.bytes.len() as u64).expect("a signature");
    let Ok(Resource::Cloth(cloth)) = read(signature, &img.bytes, Some(&[])) else {
        panic!("a cloth record for signature {signature}");
    };
    assert_eq!((cloth.flag, cloth.owner, cloth.record), (0, OWNER, None));
    let ClothKind::Edges { vertices, edges } = cloth.kind else {
        panic!("type 2: {:?}", cloth.kind);
    };
    assert_eq!(vertices, VERTICES);
    assert_eq!(edges.len(), 3);
    assert_eq!(edges[1].indices, [1, 2]);
    assert_eq!(
        (edges[1].length, edges[1].weight, edges[1].word),
        (5f32.sqrt(), 0.25, 9)
    );
}

#[test]
fn a_cloth_head_outside_the_measured_ones_is_refused() {
    let refused = |img: &Image| {
        matches!(
            read_cloth(&img.bytes, Some(&[])),
            Err(HeaderlessError::Cloth(_))
        )
    };
    let mut img = edges_body();
    // An edge to a vertex past the count.
    let edges = u64_at(&img.bytes, 0x38) as usize & 0x0FFF_FFFF;
    img.u16(edges, 5);
    assert!(refused(&img));
    for (at, byte) in [(0x1A, 4u8), (0x1A, 6), (0x18, 3), (0x1C, 0x11)] {
        let mut img = edges_body();
        img.bytes[at] = byte;
        assert!(refused(&img), "byte {at:#X} = {byte}");
    }
    // A flag with no record at 0x10.
    let mut img = edges_body();
    img.bytes[0x18] = 1;
    assert!(refused(&img));
    // A physical section, which only type 3 has.
    let img = edges_body();
    assert!(matches!(
        read_cloth(&img.bytes, Some(&[0; 16])),
        Err(HeaderlessError::Cloth(_))
    ));
}

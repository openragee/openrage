use super::*;

/// Where a pointer at `at` of `img` aims.
fn aimed(img: &Image, at: usize) -> usize {
    u64_at(&img.bytes, at) as usize & 0x0FFF_FFFF
}

fn composite_of(img: &Image, root: usize) -> usize {
    aimed(img, aimed(img, root + 0x10) + 0x20)
}

fn bones_of(bytes: &[u8]) -> Vec<Bone> {
    read_skeleton(bytes, true)
        .expect("the skeleton reads")
        .expect("a skeleton")
        .bones
}

fn near(a: &[f32], b: &[f32]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
}

/// Child 2's place, half a metre above the root bone, which [`two_groups`]'s second group is on.
const ABOVE_ROOT: [f32; 3] = [0.0, 0.0, 1.5];

/// [`fragment`] with no vehicle glass and a second group on the root bone, holding a third child the
/// composite lists: a sphere half a metre up, given its own BVH leaf beside child 0's.
fn two_groups() -> (Image, Vec<u8>, usize, usize) {
    let (mut img, phys, parts) = fragment();
    img.u64(parts.root + 0xF0, 0);
    let composite = composite_of(&img, parts.root);
    let geometry = u64_at(&img.bytes, aimed(&img, composite + 0x70));
    let sphere = sphere_into(&mut img, [0.0; 3]);
    let pointers = img.alloc(16);
    img.u64(pointers, geometry);
    img.ptr(pointers + 8, sphere);
    let matrices = img.alloc(128);
    let first = img.bytes[parts.matrices..parts.matrices + 64].to_vec();
    img.put(matrices, &first);
    for r in 0..3 {
        img.put(matrices + 64 + 20 * r, &1.0f32.to_le_bytes());
    }
    img.vec3(matrices + 64 + 48, ABOVE_ROOT);
    let flags = img.alloc(32);
    img.u64(flags, 0x13);
    img.u64(flags + 16, 0x21);
    let nodes = img.alloc(48);
    img.u16(nodes + 0xC, 3);
    img.u16(nodes + 16 + 0xE, 1);
    img.u16(nodes + 32 + 0xC, 1);
    img.u16(nodes + 32 + 0xE, 1);
    let bvh = img.alloc(0x70);
    img.ptr(bvh + 0x50, nodes);
    img.u32(bvh + 0x58, 3);
    img.ptr(composite + 0x70, pointers);
    img.ptr(composite + 0x78, matrices);
    img.ptr(composite + 0x80, matrices);
    img.ptr(composite + 0x88, flags);
    img.ptr(composite + 0xA0, bvh);
    img.u16(composite + 0x98, 2);
    img.u16(composite + 0x9A, 2);

    let children = img.alloc(0x50 * 3);
    let held = img.bytes[parts.children..parts.children + 0xA0].to_vec();
    img.put(children, &held);
    let c = children + 0xA0;
    img.put(c + 12, &1.0f32.to_le_bytes());
    img.vec3(c + 0x10, [0.0, 0.0, 0.5]);
    img.put(c + 0x2C, &1.0f32.to_le_bytes());
    img.ptr(c + 0x30, sphere);
    img.u64(c + 0x38, 0x21);
    img.u16(c + 0x48, 1);
    img.u16(c + 0x4A, 1);
    img.ptr(parts.root + 0x28, children);
    let archetype = aimed(&img, parts.root + 0x10);
    let mass = MASSES[0] + 1.0;
    img.put(archetype + 0x4C, &mass.to_le_bytes());
    img.put(archetype + 0x5C, &(1.0 / mass).to_le_bytes());

    let groups = img.alloc(0x70 * 2);
    let held = img.bytes[parts.groups..parts.groups + 0x70].to_vec();
    img.put(groups, &held);
    let g = groups + 0x70;
    img.u32(g + 0x08, name_hash32(BONES[0].name.as_bytes()));
    img.u16(g + 0x10, 0);
    for (o, x) in [
        (0x14, 0xFFFF),
        (0x16, 0xFFFF),
        (0x18, 0),
        (0x1A, 2),
        (0x1C, 3),
        (0x1E, 3),
        (0x20, 3),
    ] {
        img.u16(g + o, x);
    }
    img.u32(g + 0x24, u32::MAX);
    img.ptr(parts.root + 0x20, groups);
    for (k, x) in [2u16, 2, 2, 3].iter().enumerate() {
        img.u16(parts.root + 0x30 + 2 * k, *x);
    }
    (img, phys, composite, nodes)
}

#[test]
fn a_moved_child_s_composite_matrix_is_its_bone_times_its_transform_and_the_box_follows() {
    let (mut img, phys, parts) = fragment();
    let composite = composite_of(&img, parts.root);
    let centroid = [0.3, 0.8, 2.0];
    img.vec3(composite + 0x40, centroid);
    let mut bytes = img.bytes.clone();
    let unchanged = fragment_of(&img, &phys).expect("the fragment reads");
    write_fragment_level(&mut bytes, &phys, &unchanged).expect("nothing edited writes");
    assert_eq!(bytes, img.bytes, "an unchanged body saves byte-identical");

    let bones = bones_of(&img.bytes);
    let mut edited = fragment_of(&img, &phys).expect("the fragment reads");
    // A quarter metre along the child's own z: the head's turn about z leaves it along z.
    let to = [STEP[0], STEP[1], STEP[2] + 0.25];
    place_fragment_child(&mut edited, &bones, 0, TURN_X, to).expect("a unit turn and a step");
    let mut placed = PLACED;
    placed[3][2] += 0.25;
    let bound = edited.bound.as_ref().expect("a composite");
    for (row, want) in bound.children[0].matrix.iter().zip(placed) {
        assert!(near(row, &want), "{:?}", bound.children[0].matrix);
    }
    // The child's flat box, from (0, 0, 0) to (1, 1, 0), placed: x along y, y along z.
    let (lo, hi) = ([0.3, 0.35, 1.55], [0.3, 1.35, 2.55]);
    assert!(
        near(&bound.box_min, &lo) && near(&bound.box_max, &hi),
        "{bound:?}"
    );
    // The corner furthest from the centroid, (0.3, 1.35, 2.55).
    let far = (0.55f32 * 0.55 + 0.55 * 0.55).sqrt();
    assert!(
        (bound.radius - far).abs() < 1e-5,
        "{} for {far}",
        bound.radius
    );

    write_fragment_level(&mut bytes, &phys, &edited).expect("the move writes in place");
    assert_eq!(bytes.len(), img.bytes.len());
    let back = read_drawable_with_bound(&bytes, Some(phys.as_slice())).expect("it reads back");
    assert!(near(&back.fragment.children[0].translation, &to));
    let b = back.bound.as_ref().expect("a composite");
    for (row, want) in b.children[0].matrix.iter().zip(placed) {
        assert!(near(&row[..3], &want[..3]), "{:?}", b.children[0].matrix);
    }
    assert_eq!(
        (b.box_min, b.box_max, b.radius),
        (bound.box_min, bound.box_max, bound.radius)
    );

    let mut turned = fragment_of(&img, &phys).expect("the fragment reads");
    let half = [0.0, 0.0, 0.0, 0.5];
    assert!(
        place_fragment_child(&mut turned, &bones, 0, half, to).is_err(),
        "not a unit turn"
    );
    assert!(
        place_fragment_child(&mut turned, &bones, 2, TURN_X, to).is_err(),
        "no third child"
    );
}

/// A vehicle glass window of `child` whose header's first byte is `mark`, its map one blank row.
fn glass_window(child: u16, mark: u8) -> GlassWindow {
    let mut header = [0u8; 0x70];
    header[0] = mark;
    header[0x40..0x44].copy_from_slice(b"CWGV");
    header[0x44..0x46].copy_from_slice(&child.to_le_bytes());
    header[0x48..0x4A].copy_from_slice(&1u16.to_le_bytes());
    header[0x4A..0x4C].copy_from_slice(&1u16.to_le_bytes());
    // The row table's one offset, then the blank row's one byte.
    header[0x4C..0x4E].copy_from_slice(&3u16.to_le_bytes());
    GlassWindow {
        header,
        rows: vec![GlassRow::Blank],
    }
}

/// Each window of `level`'s vehicle glass: its child and its mark.
fn windows(level: &DrawableWithBound) -> Vec<(u16, u8)> {
    match &level.fragment.vehicle_glass {
        Some(Ok(g)) => g.windows.iter().map(|w| (w.child(), w.header[0])).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn a_group_change_renumbers_the_vehicle_glass_windows_and_keeps_them_ascending() {
    let (mut img, phys, ..) = two_groups();
    let glass = VehicleGlass {
        stride: 0x70,
        after_offsets: 0,
        windows: vec![glass_window(0, 0xA0), glass_window(2, 0xB2)],
    };
    let block = glass.encode();
    let at = img.alloc(block.len());
    img.put(at, &block);
    let root = 0;
    img.ptr(root + 0xF0, at);
    let read = fragment_of(&img, &phys).expect("the built fragment reads");
    assert!(matches!(&read.fragment.vehicle_glass, Some(Ok(g)) if *g == glass));

    let bones = bones_of(&img.bytes);
    let mut edited = fragment_of(&img, &phys).expect("the built fragment reads");
    let (q, t) = fragment_child_local_in(&edited.fragment, &bones, 0, 1).expect("both bones turn");
    let now = regroup_fragment_child(&mut edited, 0, 1, 1, q, t).expect("a group change");
    assert_eq!(now, 2);
    // The children are 1, 2, 0 in that order: child 2's window is child 1's, child 0's child 2's.
    assert_eq!(windows(&edited), [(1, 0xB2), (2, 0xA0)]);

    let mut bytes = img.bytes.clone();
    write_fragment_level(&mut bytes, &phys, &edited).expect("the group change writes its glass");
    assert_eq!(bytes.len(), img.bytes.len());
    let back = read_drawable_with_bound(&bytes, Some(phys.as_slice())).expect("it reads back");
    assert_eq!(windows(&back), windows(&edited));
    let Some(Ok(written)) = &edited.fragment.vehicle_glass else {
        panic!("the edit holds its glass");
    };
    let encoded = written.encode();
    assert_eq!(
        encoded.len(),
        block.len(),
        "a renumbering keeps the block's length"
    );
    assert_eq!(&bytes[at..at + encoded.len()], encoded.as_slice());
    for mark in [0xA0, 0xB2] {
        let word = |level: &DrawableWithBound| {
            let (child, _) = *windows(level)
                .iter()
                .find(|w| w.1 == mark)
                .expect("the window");
            level.fragment.children[usize::from(child)].bound_word
        };
        assert_eq!(
            word(&back),
            word(&read),
            "window {mark:#X} is the child it was"
        );
    }

    // A glass the edit holds that is not the renumbering is refused at the save.
    let mut stale = fragment_of(&img, &phys).expect("the built fragment reads");
    regroup_fragment_child(&mut stale, 0, 1, 1, q, t).expect("a group change with glass");
    stale.fragment.vehicle_glass = Some(Ok(glass));
    assert!(write_fragment_level(&mut img.bytes.clone(), &phys, &stale).is_err());

    // Undone as the history does it, the glass is the one read and the body saves unchanged.
    let was = &read.fragment.children[0];
    regroup_fragment_child(&mut edited, now, 0, 0, was.rotation, was.translation)
        .expect("the group change undone");
    assert_eq!(windows(&edited), windows(&read));
    let mut again = img.bytes.clone();
    write_fragment_level(&mut again, &phys, &edited).expect("the undone edit writes");
    assert_eq!(
        again, img.bytes,
        "an undone group change saves byte-identical"
    );
}

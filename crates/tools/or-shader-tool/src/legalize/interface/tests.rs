use super::*;
use crate::legalize::{instructions, legalize};
use crate::spirv_testing::{
    dwords, naga_validates, naga_validates_without_clip_distance, op, vertex_with_clip_distance,
};

/// A fragment shader that passes a vec3 and a float, which a translator would put at one location as two variables, to a vec3 and a float at another.
///
/// `second_input_is_uint` makes the inputs unmergeable; `through_chains` reaches the vec3's second component with an access chain.
fn split_fragment(second_input_is_uint: bool, through_chains: bool) -> Vec<u8> {
    let mut words = vec![0x0723_0203, 0x0001_0000, 0, 40, 0];
    words.extend(op(17, &[1]));
    words.extend(op(14, &[0, 1]));
    let mut entry_words = vec![4, 1];
    entry_words.extend(crate::spirv_testing::string("main"));
    entry_words.extend([10, 11, 12, 13]);
    words.extend(op(15, &entry_words));
    words.extend(op(16, &[1, 7]));
    for (var, location, component) in [(10, 1, 0), (11, 1, 3), (12, 0, 0), (13, 0, 3)] {
        words.extend(op(71, &[var, 30, location]));
        words.extend(op(71, &[var, 31, component]));
    }
    // The two inputs are interpolated without perspective.
    words.extend(op(71, &[10, 13]));
    words.extend(op(71, &[11, 13]));
    words.extend(op(19, &[2]));
    words.extend(op(33, &[3, 2]));
    words.extend(op(22, &[4, 32]));
    words.extend(op(21, &[16, 32, 0]));
    words.extend(op(23, &[5, 4, 3]));
    let second = if second_input_is_uint { 16 } else { 4 };
    words.extend(op(32, &[6, 1, 5]));
    words.extend(op(32, &[7, 1, second]));
    words.extend(op(32, &[8, 3, 5]));
    words.extend(op(32, &[9, 3, 4]));
    words.extend(op(59, &[6, 10, 1]));
    words.extend(op(59, &[7, 11, 1]));
    words.extend(op(59, &[8, 12, 3]));
    words.extend(op(59, &[9, 13, 3]));
    words.extend(op(43, &[16, 20, 1]));
    words.extend(op(32, &[21, 1, 4]));
    words.extend(op(32, &[22, 3, 4]));
    words.extend(op(54, &[2, 1, 0, 3]));
    words.extend(op(248, &[14]));
    if through_chains {
        words.extend(op(65, &[21, 25, 10, 20]));
        words.extend(op(61, &[4, 26, 25]));
        words.extend(op(65, &[22, 27, 12, 20]));
        words.extend(op(62, &[27, 26]));
    }
    words.extend(op(61, &[5, 15, 10]));
    words.extend(op(62, &[12, 15]));
    if second_input_is_uint {
        words.extend(op(61, &[16, 28, 11]));
        words.extend(op(112, &[4, 29, 28]));
        words.extend(op(62, &[13, 29]));
    } else {
        words.extend(op(61, &[4, 16 + 14, 11]));
        words.extend(op(62, &[13, 30]));
    }
    words.extend(op(253, &[]));
    words.extend(op(56, &[]));
    dwords(&words)
}

fn words_of(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

#[test]
fn naga_refuses_two_variables_at_one_location_until_they_are_merged() {
    let original = split_fragment(false, false);
    let before = naga_validates(&original).unwrap_err();
    assert!(before.contains("BindingCollision"), "{before}");
    let (legal, lowerings) = legalize(&original).unwrap();
    let module = naga_validates(&legal).expect("naga validates the merged module");
    assert_eq!(
        (
            lowerings.interface_groups_merged,
            lowerings.interface_groups_kept
        ),
        (2, 0)
    );
    let arguments = &module.entry_points[0].function.arguments;
    assert_eq!(arguments.len(), 1, "one input variable now");
    let Some(naga::Binding::Location {
        location,
        interpolation,
        ..
    }) = &arguments[0].binding
    else {
        panic!("a location binding");
    };
    assert_eq!(*location, 1);
    assert_eq!(*interpolation, Some(naga::Interpolation::Linear));
    assert!(matches!(
        module.types[arguments[0].ty].inner,
        naga::TypeInner::Vector {
            size: naga::VectorSize::Quad,
            ..
        }
    ));
}

#[test]
fn the_id_bound_grows_to_cover_the_ids_the_merge_takes() {
    let original = split_fragment(false, false);
    let (legal, _) = legalize(&original).unwrap();
    assert!(words_of(&legal)[3] > words_of(&original)[3]);
}

/// The storage class of every global variable, and of every pointer type, in a module.
fn storage_classes(words: &[u32]) -> (HashMap<u32, u32>, HashMap<u32, u32>) {
    let mut variables = HashMap::new();
    let mut pointers = HashMap::new();
    for inst in instructions(words).unwrap() {
        match opcode(inst) {
            OP_VARIABLE => {
                variables.insert(inst[2], inst[3]);
            }
            OP_TYPE_POINTER => {
                pointers.insert(inst[1], inst[2]);
            }
            _ => {}
        }
    }
    (variables, pointers)
}

#[test]
fn a_store_through_an_access_chain_into_a_dropped_clip_distance_is_retyped() {
    let original = vertex_with_clip_distance(true);
    assert!(naga_validates_without_clip_distance(&original).is_err());
    let (legal, lowerings) = legalize(&original).unwrap();
    naga_validates_without_clip_distance(&legal).expect("valid once the pointer is private");
    assert_eq!(lowerings.clip_distances_dropped, 1);
    let words = words_of(&legal);
    let (variables, pointers) = storage_classes(&words);
    let chains: Vec<&[u32]> = instructions(&words)
        .unwrap()
        .into_iter()
        .filter(|i| opcode(i) == OP_ACCESS_CHAIN && variables.get(&i[3]) == Some(&STORAGE_PRIVATE))
        .collect();
    assert_eq!(chains.len(), 1);
    assert_eq!(pointers[&chains[0][1]], STORAGE_PRIVATE);
}

/// A global section with two of each type a builder looks for, the way a pass leaves one ahead of the translator's own, then the first function.
fn duplicated_types() -> Vec<Vec<u32>> {
    vec![
        vec![head(OP_TYPE_FLOAT, 3), 1, 32],
        vec![head(OP_TYPE_POINTER, 4), 2, STORAGE_PRIVATE, 1],
        vec![head(OP_TYPE_POINTER, 4), 3, STORAGE_PRIVATE, 1],
        vec![head(OP_TYPE_VECTOR, 4), 4, 1, 4],
        vec![head(OP_TYPE_VECTOR, 4), 5, 1, 4],
        vec![head(OP_FUNCTION, 5), 6, 7, 0, 8],
    ]
}

/// A builder over `insts`, whose hash maps iterate in an order of their own.
fn builder_over<'a>(insts: &[Vec<u32>], bound: &'a mut u32) -> Builder<'a> {
    let scanned = scan(insts);
    Builder {
        bound,
        tys: scanned.tys,
        defined_at: scanned.defined_at,
        private_pointers: HashMap::new(),
        before: BTreeMap::new(),
    }
}

#[test]
fn a_type_declared_twice_is_reused_by_its_first_id_whatever_order_the_maps_iterate_in() {
    let insts = duplicated_types();
    for _ in 0..200 {
        let mut bound = 20;
        let mut builder = builder_over(&insts, &mut bound);
        assert_eq!(builder.private_pointer(1, 5), 2);
        assert_eq!(builder.vec4_of(1, 5), 4);
        assert!(builder.before.is_empty(), "nothing new was declared");
    }
}

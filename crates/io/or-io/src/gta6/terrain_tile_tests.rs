use super::*;

fn structure(fields: Vec<(u32, Value)>) -> Value {
    let mut of = MetaInstance::new("made_up");
    of.fields = fields
        .into_iter()
        .map(|(hash, v)| (name(hash), v))
        .collect();
    Value::Struct(Box::new(of))
}

fn root(value: Value) -> MetaInstance {
    match value {
        Value::Struct(of) => *of,
        _ => unreachable!(),
    }
}

fn layer(first: f32) -> Value {
    let members = LAYER_MEMBERS.iter().enumerate().map(|(i, (hash, floats))| {
        let v = first + i as f32;
        let value = match floats {
            4 => Value::Vec4([v, v + 0.25, v + 0.5, v + 0.75]),
            _ => Value::Float(f64::from(v)),
        };
        (*hash, value)
    });
    structure(members.collect())
}

fn material_tree(masks: usize) -> MetaInstance {
    let mut keys: Vec<Value> = (1..=11).map(|k| Value::UInt(0x100 + k)).collect();
    keys[7] = Value::UInt(name_hash64(b"n04_w19_tint"));
    keys.push(Value::Null);
    let names: Vec<Value> = (1..=12).map(|k| Value::UInt(k * 3)).collect();
    let textures = |i: u64| {
        let fields = (0..3).flat_map(|k| {
            [
                (TEXTURE_NAMES[k], Value::UInt(i * 10 + k as u64)),
                (TEXTURE_KEYS[k], Value::UInt(0xABC0 + i * 10 + k as u64)),
            ]
        });
        structure(fields.collect())
    };
    let mask = |i: u64| structure(vec![(MASK, Value::UInt(1 << i))]);
    root(structure(vec![
        (SLOT_NAMES, Value::Array(names)),
        (SLOT_KEYS, Value::Array(keys)),
        (LAYERS, Value::Array(vec![layer(1.0), layer(100.0)])),
        (LAYER_TEXTURES, Value::Array((0..2).map(textures).collect())),
        (
            LAYER_MASKS,
            Value::Array((0..masks as u64).map(mask).collect()),
        ),
    ]))
}

#[test]
fn a_tile_s_material_states_its_slots_and_its_layers_in_record_order() {
    let material = TileMaterial::from_tree(&material_tree(2)).expect("the material reads");
    assert_eq!(material.slot_names[0], 3);
    assert_eq!(material.slot_keys[0], 0x101);
    assert_eq!(material.slot_keys[11], 0, "an empty slot is nought");
    assert_eq!(material.layers.len(), 2);
    // The first member is four floats, the scale and offset; the next starts at the fifth.
    assert_eq!(&material.layers[0][..5], &[1.0, 1.25, 1.5, 1.75, 2.0]);
    // The last three members are four floats each, ending the 28.
    assert_eq!(material.layers[1][27], 115.75);
    assert_eq!(material.textures[1].names, [10, 11, 12]);
    assert_eq!(material.textures[1].keys, [0xABCA, 0xABCB, 0xABCC]);
    assert_eq!(material.masks, [1, 2]);
    assert!(material.is_of("n04_w19"));
    assert!(!material.is_of("n04_w18"));
    // Every layer has its textures and its mask, or the body is refused.
    assert!(TileMaterial::from_tree(&material_tree(1)).is_err());
}

#[test]
fn bytes_that_are_no_table_form_document_are_refused() {
    assert!(TileBounds::open(b"PSIN but nothing after it").is_err());
    assert!(TileMaterial::open(&[0u8; 64]).is_err());
}

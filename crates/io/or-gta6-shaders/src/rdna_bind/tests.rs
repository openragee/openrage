use super::*;

/// A package of `len` bytes whose list words state `count` records at `at`, with `list` written there.
fn package(len: usize, at: u64, count: u32, list: &[[u32; 5]]) -> Vec<u8> {
    let mut bytes = vec![0xA5u8; len];
    bytes[LIST_AT..LIST_AT + 8].copy_from_slice(&at.to_le_bytes());
    bytes[LIST_COUNT..LIST_COUNT + 4].copy_from_slice(&count.to_le_bytes());
    let start = PACKAGE_BASE.wrapping_add(at as usize);
    for (i, word) in list.iter().flatten().enumerate() {
        let at = start + 4 * i;
        if let Some(slot) = bytes.get_mut(at..at + 4) {
            slot.copy_from_slice(&word.to_le_bytes());
        }
    }
    bytes
}

fn record(class: Class, register: u32, root: u8, offset: u32) -> Record {
    Record {
        class,
        register,
        root,
        offset,
        dwords: 4,
        stride: 0,
    }
}

fn resource(code: u8, slot: u16, name_hash: u32) -> Sgd5Resource {
    Sgd5Resource {
        code,
        flags: 0,
        slot,
        members: 0,
        buffer_size: 64,
        name_hash,
        semantic_hash: name_hash,
    }
}

#[test]
fn a_package_with_no_list_binds_nothing_and_a_bad_one_is_refused() {
    assert_eq!(records(&package(0x200, NO_LIST, 3, &[])), Ok(Vec::new()));
    assert_eq!(records(&[0u8; 0xF8]), Err(RecordError::Short));
    // Two records stated where one fits.
    let list = [[0x300, 0, 1, 4, 0x0808]];
    assert_eq!(
        records(&package(0x110 + 20, 0x100, 2, &list)),
        Err(RecordError::Outside {
            at: 0x100,
            count: 2
        })
    );
    let list = [[0x302, 0, 1, 0, 0x0804], [0x777, 0, 1, 0, 0x0804]];
    assert_eq!(
        records(&package(0x200, 0x100, 2, &list)),
        Err(RecordError::Type {
            index: 1,
            word: 0x777
        })
    );
}

#[test]
fn bytes_that_are_no_container_are_refused_before_anything_is_bound() {
    let bytes: Vec<u8> = (0..96u8).map(|i| i.wrapping_mul(29) ^ 0x3C).collect();
    let refusal = bind(&bytes, &Sgd5Table::default(), None).unwrap_err();
    assert_eq!(refusal, Unbound::Container(ContainerError::NotDxbc));
}

#[test]
fn a_mesh_program_s_user_registers_are_numbered_eight_below_the_registers_its_code_names() {
    let records = [
        record(Class::Cbv, 3, 9, 160),
        record(Class::Address, 5, 11, 0),
    ];
    let table = Sgd5Table {
        resources: vec![
            resource(0x30, 3, 0xA000_0001),
            resource(0x07, 5, 0xA000_0002),
        ],
        ..Sgd5Table::default()
    };
    let name = |place: Place, kind: ShaderKind| match join(numbered(place, kind), &records, &table)
    {
        Join::Named { named, .. } => Some(named.name_hash),
        _ => None,
    };
    let table_at = |root: u8| Place::Table { root, offset: 160 };
    // The code of a mesh program reaches user register 9's table through s17, and 11's address through s19.
    assert_eq!(name(table_at(17), ShaderKind::Mesh), Some(0xA000_0001));
    assert_eq!(
        name(Place::Address { root: 19 }, ShaderKind::Mesh),
        Some(0xA000_0002)
    );
    assert_eq!(name(table_at(9), ShaderKind::Mesh), None);
    // A pixel and a vertex program name the register itself.
    assert_eq!(name(table_at(9), ShaderKind::Pixel), Some(0xA000_0001));
    assert_eq!(name(table_at(17), ShaderKind::Vertex), None);
    // A register below the shift is no user register, and what has no register is left alone.
    assert_eq!(
        numbered(Place::Words { root: 3 }, ShaderKind::Mesh),
        Place::Words { root: 251 }
    );
    assert_eq!(numbered(Place::Picked, ShaderKind::Mesh), Place::Picked);
}

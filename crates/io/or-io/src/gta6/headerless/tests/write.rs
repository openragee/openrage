use super::*;

const OTHER_KEY: u64 = 0x0FED_CBA9_8765_4321;

/// The drawable's one shader with constant 0x3333_0002's three words and texture slot 0's key changed.
fn edited(d: &Drawable) -> Vec<Shader> {
    let mut shaders = d.shaders.clone();
    for p in &mut shaders[0].parameters {
        if let (0x3333_0002, ParameterValue::Constant { words, .. }) = (p.hash, &mut p.value) {
            *words = vec![0x3F80_0000, 0x4000_0000, 0x4040_0000];
        }
    }
    shaders[0].texture_keys[0] = Some(OTHER_KEY);
    shaders
}

fn not_in_place(written: Result<()>) -> bool {
    matches!(written, Err(HeaderlessError::NotInPlace(_)))
}

#[test]
fn a_drawable_s_constants_and_key_are_written_where_they_were_read_and_read_back() {
    let (img, phys, _) = drawable([1.0, 1.0, 0.0]);
    let read = read_drawable(&img.bytes, Some(&phys)).expect("the drawable reads");
    let mut same = img.bytes.clone();
    write_shaders(Rpf9Role::Drawable, &mut same, None, &read.shaders).expect("written");
    assert!(
        same == img.bytes,
        "an unchanged drawable writes its own bytes"
    );

    let shaders = edited(&read);
    let mut v = img.bytes.clone();
    write_shaders(Rpf9Role::Drawable, &mut v, None, &shaders).expect("written");
    let changed = (v.iter().zip(&img.bytes)).filter(|(a, b)| a != b).count();
    assert!(
        (1..=3 * 4 + 8).contains(&changed),
        "{changed} bytes changed, past the three words and the key"
    );
    let back = read_drawable(&v, Some(&phys)).expect("the written drawable reads");
    assert_eq!(back.shaders, shaders);
    let mut again = v.clone();
    write_shaders(Rpf9Role::Drawable, &mut again, None, &back.shaders).expect("written");
    assert!(again == v, "writing what it read back is byte-identical");
}

#[test]
fn an_edit_that_moves_anything_is_refused_by_name() {
    let (img, phys, parts) = drawable([1.0, 1.0, 0.0]);
    let read = read_drawable(&img.bytes, Some(&phys)).expect("the drawable reads");
    type Change = fn(&mut Shader);
    let tries: [(&str, Change); 4] = [
        ("a constant of another size", |s| {
            if let ParameterValue::Constant { words, .. } = &mut s.parameters[2].value {
                words.push(1);
            }
        }),
        ("a key for the empty slot", |s| {
            s.texture_keys[1] = Some(OTHER_KEY)
        }),
        ("a slot emptied", |s| s.texture_keys[0] = None),
        ("another effect", |s| s.name_hash ^= 1),
    ];
    for (what, change) in tries {
        let mut shaders = read.shaders.clone();
        change(&mut shaders[0]);
        let mut v = img.bytes.clone();
        assert!(
            not_in_place(write_shaders(Rpf9Role::Drawable, &mut v, None, &shaders)),
            "{what}"
        );
        assert!(v == img.bytes, "{what}: a refused write changed bytes");
    }

    // Both slots bound to one entry take one key only.
    let mut img = img;
    let table = u64_at(&img.bytes, parts.shader + 0x10) as usize & 0x0FFF_FFFF;
    let binding = u64_at(&img.bytes, table) as usize & 0x0FFF_FFFF;
    img.ptr(table + 8, binding);
    let read = read_drawable(&img.bytes, Some(&phys)).expect("the drawable reads");
    let mut shaders = read.shaders.clone();
    shaders[0].texture_keys[0] = Some(OTHER_KEY);
    let mut v = img.bytes.clone();
    assert!(not_in_place(write_shaders(
        Rpf9Role::Drawable,
        &mut v,
        None,
        &shaders
    )));
    shaders[0].texture_keys[1] = Some(OTHER_KEY);
    write_shaders(Rpf9Role::Drawable, &mut v, None, &shaders).expect("one key for both");
    let back = read_drawable(&v, Some(&phys)).expect("reads");
    assert_eq!(back.shaders[0].texture_keys, [Some(OTHER_KEY); 2]);
}

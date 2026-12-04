use super::super::Names;
use or_io::hash::literal_string_hash;

fn hash(text: &str) -> u32 {
    let h = literal_string_hash(text.to_ascii_lowercase().as_bytes());
    assert!(
        (0x1_0000..0xFFFF_0000).contains(&h),
        "a test text must hash large"
    );
    h
}

#[test]
fn a_table_of_likely_texts_gives_its_texts_to_the_likely_readings_alone() {
    let (one, two) = (hash("zq_likely_one"), hash("zq_likely_two"));
    let mut names = Names::default();
    let list =
        format!("hash32\ttext\tlikely\n0x{one:08X}\tzq_likely_one\n0x{two:08X}\tZQ_Likely_Two\n");
    assert_eq!(names.read_list("likely", &list), Ok(2));
    assert_eq!(names.likely_text(one), Some("zq_likely_one"));
    assert_eq!(
        names.likely_text(two),
        Some("ZQ_Likely_Two"),
        "the hash folds case"
    );
    assert_eq!(names.text(one), None, "a likely text is no stated text");
    assert!(names.texts.is_empty());
    // A stated text of the same hash goes first.
    let stated = format!("hash32\ttext\n0x{one:08X}\tzq_likely_one\n");
    assert_eq!(names.read_list("stated", &stated), Ok(1));
    assert_eq!(names.text(one), Some("zq_likely_one"));
    assert_eq!(names.likely_text(one), Some("zq_likely_one"));
}

#[test]
fn a_likely_row_must_be_the_hash_of_its_text_and_two_texts_of_one_hash_give_none() {
    let one = hash("zq_likely_one");
    let mut names = Names::default();
    let wrong = format!("hash32\ttext\tlikely\n0x{:08X}\tzq_likely_one\n", one ^ 1);
    assert!(names.read_list("wrong", &wrong).is_err());
    // An earlier list gave the hash another text (no two texts of one hash are known to write by
    // hand): one of them is the hash's by accident, and no list says which.
    let mut names = Names::default();
    names
        .likely_texts
        .insert(one, Some("zq_likely_other".to_owned()));
    let again = format!("hash32\ttext\tlikely\n0x{one:08X}\tzq_likely_one\n");
    assert_eq!(names.read_list("second", &again), Ok(0));
    assert_eq!(names.likely_text(one), None);
    // A value too small to be a name's hash has no text, as a stated one has none.
    let mut small = Names::default();
    small.likely_texts.insert(7, Some("zq_small".to_owned()));
    assert_eq!(small.likely_text(7), None);
}

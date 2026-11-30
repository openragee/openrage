//! A `.yfd` authored as a plain Rust value, with invented content: saved as a
//! whole file, reopened, edited, saved to a fixed point, peeked in place, and
//! refused where the game would misread it. Needs no game file.

use or_io::decl::{Open, Raw};
use or_io::gta5::formats;
use or_io::gta5::*;
use or_io::Generation;

fn filter(track_id_indices: Vec<TrackIdIndex>, weights: Vec<f32>) -> Option<Box<CrFrameFilterAny>> {
    Some(Box::new(CrFrameFilterAny::CrFrameFilterMultiWeight(
        CrFrameFilterMultiWeight {
            base: CrFrameFilter {
                r#type: Open::new(EFrameFilterType::MultiWeight),
                ..Default::default()
            },
            track_id_indices,
            weights,
            ..Default::default()
        },
    )))
}

/// Two filters: the first with two entries sharing one weight.
fn authored(first: [TrackIdIndex; 2]) -> CrFrameFilterDictionary {
    CrFrameFilterDictionary {
        codes: vec![0x100, 0x200],
        entries: vec![
            filter(first.to_vec(), vec![0.5]),
            filter(vec![TrackIdIndex::new(0, 3, 0)], vec![1.0]),
        ],
        ..Default::default()
    }
}

fn sorted() -> [TrackIdIndex; 2] {
    [TrackIdIndex::new(0, 10, 0), TrackIdIndex::new(1, 5, 0)]
}

fn multi(dict: &CrFrameFilterDictionary, i: usize) -> &CrFrameFilterMultiWeight {
    match dict.entries[i].as_deref() {
        Some(CrFrameFilterAny::CrFrameFilterMultiWeight(w)) => w,
        other => panic!("filter {i} is {other:?}"),
    }
}

fn payload(file: &[u8]) -> Vec<u8> {
    use or_io::container::resource::{ResourceEnvelope, Rsc7};
    let o = Rsc7::open(file).unwrap();
    let mut out = o.seal.header_bytes();
    out.extend_from_slice(&o.data);
    out
}

#[test]
fn an_authored_yfd_saves_reopens_and_reaches_a_fixed_point() {
    let dict = authored(sorted());
    let first = dict.to_bytes().unwrap();
    let reopened = CrFrameFilterDictionary::from_bytes(&first).unwrap();
    assert_eq!(reopened, dict);
    assert_eq!(multi(&reopened, 1).track_id_indices[0].id, 3);
    assert_eq!(multi(&reopened, 0).weights, [0.5]);
    assert_eq!(payload(&reopened.to_bytes().unwrap()), payload(&first));
}

#[test]
fn a_variant_is_one_call_from_the_pointer_that_holds_it() {
    let mut dict = authored(sorted());
    dict.entries[0].as_multi_weight_mut().unwrap().weights[0] = 0.75;
    assert_eq!(dict.entries[0].as_multi_weight().unwrap().weights, [0.75]);
    assert_eq!(
        dict.entries[1]
            .as_deref()
            .and_then(CrFrameFilterAny::as_multi_weight),
        Some(multi(&dict, 1))
    );

    dict.entries[1] = Some(Box::new(CrFrameFilterAny::Base(CrFrameFilter::default())));
    dict.entries.push(None);
    assert!(
        dict.entries[1].as_multi_weight().is_none(),
        "another layout"
    );
    assert!(
        dict.entries[2].as_multi_weight_mut().is_none(),
        "a null pointer"
    );
}

#[test]
fn a_refused_save_carries_its_typed_reason() {
    use or_io::gta5::frame_filter_dict::Broken;
    let [a, b] = sorted();
    let err = authored([b, a]).to_bytes().unwrap_err();
    let reason = std::error::Error::source(&err).and_then(|r| r.downcast_ref::<Broken>());
    assert_eq!(reason, Some(&Broken::Unsorted { hash: 0x100 }), "{err}");
}

#[test]
fn the_description_is_what_offset_of_says() {
    let pack = formats::format("yfd")
        .unwrap()
        .description(Generation::Gen8)
        .unwrap();
    let filter = pack.type_by_name("CrFrameFilter").unwrap();
    let selector = filter.selector.as_ref().expect("a tagged base");
    assert_eq!(selector.tag, "type");
    assert_eq!(selector.type_for(4), Some("CrFrameFilterMultiWeight"));
    let weighted = pack.type_by_name("CrFrameFilterMultiWeight").unwrap();
    assert_eq!(
        weighted.size,
        std::mem::size_of::<Raw<CrFrameFilterMultiWeight>>()
    );
    assert_eq!(
        weighted.field_by_name("weights").unwrap().offset,
        std::mem::offset_of!(Raw<CrFrameFilterMultiWeight>, weights)
    );
    let dict = pack.type_by_name("PgDictionary<CrFrameFilter>").unwrap();
    assert_eq!(dict.size, 0x40);
    assert_eq!(dict.field_by_name("codes").unwrap().offset, 0x20);
    assert!(dict.field_by_name("ref_count").is_some());
    assert!(
        matches!(
            dict.field_by_name("_pad_after_ref_count").map(|f| &f.repr),
            Some(or_io::desc::FieldRepr::Padding { size: 4 })
        ),
        "padding is described as padding, and so written as zero"
    );
}

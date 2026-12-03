use super::*;
use or_io::gta6::text::{TextEntry, TextItem};

/// A conversation body that states `labels` under `key`. The app's lines are one set, so each
/// test that adds to them states a key no other names.
fn body(key: &str, labels: &[&str]) -> Vec<u8> {
    let mut out = vec![0];
    for label in labels {
        out.extend(key.as_bytes());
        out.push(0);
        out.extend(label.as_bytes());
        out.extend([0, 0]);
    }
    out
}

/// A one-group table of `texts`, each under its label's hash.
fn table(texts: &[(u32, &str)]) -> TextTable {
    let entries = (texts.iter().enumerate())
        .map(|(slot, (key, text))| TextEntry {
            key: *key,
            group: 0,
            slot: slot as u8,
            item: TextItem::Text((*text).to_string()),
        })
        .collect();
    TextTable { groups: 1, entries }
}

fn zlib(offset: u64, content: Rpf9Content, inflated: u64) -> Rpf9ScanFind {
    Rpf9ScanFind {
        offset,
        kind: Rpf9BodyKind::Zlib(Rpf9ZlibRun {
            content,
            chunks: 1,
            stored_pieces: 0,
            first_chunk_len: 8,
            first_chunk_inflated: inflated,
            inflated,
            signature: None,
            resource: None,
        }),
        span: 16,
        stored_len: Some(8),
        inflated_len: Some(inflated),
        container: None,
    }
}

#[test]
fn a_conversation_body_s_lines_name_a_text_row_and_tag_an_exported_stream() {
    let audio = AudioSession::default();
    note_body(
        &audio,
        &body("APPTESTAU_ZZ01", &["APPTEST_ONE_QA_1", "APPTEST_TWO_2"]),
    );
    let line = DialogueLine {
        key: "APPTESTAU_ZZ01".into(),
        number: 1,
        label: "APPTEST_ONE_QA_1".into(),
    };
    assert_eq!(
        line_of(&audio, line.label_hash()),
        Some(("APPTESTAU_ZZ01_01".to_string(), line.label.clone()))
    );
    assert_eq!(line_of(&audio, 0x0BAD_0BAD), None);

    let comment = |f: &str, v: &str| (f.to_string(), v.to_string());
    let named = [
        comment("TITLE", "APPTESTAU_ZZ01_01"),
        comment("LABEL", "APPTEST_ONE_QA_1"),
        comment("SPEAKER", "QA"),
    ];
    assert_eq!(comments(&audio, line.stream_id()), named);

    note_table(&audio, &table(&[(line.label_hash(), "~z~Bonjour,~n~toi.")]));
    let mut with_subtitle = named.to_vec();
    with_subtitle.push(comment("SUBTITLE", "Bonjour, toi."));
    assert_eq!(comments(&audio, line.stream_id()), with_subtitle);
    assert!(comments(&audio, 0x0BAD_0BAD).is_empty());
}

#[test]
fn an_rbf0_body_the_strict_reader_refuses_still_opens_under_a_note() {
    let audio = AudioSession::default();
    // A root element of no attribute, then its close.
    let mut doc = b"RBF0".to_vec();
    doc.extend([0, 0, 1, 0, b'A', 0, 0, 0, 0, 0, 0, 0xFF, 0xFF]);
    let path = Path::new("made-up.rpf/0x1000.pso");
    let find = zlib(0x1000, Rpf9Content::Rbf, doc.len() as u64);
    opened(&audio, path, &find, &doc);
    assert_eq!(strict_note(&audio, path), None);
    opened(&audio, path, &find, &doc[..doc.len() - 2]);
    let note = strict_note(&audio, path).expect("a note");
    assert!(note.contains("lenient"), "{note}");
    // The note goes once the body reads.
    opened(&audio, path, &find, &doc);
    assert_eq!(strict_note(&audio, path), None);
}

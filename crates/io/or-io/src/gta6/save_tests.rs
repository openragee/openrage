use super::*;

/// A story save laid out by hand, apart from `Jsav::save`: the index, then the texts between `glue`.
fn story(code: &[(u32, &str)], script: &[(u32, &str)]) -> Vec<u8> {
    let count = code.len() + script.len();
    let mut out = b"JSAV".to_vec();
    for word in [3, code.len() as u32, script.len() as u32] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    let mut body = Vec::new();
    let mut entries = Vec::new();
    let base = (16 + count * 20).next_multiple_of(16);
    for (k, (hash, text)) in code.iter().chain(script).enumerate() {
        let glue = match k {
            0 => "{\"CodeSaveBlocks\":[\r\n  ",
            k if k == code.len() => "],\r\n\"ScriptSaveBlocks\":[\r\n  ",
            _ => ",\r\n ",
        };
        body.extend_from_slice(glue.as_bytes());
        entries.push((*hash, base + body.len(), text.len()));
        body.extend_from_slice(text.as_bytes());
    }
    body.extend_from_slice(b"]\r\n}");
    for (hash, offset, size) in entries {
        for word in [hash, 1, 0, offset as u32, size as u32] {
            out.extend_from_slice(&word.to_le_bytes());
        }
    }
    out.resize(base, 0);
    out.extend_from_slice(&body);
    out.resize(out.len().next_multiple_of(16), 0);
    out
}

fn block(group: &str, hash: u32, inner: &str) -> String {
    format!("{{\"{}\":{{\"$0x{hash:08x}\":{inner}}}}}", key_text(group))
}

fn sample() -> Vec<u8> {
    let a = block(
        "Code",
        0x11,
        "{\"$0x000000aa\":1.500000,\"$0x000000bb\":[3,4,{\"$x\":-2.000000}]}",
    );
    let b = block(
        "Code",
        0x22,
        "{\"$0x000000cc\":\"a \\\"quoted\\\" , } text\"}",
    );
    let c = block("Script", 0x33, "{ \"$0x000000dd\" : true }");
    story(&[(0x11, &a), (0x22, &b)], &[(0x33, &c)])
}

#[test]
fn a_story_save_opens_and_saves_to_the_same_bytes() {
    let bytes = sample();
    let save = Jsav::open(&bytes).expect("opens");
    assert_eq!((save.code.len(), save.script.len()), (2, 1));
    assert_eq!(save.code[1].hash, 0x22);
    assert_eq!(save.script[0].flags, 1);
    assert_eq!(save.code[0].keys(), Some((key_hash("Code"), 0x11)));
    assert_eq!(save.script[0].keys(), Some((key_hash("Script"), 0x33)));
    assert_eq!(save.save().expect("saves"), bytes);
    let one = story(&[(7, "{}")], &[]);
    assert_eq!(Jsav::open(&one).expect("opens").save().expect("saves"), one);
    let none = story(&[], &[]);
    assert_eq!(open(&none).map(|s| matches!(s, Save::Story(_))), Ok(true));
}

#[test]
fn an_edited_value_is_the_only_text_that_changes() {
    let bytes = sample();
    let mut save = Jsav::open(&bytes).expect("opens");
    let before = save.clone();
    let group = key_text("Code");
    let path = [group.as_str(), "$0x00000011", "$0x000000bb", "2", "$x"];
    let edited = save.block_mut(0x11).expect("the block");
    assert_eq!(edited.get(&path), Some("-2.000000"));
    assert_eq!(
        edited.get(&[group.as_str(), "$0x00000011", "$0x000000aa"]),
        Some("1.500000")
    );
    edited.set(&path, " 1234.250000 ").expect("sets");
    assert_eq!(edited.get(&path), Some("1234.250000"));
    assert_eq!(
        edited.text,
        before.code[0].text.replace("-2.000000", "1234.250000")
    );
    let written = save.save().expect("saves");
    let again = Jsav::open(&written).expect("opens again");
    assert_eq!(again, save);
    assert_eq!(again.code[1], before.code[1]);
    assert_eq!(again.script, before.script);
    assert_eq!(again.save().expect("saves"), written);
    assert_eq!(written.len() % 16, 0);
    // The longer text moved the blocks after it, and the index says where.
    let offset = |bytes: &[u8], k: usize| u32_at(bytes, 16 + 20 * k + 12);
    assert_eq!(offset(&written, 0), offset(&bytes, 0));
    assert_eq!(offset(&written, 1), offset(&bytes, 1) + 2);
    assert_eq!(
        again.code[0].value().expect("JSON")[&group]["$0x00000011"]["$0x000000bb"][2]["$x"],
        1234.25
    );
}

#[test]
fn a_story_save_that_breaks_its_framing_is_refused() {
    let bytes = sample();
    let mut version = bytes.clone();
    version[4] = 4;
    assert_eq!(
        Jsav::open(&version),
        Err(SaveError::Version {
            container: "JSAV",
            found: 4,
            read: 3
        })
    );
    // The second block stated one byte early lies inside the first.
    let first_end = u32_at(&bytes, 16 + 12) + u32_at(&bytes, 16 + 16);
    let mut overlapping = bytes.clone();
    overlapping[16 + 20 + 12..16 + 20 + 16].copy_from_slice(&(first_end - 1).to_le_bytes());
    assert!(matches!(
        Jsav::open(&overlapping),
        Err(SaveError::BlockPlacement { index: 1, .. })
    ));
    let mut long = bytes.clone();
    long.extend_from_slice(&[0; 16]);
    assert!(matches!(Jsav::open(&long), Err(SaveError::Padding { .. })));
    // Three entries end at 0x4C, so the bytes to 0x50 are the index's padding.
    let mut padded = bytes.clone();
    padded[0x4D] = 1;
    assert_eq!(Jsav::open(&padded), Err(SaveError::Padding { at: 0x4C }));
    assert!(matches!(
        Jsav::open(&bytes[..0x30]),
        Err(SaveError::Truncated { .. })
    ));
    assert_eq!(open(b"RSC7 and more"), Err(SaveError::NotASave));
}

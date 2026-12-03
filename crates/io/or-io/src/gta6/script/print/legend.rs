//! What the words of true C# mean, a sentence a convention: the legend a text read alone carries of
//! the conventions it uses, and the one file an export writes them all in.

// ⚠ Whether a text uses a convention is read from the text alone, by the form the convention
// speaks of; a test that cannot tell says yes, so a legend may hold a sentence too many and never
// lacks one its text needs.

use super::Options;

/// Whether `text` holds `word` as a whole name.
fn named(text: &str, word: &str) -> bool {
    starts(text, word, |rest| !rest.starts_with(ident))
}

/// Whether `text` holds a name that starts with `prefix`, the rest of the name passing `rest`.
fn starts(text: &str, prefix: &str, rest: impl Fn(&str) -> bool) -> bool {
    let mut from = 0;
    while let Some(at) = text[from..].find(prefix) {
        let start = from + at;
        let before = text[..start].chars().next_back();
        let after = &text[start + prefix.len()..];
        if !before.is_some_and(ident) && rest(after) {
            return true;
        }
        from = start + prefix.len();
    }
    false
}

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The name a field by its offset takes: `f_` and capital hex digits.
fn field_name(rest: &str) -> bool {
    let digits = rest.bytes().take_while(|b| b.is_ascii_hexdigit()).count();
    digits > 0
        && rest[..digits].bytes().all(|b| !b.is_ascii_lowercase())
        && !rest[digits..].starts_with(ident)
}

fn fields(text: &str) -> bool {
    starts(text, "f_", field_name)
}

fn cells(text: &str) -> bool {
    named(text, "Cell")
        || starts(text, "Cells", |rest| {
            rest.starts_with(|c: char| c.is_ascii_digit())
        })
}

/// A field stepped in place: `f_10++` or `f_10--`.
fn stepped(text: &str) -> bool {
    ["++", "--"].iter().any(|mark| {
        text.match_indices(mark).any(|(at, _)| {
            let name = text[..at]
                .rsplit(|c: char| !ident(c))
                .next()
                .unwrap_or_default();
            name.strip_prefix("f_").is_some_and(field_name)
        })
    })
}

/// A local declared with no value: a line of a type and one or more names alone, `Cell local_1, local_2;`.
fn unvalued(text: &str) -> bool {
    const WORDS: [&str; 10] = [
        "return", "break", "continue", "goto", "throw", "yield", "await", "case", "using", "else",
    ];
    text.lines().any(|line| {
        let Some(code) = line.trim().strip_suffix(';') else {
            return false;
        };
        // The type ends at the first space outside its angle brackets: `Dictionary<int, int> d`.
        let mut depth = 0i32;
        let end = code.char_indices().find(|(_, c)| {
            match c {
                '<' => depth += 1,
                '>' => depth -= 1,
                _ => {}
            }
            *c == ' ' && depth == 0
        });
        let Some((end, _)) = end else {
            return false;
        };
        let (ty, names) = (&code[..end], &code[end + 1..]);
        let word = ty.split('<').next().unwrap_or(ty);
        !WORDS.contains(&word)
            && !ty.starts_with("//")
            && ty.chars().all(|c| ident(c) || "<>[],.* ".contains(c))
            && names
                .split(", ")
                .all(|name| !name.is_empty() && name.chars().all(ident))
    })
}

/// A float written as a literal: `35.0f`.
fn floats(text: &str) -> bool {
    text.match_indices(".").any(|(at, _)| {
        let before = text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_digit());
        let after = &text[at + 1..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        before && digits > 0 && after[digits..].starts_with('f')
    })
}

/// A number of 32 bits whose top bit is set, written in hex.
fn high_hex(text: &str) -> bool {
    starts(text, "0x", |rest| {
        let digits = rest.bytes().take_while(u8::is_ascii_hexdigit).count();
        digits == 8 && rest.as_bytes()[0] >= b'8' && !rest[digits..].starts_with(ident)
    })
}

/// A native called by its namespace: `SCRIPT.NAME(`.
fn natives(text: &str) -> bool {
    let caps = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    };
    text.match_indices('(').any(|(at, _)| {
        let path = text[..at]
            .rsplit(|c: char| !(ident(c) || c == '.'))
            .next()
            .unwrap_or_default();
        path.split_once('.')
            .is_some_and(|(space, name)| caps(space) && caps(name))
    })
}

fn axes(text: &str) -> bool {
    [".X", ".Y", ".Z"].iter().any(|axis| {
        text.match_indices(axis)
            .any(|(at, _)| !text[at + 2..].starts_with(ident))
    })
}

fn enums(text: &str) -> bool {
    text.lines()
        .any(|line| line.trim_start().starts_with("enum ") && line.contains(" : "))
}

fn items(text: &str) -> bool {
    starts(text, "item", |rest| {
        rest.is_empty()
            || !rest.starts_with(ident)
            || rest.strip_prefix('_').is_some_and(|n| {
                let digits = n.bytes().take_while(u8::is_ascii_digit).count();
                digits > 0 && !n[digits..].starts_with(ident)
            })
    })
}

fn kind_words(text: &str) -> bool {
    const KINDS: [&str; 13] = [
        "flag", "num", "obj", "callback", "cell", "cells", "ptr", "handle", "vector", "array",
        "text", "hash", "data",
    ];
    any_word(text, &KINDS)
}

/// The names of a local that the shape of the code gives.
fn shape_words(text: &str) -> bool {
    any_word(
        text,
        &["item", "count", "index", "found", "temp", "handler"],
    )
}

/// The names a handle's type gives a local.
fn role_words(text: &str) -> bool {
    any_word(
        text,
        &[
            "vehicle", "entity", "ped", "prop", "player", "pickup", "blip", "cam",
        ],
    )
}

/// Whether `text` names a variable one of `words`, alone or numbered `word_2` and on.
fn any_word(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| {
        starts(text, word, |rest| {
            !rest.starts_with(ident)
                || rest.strip_prefix('_').is_some_and(|n| {
                    let digits = n.bytes().take_while(u8::is_ascii_digit).count();
                    digits > 0 && !n[digits..].starts_with(ident)
                })
        })
    })
}

fn always(_: &str) -> bool {
    true
}

/// The start of a sentence, and the test of whether a text uses the convention it speaks of.
type Test = (&'static str, fn(&str) -> bool);

/// The test of whether a text uses the convention `said` speaks of, by the sentence.
pub(super) fn used_by(said: &str) -> fn(&str) -> bool {
    let tests: [Test; 32] = [
        ("Cell is one", cells),
        ("Handle is", |t| named(t, "Handle")),
        ("f_10 is the field", fields),
        ("as_f32(x)", |t| t.contains("as_f32(")),
        ("e->f_10++", stepped),
        ("a local declared without", unvalued),
        ("0x3F800000 /* 1.0f */", |t| t.contains("f */")),
        ("p.f_10 is the field", |t| {
            t.contains(".f_") || t.contains("->f_")
        }),
        ("a field declared Bytes4", |t| named(t, "Bytes4")),
        ("35.0f where", floats),
        ("f(x) != 0", |t| {
            t.contains(") != 0") || t.contains(") == 0")
        }),
        ("Hash(\"x\")", |t| t.contains("Hash(\"")),
        ("a native's parameters", natives),
        ("v.X, v.Y", axes),
        ("0x89ABCDEF alone", high_hex),
        ("typeof(T)", |t| t.contains("typeof(")),
        ("return; in an async", |t| named(t, "async")),
        ("enum E : int", enums),
        ("item, item_2", items),
        ("foreach over an enumerator", |t| t.contains("foreach (")),
        ("a variable named by a word of its kind", kind_words),
        ("a Cell assigned", |t| {
            cells(t) || starts(t, "Bytes", |r| r.starts_with(|c: char| c.is_ascii_digit()))
        }),
        ("a local function `inlined_N`", |t| t.contains("inlined_")),
        ("int p where", |t| {
            t.contains("(int p") || t.contains(", int p")
        }),
        ("E.Member is", |t| enums(t) || t.contains("case type_")),
        ("switch ((E)x)", |t| t.contains("switch ((")),
        ("a name derived from a list's types", role_words),
        ("a local given once", shape_words),
        ("ref x handed", |t| {
            t.contains("(ref ") || t.contains(", ref ")
        }),
        ("a field of the state machine", |t| {
            named(t, "async") || t.contains("yield ")
        }),
        ("a variable named otherwise", always),
        ("a jump to code of at most", always),
    ];
    (tests.iter())
        .find(|(start, _)| said.starts_with(start))
        .map_or(always, |(_, test)| *test)
}

/// The legend of a text read alone: the sentences of `all` whose forms `text` uses, then what each of `lists` named, as one comment; nothing where there is neither.
pub(super) fn legend(all: &[&'static str], text: &str, lists: &[String]) -> String {
    let mut said: Vec<String> = all
        .iter()
        .filter(|said| used_by(said)(text))
        .map(|said| (*said).to_owned())
        .collect();
    if !lists.is_empty() {
        said.push(format!("the lists: {}", lists.join("; ")));
    }
    match said.is_empty() {
        true => String::new(),
        false => super::lay::comment(&format!("words: {}.", said.join("; ")), 0),
    }
}

/// What the conventions file of an export says: the passes, then every sentence once, a line each.
pub(super) fn conventions(options: &Options, all: &[&'static str], lists: &[String]) -> String {
    let mut out = String::from("# Conventions of the decompiled GTA VI scripts\n\n");
    out.push_str(&format!(
        "Every source of this folder was written at the {} level; each names this file in its header \
         and uses the words below as they say. A source read from its compiled bytes was read from \
         the program's own bytes, of which nothing was run; one read from a lifted listing, from the \
         text another decompiler wrote of the script.\n\n",
        options.level.name()
    ));
    out.push_str("## What the words of a source mean\n\n");
    for said in all {
        out.push_str(&format!("- {said}.\n"));
    }
    if !lists.is_empty() {
        out.push_str("\n## The lists\n\n");
        for line in lists {
            out.push_str(&format!("- {line}\n"));
        }
    }
    out
}

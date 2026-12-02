//! `this.` left out where C# needs it not, under `implied-this`: a member of the object a method
//! runs on is written by its name alone where nothing else of that name is in sight.

// ⚠ Only members no other thing is named as: a field by its offset (`f_10`), and a method by its
// offset or its slot (`func_00ABCD`, `Method_3`), called or made a delegate of. C# finds a bare name among the locals and
// the parameters first, then the members of the class and its bases, then those of the classes
// it is nested in, then the `using static` classes: so `this.` stays where the method's text
// names the member bare anywhere else (a local, a parameter, an initialiser's field, its own
// head), and where the file declares a static member of that name.

use std::collections::BTreeSet;

/// One piece of code a method's text is lexed into: its span and whether it is a name, a mark, or neither (a string, a character, a comment).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Piece {
    Name,
    Mark,
    Opaque,
    Space,
}

/// The pieces of `text`, each by its kind and byte span.
fn pieces(text: &str) -> Vec<(Piece, usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let b = bytes[at];
        let kind = if b.is_ascii_alphabetic() || b == b'_' || b == b'@' {
            at += 1;
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                at += 1;
            }
            Piece::Name
        } else if b.is_ascii_digit() {
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'.') {
                at += 1;
            }
            Piece::Opaque
        } else if text[at..].starts_with("//") {
            at = text[at..].find('\n').map_or(bytes.len(), |end| at + end);
            Piece::Opaque
        } else if text[at..].starts_with("/*") {
            at = text[at + 2..]
                .find("*/")
                .map_or(bytes.len(), |end| at + 2 + end + 2);
            Piece::Opaque
        } else if b == b'"' || text[at..].starts_with("$\"") || text[at..].starts_with("@\"") {
            at = string_end(text, at);
            Piece::Opaque
        } else if b == b'\'' {
            at += 1;
            while at < bytes.len() && bytes[at] != b'\'' {
                at += if bytes[at] == b'\\' { 2 } else { 1 };
            }
            at = (at + 1).min(bytes.len());
            Piece::Opaque
        } else if b.is_ascii_whitespace() {
            while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            Piece::Space
        } else {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
            Piece::Mark
        };
        out.push((kind, start, at));
    }
    out
}

/// Where the string literal that starts at `at` ends: past its closing quote.
// ⚠ An interpolated string is held whole, its holes too: a `this.` in one stays.
fn string_end(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    let verbatim = text[at..].starts_with('@') || text[at..].starts_with("$@");
    let mut i = at + text[at..].find('"').map_or(0, |q| q + 1);
    while i < bytes.len() {
        match bytes[i] {
            b'"' if verbatim && bytes.get(i + 1) == Some(&b'"') => i += 2,
            b'"' => return i + 1,
            b'\\' if !verbatim => i += 2,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// Whether `name` is a field by its offset: `f_` and capital hex digits.
fn by_offset(name: &str) -> bool {
    name.strip_prefix("f_").is_some_and(|digits| {
        !digits.is_empty()
            && digits
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
    })
}

/// Whether `name` is a method by its offset or its slot: `func_` and six capital hex digits, or `Method_` and a number.
pub(in crate::gta6::script) fn own_method(name: &str) -> bool {
    let offset = name.strip_prefix("func_").is_some_and(|digits| {
        digits.len() == 6
            && digits
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
    });
    let slot = name
        .strip_prefix("Method_")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    offset || slot
}

/// `text`, one method, with `this.` left out before each member C# finds by its name alone: none the text names bare elsewhere, and none of `statics`.
pub(super) fn implied_this(text: &str, statics: &BTreeSet<String>) -> String {
    let all = pieces(text);
    let code: Vec<(Piece, usize, usize)> = all
        .iter()
        .copied()
        .filter(|(kind, ..)| !matches!(kind, Piece::Space))
        .collect();
    let word = |n: usize| code.get(n).map(|&(_, s, e)| &text[s..e]);
    // A name after `.`, `?.` or `->` is a member; `>` alone closes type arguments.
    let arrow = |n: usize| n > 1 && word(n - 2) == Some("-") && code[n - 2].2 == code[n - 1].1;
    let after_mark = |n: usize| match n.checked_sub(1).and_then(word) {
        Some(".") => true,
        Some(">") => arrow(n),
        _ => false,
    };
    // ⚠ A field an object initialiser gives a value, `new T { f_8 = x }`, is a member of the
    // object made: C# looks it up in that type, never among the names in scope.
    let mut given: BTreeSet<usize> = BTreeSet::new();
    let mut braces: Vec<bool> = Vec::new();
    let mut made = false;
    // The initialiser each piece stands in directly, by the piece of its `{`, and the fields each gives.
    let mut opened_at: Vec<usize> = Vec::new();
    let mut within: Vec<Option<usize>> = vec![None; code.len()];
    let mut gives: BTreeSet<(usize, &str)> = BTreeSet::new();
    for n in 0..code.len() {
        match word(n) {
            Some("new") => made = true,
            Some(";") => made = false,
            Some("{") => {
                let typed = n > 0 && matches!(code[n - 1].0, Piece::Name)
                    || matches!(n.checked_sub(1).and_then(word), Some(")" | ">" | "]"));
                braces.push(made && typed);
                opened_at.push(n);
                made = false;
            }
            Some("}") => {
                braces.pop();
                opened_at.pop();
            }
            _ => {}
        }
        if braces.last() == Some(&true) {
            within[n] = opened_at.last().copied();
        }
        let opened = matches!(n.checked_sub(1).and_then(word), Some("{" | ","));
        let assigned = word(n + 1) == Some("=") && word(n + 2) != Some("=");
        if code[n].0 == Piece::Name && opened && assigned && braces.last() == Some(&true) {
            given.insert(n);
            if let (Some(brace), Some(name)) = (opened_at.last(), word(n)) {
                gives.insert((*brace, name));
            }
        }
    }
    // Every name the text writes that is no member of something before it.
    let bare: BTreeSet<&str> = (0..code.len())
        .filter(|&n| code[n].0 == Piece::Name && !after_mark(n) && !given.contains(&n))
        .filter_map(word)
        .collect();
    let mut cut: Vec<(usize, usize)> = Vec::new();
    for n in 0..code.len() {
        let (kind, start, end) = code[n];
        if kind != Piece::Name || &text[start..end] != "this" || after_mark(n) {
            continue;
        }
        // `this.` written as one: the dot right after, and the name right after it.
        let Some(&(_, dot, dot_end)) = code.get(n + 1) else {
            continue;
        };
        let Some(&(Piece::Name, member, member_end)) = code.get(n + 2) else {
            continue;
        };
        if &text[dot..dot_end] != "." || dot != end || member != dot_end {
            continue;
        }
        let name = &text[member..member_end];
        // A method group by its name alone is the method's own too, as in `Delegate d = Method_3;`.
        let shaped = by_offset(name) || own_method(name);
        // `new T { f_8 = this.f_8 }` keeps its `this.`: bare, the value reads as the field itself.
        let mirrored = within[n].is_some_and(|brace| gives.contains(&(brace, name)));
        if shaped && !bare.contains(name) && !statics.contains(name) && !mirrored {
            cut.push((start, member));
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (start, end) in cut {
        out.push_str(&text[from..start]);
        from = end;
    }
    out.push_str(&text[from..]);
    out
}

/// The names `text`, a whole file, declares a static member of: what a bare name in a nested class may find before the member of a base.
pub(super) fn statics(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for line in text.lines() {
        let code = line.trim_start();
        let code = code
            .strip_prefix("public ")
            .or_else(|| code.strip_prefix("internal "))
            .unwrap_or(code);
        let Some(rest) = code.strip_prefix("static ") else {
            continue;
        };
        // A method: the name before its `(`; fields: each name between commas before the `;`.
        let rest = rest.split("//").next().unwrap_or_default();
        match rest.split_once('(') {
            Some((head, _)) => names.extend(head.split_whitespace().next_back().map(str::to_owned)),
            None => {
                let declared = rest.trim_end().trim_end_matches(';');
                let mut words = declared.split(',');
                if let Some(first) = words.next() {
                    names.extend(first.split_whitespace().next_back().map(str::to_owned));
                }
                names.extend(words.map(|word| word.trim().to_owned()));
            }
        }
    }
    names
}

#[cfg(test)]
#[path = "print_bare_tests.rs"]
mod tests;

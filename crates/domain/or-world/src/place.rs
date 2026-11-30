//! What a person pastes into a search field, read as a place, a hash or text to search names with, and a hash spelled each way a
//! script and a tool write it.
//!
//! A place is read from the forms scripts and tools write: a call of two to four numbers (`vector3(…)`, `vec4(…)`,
//! `new Vector3(…)`), a table that names `x`, `y` and `z` as Lua, JSON or C# write one, with its braces or without, and bare
//! numbers, with or without brackets around them. A call or brackets are read behind what a line of a script assigns them to
//! (`coords = vector3(…)`, `"position": {…}`). Two numbers are `x` and `y` with no height; a fourth is the heading in degrees,
//! which a table names `heading`, `h` or `w`, and a line may name behind a call of three (`vector3(…), heading = 90.0`). The line
//! a metadata source states a position by is read as the table of its attributes (`<position x="1" y="2" z="3"/>`). A hash is read from hexadecimal behind `0x`, from an unsigned decimal and from the
//! signed decimal a script prints for the same 32 bits, and from `hash_` with its eight digits, as the tree shows a hash with no
//! name.
//!
//! ⚠ **One number is never a place.** A whole number is a hash, so a year is one, and any other lone number is text, as is every
//! name: a name is not a list of numbers, whatever digits it holds.
//!
//! ⚠ **A comma is a decimal comma only between semicolons.** Bare numbers a semicolon separates are a French list, where each
//! number may write its decimals after a comma (`12,5; -3,25; 7`). Everywhere else a comma separates, so `12,5 3,25` is four
//! numbers and `1,5` is two.

/// A position a person pasted, with the heading where one was given.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PastedPlace {
    pub x: f32,
    pub y: f32,
    /// None where two numbers were given: the place has no height.
    pub z: Option<f32>,
    /// In degrees, as it was written.
    pub heading: Option<f32>,
}

/// What a pasted text is.
#[derive(Debug, Clone, PartialEq)]
pub enum Pasted {
    Place(PastedPlace),
    Hash(u32),
    /// The text itself, trimmed: what names are searched with.
    Text(String),
}

/// Why a pasted text that has the shape of a place or a hash is not one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("`{0}` is past what a position holds: a map stores 32-bit numbers, and one that is not finite cannot be stored")]
    NotFinite(String),
    #[error("`{0}` does not fit a hash, which is 32 bits: a whole number from {min} to {max}", min = i32::MIN, max = u32::MAX)]
    HashTooWide(String),
}

/// One hash in each spelling a person meets, with its name where one is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashSpellings {
    /// `0x` and eight digits.
    pub hexadecimal: String,
    pub unsigned: String,
    /// The same 32 bits as a script prints them.
    pub signed: String,
    pub name: Option<String>,
}

/// Spell `hash` in hexadecimal, unsigned and signed, with the name `name_of` knows it by.
pub fn spell_hash(hash: u32, name_of: impl FnOnce(u32) -> Option<String>) -> HashSpellings {
    HashSpellings {
        hexadecimal: format!("0x{hash:08X}"),
        unsigned: hash.to_string(),
        signed: (hash as i32).to_string(),
        name: name_of(hash),
    }
}

/// Read what a person pasted: a place, a hash, or the text to search names with.
pub fn read_pasted(text: &str) -> Result<Pasted, Refused> {
    let text = text.trim();
    if let Some(hash) = hash_of(text) {
        return hash.map(Pasted::Hash);
    }
    match place_of(text) {
        Some(place) => place.map(Pasted::Place),
        None => Ok(Pasted::Text(text.to_string())),
    }
}

/// The spelling the tree shows a hash with no name as, before its eight digits.
const UNNAMED: &str = "hash_";

/// The hash `text` spells, none where it is no whole number and no hexadecimal behind its prefix.
fn hash_of(text: &str) -> Option<Result<u32, Refused>> {
    let too_wide = || Refused::HashTooWide(text.to_string());
    // ⚠ A name may begin as the tree's own spelling does (`hash_face`), so that spelling is a hash only with all eight digits.
    let unnamed = || {
        text.strip_prefix(UNNAMED)
            .filter(|digits| digits.len() == 8)
    };
    let hexadecimal = ["0x", "0X"]
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix))
        .or_else(unnamed);
    if let Some(digits) = hexadecimal {
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return Some(u32::from_str_radix(digits, 16).map_err(|_| too_wide()));
    }
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // A signed spelling is the same bits as the unsigned one, so both fit one range.
    let range = i64::from(i32::MIN)..=i64::from(u32::MAX);
    Some(match text.parse::<i64>() {
        Ok(number) if range.contains(&number) => Ok(number as u32),
        _ => Err(too_wide()),
    })
}

/// The place `text` spells, none where it has not the shape of one.
fn place_of(text: &str) -> Option<Result<PastedPlace, Refused>> {
    // A comment a script ends the line with, then the comma or semicolon that ended the statement.
    let text = ["--", "//"]
        .iter()
        .filter_map(|mark| text.find(mark))
        .min()
        .map_or(text, |at| &text[..at])
        .trim_end();
    let text = text.strip_suffix([',', ';']).map_or(text, str::trim_end);
    if let Some(attributes) = element(text) {
        return table(&attributes);
    }
    let text = assigned(text);
    // A heading named behind a call of three numbers: `vector3(…), heading = 90.0`.
    let (text, heading) = match text.rsplit_once(',') {
        Some((call, named)) => match (brackets(call.trim_end()), heading_of(named)) {
            (Some((Brackets::Call, _)), Some(heading)) => (call.trim_end(), Some(heading)),
            _ => (text, None),
        },
        None => (text, None),
    };
    let mut numbers = match brackets(text) {
        Some((Brackets::Call | Brackets::Plain, inside)) => list(inside, true)?,
        Some((Brackets::Braces, inside)) if inside.contains(['=', ':']) => {
            return table(inside);
        }
        // The list semicolons separate, which is read with no braces too.
        Some((Brackets::Braces, inside)) if inside.contains(';') => {
            let inside = inside.trim();
            french_list(inside.strip_suffix(';').unwrap_or(inside).trim_end())?
        }
        Some((Brackets::Braces, inside)) => list(inside, true)?,
        None if text.contains(['=', ':']) => return table(text),
        None if text.contains(';') => french_list(text)?,
        None => list(text, false)?,
    };
    if let Some(heading) = heading {
        if numbers.len() != 3 {
            return None;
        }
        numbers.push(heading);
    }
    // The count is judged before the numbers: what has not the shape of a place is text, whatever its numbers hold.
    if !(2..=4).contains(&numbers.len()) {
        return None;
    }
    let place = numbers
        .into_iter()
        .collect::<Result<Vec<f32>, Refused>>()
        .map(|numbers| PastedPlace {
            x: numbers[0],
            y: numbers[1],
            z: numbers.get(2).copied(),
            heading: numbers.get(3).copied(),
        });
    Some(place)
}

/// `text` without what a line assigns it to: of `coords = vector3(…)` and `"position": {…}`, the call and the table.
fn assigned(text: &str) -> &str {
    let Some((_, value)) = text.split_once(['=', ':']) else {
        return text;
    };
    let value = value.trim_start();
    // ⚠ A call or a bracket is assigned; a number is the first value of a table with no braces (`x = 1, y = 2, z = 3`).
    let opens = |c: char| c.is_ascii_alphabetic() || matches!(c, '(' | '[' | '{');
    if value.starts_with(opens) {
        value
    } else {
        text
    }
}

/// The attributes of the one XML element `text` is, as the members of a table (`x=1,y=2,z=3`): of `<position x="1" y="2" z="3"/>`, the line a metadata source states a position by.
fn element(text: &str) -> Option<String> {
    let inside = text.strip_prefix('<')?.strip_suffix("/>")?.trim();
    let (name, attributes) = inside.split_once(char::is_whitespace)?;
    if !is_name(name) || attributes.contains(['<', '>']) {
        return None;
    }
    let mut members = Vec::new();
    for attribute in attributes.split_whitespace() {
        let (key, value) = attribute.split_once('=')?;
        let value = ['"', '\'']
            .iter()
            .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote))?;
        members.push(format!("{key}={value}"));
    }
    Some(members.join(","))
}

/// What stands around the numbers of a place.
enum Brackets {
    /// A name and round brackets, with `new` before it or not.
    Call,
    /// Round or square brackets alone.
    Plain,
    Braces,
}

/// The brackets that hold all of `text`, with what is inside them.
fn brackets(text: &str) -> Option<(Brackets, &str)> {
    let (kind, open, close) = if text.ends_with(')') {
        let open = text.find('(')?;
        let name = text[..open].trim_end();
        let name = name
            .strip_prefix("new")
            .filter(|rest| rest.starts_with(char::is_whitespace))
            .map_or(name, str::trim_start);
        let kind = if name.is_empty() {
            Brackets::Plain
        } else if is_name(name) {
            Brackets::Call
        } else {
            return None;
        };
        (kind, open, ')')
    } else if text.starts_with('[') {
        (Brackets::Plain, 0, ']')
    } else if text.starts_with('{') {
        (Brackets::Braces, 0, '}')
    } else {
        return None;
    };
    let inside = text[open + 1..].strip_suffix(close)?;
    Some((kind, inside))
}

/// Whether `name` is what a call is made on: `vector3`, `Vector3`, `mp.Vector3`, `vector3.new`.
fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':'))
}

/// The numbers of `text`, which commas and spaces separate; none where anything in it is no number.
fn list(text: &str, trailing_comma: bool) -> Option<Vec<Result<f32, Refused>>> {
    let text = text.trim();
    let text = match text.strip_suffix(',') {
        Some(rest) if trailing_comma => rest,
        _ => text,
    };
    let mut numbers = Vec::new();
    for between_commas in text.split(',') {
        let before = numbers.len();
        for word in between_commas.split_whitespace() {
            numbers.push(number(word)?);
        }
        if numbers.len() == before {
            return None;
        }
    }
    Some(numbers)
}

/// The numbers of `text`, which semicolons separate, each with a comma or a point before its decimals.
fn french_list(text: &str) -> Option<Vec<Result<f32, Refused>>> {
    text.split(';')
        .map(|between| {
            let word = between.trim();
            match word.split_once(',') {
                Some((whole, decimals)) => {
                    // ⚠ Only a comma between two digits is a decimal comma: `1, 5` is none, and a number takes one point, so
                    // `1.5,5` and `1,5,5` are no numbers.
                    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
                    let decimal =
                        digit(whole.chars().next_back()) && digit(decimals.chars().next());
                    decimal
                        .then(|| number(&format!("{whole}.{decimals}")))
                        .flatten()
                        .map(|read| read.map_err(|_| Refused::NotFinite(word.to_string())))
                }
                None => number(word),
            }
        })
        .collect()
}

/// The heading `text` names as a table does (`heading = 90.0`), behind a call that gave the position.
fn heading_of(text: &str) -> Option<Result<f32, Refused>> {
    let (key, value) = text.split_once(['=', ':'])?;
    matches!(
        key.trim().to_ascii_lowercase().as_str(),
        "heading" | "h" | "w"
    )
    .then(|| number(value.trim()))
    .flatten()
}

/// The place a table names: `x`, `y` and `z`, and a heading as `heading`, `h` or `w`, each once and nothing else.
fn table(inside: &str) -> Option<Result<PastedPlace, Refused>> {
    let inside = inside.trim();
    let inside = inside.strip_suffix([',', ';']).unwrap_or(inside);
    let mut named: [Option<Result<f32, Refused>>; 4] = [None, None, None, None];
    for entry in inside.split([',', ';']) {
        let (key, value) = entry.split_once(['=', ':'])?;
        let key = key.trim();
        let key = key
            .strip_prefix('[')
            .and_then(|key| key.strip_suffix(']'))
            .map_or(key, str::trim);
        let key = ['"', '\'']
            .iter()
            .find_map(|quote| key.strip_prefix(*quote)?.strip_suffix(*quote))
            .unwrap_or(key);
        let slot = match key.to_ascii_lowercase().as_str() {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            "heading" | "h" | "w" => 3,
            _ => return None,
        };
        if named[slot].is_some() {
            return None;
        }
        named[slot] = Some(number(value.trim())?);
    }
    let [Some(x), Some(y), Some(z), heading] = named else {
        return None;
    };
    let read = || -> Result<PastedPlace, Refused> {
        Ok(PastedPlace {
            x: x?,
            y: y?,
            z: Some(z?),
            heading: heading.transpose()?,
        })
    };
    Some(read())
}

/// The number `word` writes, none where it is none: digits with a sign, a point, an exponent and the `f` of C# or not.
fn number(word: &str) -> Option<Result<f32, Refused>> {
    let written = word.strip_suffix(['f', 'F']).unwrap_or(word);
    // ⚠ `str::parse` also reads `inf`, `infinity` and `nan`, which no script writes as a place, so a letter that is no exponent
    // makes no number.
    let of_a_number = |b: u8| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E');
    if !written.bytes().all(of_a_number) {
        return None;
    }
    let read: f32 = written.parse().ok()?;
    Some(if read.is_finite() {
        Ok(read)
    } else {
        Err(Refused::NotFinite(word.to_string()))
    })
}

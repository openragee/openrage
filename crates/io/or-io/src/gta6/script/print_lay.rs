//! Breaking a statement that passes the width into lines, and a comment into lines of words.
//!
//! ⚠ Only a space becomes a line end, or the place just inside the bracket of a call or of an
//! initialiser a statement with no other place to cut is cut at, never one inside a string or
//! inside the comment a statement ends with, so the text reads the same broken or not.

/// The widest line written, counted in characters with its indentation.
pub(super) const WIDTH: usize = 120;

/// The cuts nested in one another that one statement is given; past them a line stays long.
const DEPTH: usize = 16;

/// A place a line may break, by how loosely the two sides of it bind: the loosest is cut first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    /// After the comma of a list.
    List,
    /// Before the `?` and before the `:` of a choice.
    Choice,
    Or,
    And,
    BitOr,
    BitXor,
    BitAnd,
    /// Before `==` and `!=`.
    Equal,
    /// Before `<`, `<=`, `>` and `>=`.
    Order,
    /// Before a `+` or a `-` between two operands.
    Sum,
    /// After the `=` of an assignment: cut only where a statement holds no other place.
    Assign,
    /// Just inside the `(` of a call or the `{` of an initialiser: cut only where there is no `=` either.
    Open,
}

impl Place {
    /// Whether every place of the kind breaks once one does; the others break only where a line is full.
    fn all(self) -> bool {
        matches!(self, Place::Choice | Place::Or | Place::And | Place::Open)
    }
}

/// The operators a line may break before, each as it stands after the space in front of it.
const OPERATORS: [(&str, Place); 15] = [
    ("|| ", Place::Or),
    ("&& ", Place::And),
    ("? ", Place::Choice),
    (": ", Place::Choice),
    ("| ", Place::BitOr),
    ("^ ", Place::BitXor),
    ("& ", Place::BitAnd),
    ("== ", Place::Equal),
    ("!= ", Place::Equal),
    ("<= ", Place::Order),
    (">= ", Place::Order),
    ("< ", Place::Order),
    ("> ", Place::Order),
    ("+ ", Place::Sum),
    ("- ", Place::Sum),
];

/// `text` as the lines of a statement `indent` levels in: one line where it fits, else cut at its loosest places.
// The first line's indentation is the caller's; each line started here stands one level further in.
pub(super) fn lay(text: &str, indent: usize) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    put(&mut out, text, indent, 4 * indent, 0);
    out
}

/// `text` as one comment `indent` levels in: `// ` and its words up to the width, each line after the first two columns further in.
// Only a space becomes a line end, so the words read the same on one line or on several.
pub(super) fn comment(text: &str, indent: usize) -> String {
    let margin = 4 * indent;
    let mut out = String::with_capacity(text.len() + margin + 8);
    let mut col = 0;
    // A run of spaces is one: no line then ends with a space.
    for word in text.split(' ').filter(|word| !word.is_empty()) {
        let len = word.chars().count();
        if col == 0 {
            out.push_str(&" ".repeat(margin));
            out.push_str("// ");
            col = margin + 3;
        } else if col + 1 + len > WIDTH {
            out.push('\n');
            out.push_str(&" ".repeat(margin));
            out.push_str("//   ");
            col = margin + 5;
        } else {
            out.push(' ');
            col += 1;
        }
        out.push_str(word);
        col += len;
    }
    out.push('\n');
    out
}

/// `text`, a file, with each head laid over lines before a block laid again: on one line where it fits, its offset's comment over it where only the head fits, else as it stands.
// ⚠ A head is laid where it is written, before the runtime's types take their short names: a
// head cut then may fit after.
pub(super) fn heads_relaid(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let opened = |s: &str| s.matches('(').count() as isize - s.matches(')').count() as isize;
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let code = line.trim_start();
        let indent = line.len() - code.len();
        let code = code.trim_end();
        let mut depth = opened(code);
        let pad = &line[..indent];
        let slot = |comment: &str| {
            comment.strip_prefix("func_").is_some_and(|digits| {
                digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())
            })
        };
        // A head of one line that passes the width only by its offset's comment has the comment over it.
        let brace_next = lines.get(i + 1).map(|next| next.trim_end()) == Some(&format!("{pad}{{"));
        if let (true, Some((head, comment))) = (brace_next, code.split_once(" // ")) {
            let wide = indent + code.chars().count() > WIDTH;
            if wide
                && slot(comment)
                && indent + head.chars().count() <= WIDTH
                && !head.starts_with("//")
            {
                out.push_str(&format!("{pad}// {comment}\n{pad}{head}\n"));
                i += 1;
                continue;
            }
        }
        if code.starts_with("//") || !code.ends_with([',', '(']) || depth <= 0 {
            out.push_str(line);
            i += 1;
            continue;
        }
        let mut joined = code.to_owned();
        let mut j = i + 1;
        while depth > 0 && j < lines.len() {
            let next = lines[j].trim_start();
            if lines[j].len() - next.len() < indent + 4 {
                break;
            }
            let next = next.trim_end();
            // A cut just inside a call's bracket dropped no space.
            if !joined.ends_with('(') {
                joined.push(' ');
            }
            joined.push_str(next);
            depth += opened(next);
            j += 1;
        }
        let brace = lines.get(j).map(|next| next.trim_end()) == Some(&format!("{pad}{{"));
        let laid = match (depth == 0 && brace, joined.split_once(" // ")) {
            (true, _) if indent + joined.chars().count() <= WIDTH => {
                Some(format!("{pad}{joined}\n"))
            }
            (true, Some((head, comment)))
                if slot(comment) && indent + head.chars().count() <= WIDTH =>
            {
                Some(format!("{pad}// {comment}\n{pad}{head}\n"))
            }
            _ => None,
        };
        match laid {
            Some(laid) => {
                out.push_str(&laid);
                i = j;
            }
            None => {
                out.push_str(line);
                i += 1;
            }
        }
    }
    out
}

/// Writes `text` from column `col` on and returns the column it ends at.
fn put(out: &mut String, text: &str, indent: usize, col: usize, nested: usize) -> usize {
    let len = text.chars().count();
    let pieces = match col + len > WIDTH && nested < DEPTH {
        true => cut(text),
        false => None,
    };
    let Some((kind, parts)) = pieces else {
        out.push_str(text);
        return col + len;
    };
    let mut col = col;
    for (n, part) in parts.into_iter().enumerate() {
        let len = part.chars().count();
        if n == 0 {
            col = put(out, part, indent, col, nested + 1);
        } else if !kind.all() && col + 1 + len <= WIDTH {
            out.push(' ');
            out.push_str(part);
            col += 1 + len;
        } else {
            out.push('\n');
            for _ in 0..=indent {
                out.push_str("    ");
            }
            col = put(out, part, indent + 1, 4 * (indent + 1), nested + 1);
        }
    }
    col
}

/// Whether `b` may end a name: the bracket after one is a call's.
fn named(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'>'
}

/// `text` cut at the loosest places of the shallowest brackets that hold a place, and the kind of those places.
// A part keeps the comma it ends with and the operator it starts with; the space between two parts is dropped.
fn cut(text: &str) -> Option<(Place, Vec<&str>)> {
    let bytes = text.as_bytes();
    // Where the part before a place ends, where the part after it starts, how deep in brackets it is, and its kind.
    let mut places: Vec<(usize, usize, usize, Place)> = Vec::new();
    // Where the first ` = ` outside every bracket ends, and where what it assigns starts.
    let mut assign: Option<(usize, usize)> = None;
    // The first bracket of a call or of an initialiser at the shallowest depth one opens at: its depth, where the part before it ends and where the next starts.
    let mut open: Option<(usize, usize, usize)> = None;
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                // ⚠ What a comment takes past the width is no reason to cut inside a bracket.
                open = None;
                break;
            }
            b'(' | b'{' => {
                // A call with nothing in its brackets holds no part to cut off.
                let empty = bytes.get(i + 1) == Some(&b')');
                let called = bytes[i] == b'(' && i > 0 && named(bytes[i - 1]) && !empty;
                let made = bytes[i] == b'{' && bytes.get(i + 1) == Some(&b' ');
                let shallower = open.is_none_or(|(at, ..)| depth < at);
                if (called || made) && shallower {
                    open = Some((depth, i + 1, i + 1 + usize::from(made)));
                }
                depth += 1;
            }
            b'[' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if bytes.get(i + 1) == Some(&b' ') => {
                places.push((i + 1, i + 2, depth, Place::List));
            }
            b'=' if depth == 0
                && assign.is_none()
                && i > 0
                && bytes[i - 1] == b' '
                && bytes.get(i + 1) == Some(&b' ') =>
            {
                assign = Some((i + 1, i + 2));
            }
            b' ' => {
                let rest = &text[i + 1..];
                let found = OPERATORS.iter().find(|(op, _)| rest.starts_with(*op));
                if let Some((_, kind)) = found {
                    places.push((i, i + 1, depth, *kind));
                }
            }
            _ => {}
        }
        i += 1;
    }
    if places.is_empty() {
        if let Some((end, next)) = assign {
            return Some((Place::Assign, vec![&text[..end], &text[next..]]));
        }
        let (_, end, next) = open?;
        // A bracket with nothing after it holds no part to cut off, and a string no line end.
        let rest = &text[next..];
        let cut = !rest.is_empty() && !rest.starts_with('"');
        return cut.then(|| (Place::Open, vec![&text[..end], rest]));
    }
    let shallowest = places.iter().map(|place| place.2).min()?;
    let here = places.iter().filter(|place| place.2 == shallowest);
    let kind = here.map(|place| place.3).min()?;
    let mut parts = Vec::new();
    let mut from = 0;
    for (end, next, depth, of) in places {
        if depth == shallowest && of == kind {
            parts.push(&text[from..end]);
            from = next;
        }
    }
    parts.push(&text[from..]);
    Some((kind, parts))
}

#[cfg(test)]
#[path = "print_lay_tests.rs"]
mod tests;

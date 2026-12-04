//! The prelude an export writes beside its sources, so that the whole folder compiles as one C#
//! project: the words of the conventions (`Cell`, `CellsN`, `BytesN`, `Handle`), the helpers a
//! source calls for what C# has no operator for, every native of the natives list with the
//! signature the list states, and the project file.

// ⚠ A stub states a shape and does nothing: the prelude is for a compiler to bind the sources
// against, and a source that does not bind says where the decompile is not yet C#.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use super::super::ir::Kind;
use super::super::names::{Names, NativeSignature, NativeType};

/// The project file an export writes beside its sources: every `.cs` of the folder, the prelude among them.
pub const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Library</OutputType>
    <TargetFramework>net8.0</TargetFramework>
    <LangVersion>preview</LangVersion>
    <Nullable>disable</Nullable>
    <ImplicitUsings>disable</ImplicitUsings>
    <AllowUnsafeBlocks>true</AllowUnsafeBlocks>
    <NoWarn>CS0168;CS0219;CS0162;CS0164;CS0649;CS0169;CS0414;CS8981</NoWarn>
  </PropertyGroup>
</Project>
"#;

/// What one argument of a call to a hashed native looks like in source, for generating matching stub overloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ArgShape {
    /// Any non-pointer, non-`ref` expression.
    Value,
    /// A pointer expression (`&x`, `addr(...)`, `byte_offset(...)`, `stack_address(...)`, `stack_alloc_zeroed(...)`, or `(T*)...`).
    Ptr,
    /// A `ref ...` argument.
    Ref,
}

/// What the sources of an export name of the words whose number the prelude cannot know alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Used {
    /// The `N` of each `CellsN` and of each `BytesN`.
    cells: BTreeSet<u32>,
    bytes: BTreeSet<u32>,
    /// The bytes each `bytes_equal_N` compares, the number of each `cast_mode_N`.
    equal: BTreeSet<u32>,
    casts: BTreeSet<u32>,
    /// Each `replication_barrier_N` with the most arguments one call hands it.
    barriers: BTreeMap<u32, usize>,
    /// The natives called by their hash, `_0x` and sixteen hex digits, which no list names.
    hashed: BTreeSet<String>,
    /// Call-site argument shapes for `_0x` hashed natives that pass at least one pointer or `ref` argument.
    hashed_calls: BTreeMap<String, BTreeSet<Vec<ArgShape>>>,
    /// Call-site argument shapes for qualified named native calls (`SPACE.NAME(...)`) that pass at least one pointer or `ref` argument.
    named_calls: BTreeMap<(String, String), BTreeSet<Vec<ArgShape>>>,
    /// The types the sources declare, which the prelude leaves to them: a list may name one `Vector3`.
    declared: BTreeSet<String>,
    /// Which coordinate fields (`X`, `Y`, `Z`) a source-declared `struct Vector3` already declares.
    vector3_fields: BTreeSet<char>,
}

impl Used {
    /// Takes in what `text`, one source, names.
    pub fn read(&mut self, text: &str) {
        record_vector3_fields(&mut self.vector3_fields, text);
        for line in text.lines() {
            let words: Vec<&str> = line.split_whitespace().take(8).collect();
            let at = words
                .iter()
                .position(|w| matches!(*w, "class" | "struct" | "enum" | "interface"));
            if let Some(name) = at.and_then(|at| words.get(at + 1)) {
                let name = name.split(['<', ':']).next().unwrap_or_default();
                self.declared
                    .insert(name.trim_start_matches('@').to_owned());
            }
        }
        let bytes = text.as_bytes();
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        let mut at = 0;
        while at < bytes.len() {
            if !(bytes[at].is_ascii_alphabetic() || bytes[at] == b'_')
                || (at > 0 && word(bytes[at - 1]))
            {
                at += 1;
                continue;
            }
            let end = (at..bytes.len())
                .find(|&i| !word(bytes[i]))
                .unwrap_or(bytes.len());
            let name = &text[at..end];
            let number = |prefix: &str| {
                name.strip_prefix(prefix)
                    .and_then(|n| n.parse::<u32>().ok())
            };
            if let Some(n) = number("Cells") {
                self.cells.insert(n);
            } else if let Some(n) = number("Bytes") {
                self.bytes.insert(n);
            } else if let Some(n) = number("bytes_equal_") {
                self.equal.insert(n);
            } else if let Some(n) = number("cast_mode_") {
                self.casts.insert(n);
            } else if name.len() == 19
                && name.starts_with("_0x")
                && name[3..].bytes().all(|b| b.is_ascii_hexdigit())
            {
                self.hashed.insert(name.to_owned());
                if let Some(shape) = call_shape(&text[end..])
                    .filter(|shape| shape.iter().any(|s| *s != ArgShape::Value))
                {
                    self.hashed_calls
                        .entry(name.to_owned())
                        .or_default()
                        .insert(shape);
                }
            } else if let Some(n) = number("replication_barrier_") {
                let args = arguments(&text[end..]);
                let most = self.barriers.entry(n).or_default();
                *most = (*most).max(args);
            } else if is_native_space(name) && bytes.get(end) == Some(&b'.') {
                let member_start = end + 1;
                if member_start < bytes.len()
                    && (bytes[member_start].is_ascii_alphabetic() || bytes[member_start] == b'_')
                {
                    let member_end = (member_start..bytes.len())
                        .find(|&i| !word(bytes[i]))
                        .unwrap_or(bytes.len());
                    let member = &text[member_start..member_end];
                    if let Some(shape) = call_shape(&text[member_end..])
                        .filter(|shape| shape.iter().any(|s| *s != ArgShape::Value))
                    {
                        self.named_calls
                            .entry((name.to_owned(), member.to_owned()))
                            .or_default()
                            .insert(shape);
                    }
                }
            }
            at = end;
        }
    }

    /// Takes in what another reading took in.
    pub fn add(&mut self, other: &Used) {
        self.cells.extend(&other.cells);
        self.bytes.extend(&other.bytes);
        self.equal.extend(&other.equal);
        self.casts.extend(&other.casts);
        self.hashed.extend(other.hashed.iter().cloned());
        for (name, shapes) in &other.hashed_calls {
            self.hashed_calls
                .entry(name.clone())
                .or_default()
                .extend(shapes.iter().cloned());
        }
        for (key, shapes) in &other.named_calls {
            self.named_calls
                .entry(key.clone())
                .or_default()
                .extend(shapes.iter().cloned());
        }
        self.declared.extend(other.declared.iter().cloned());
        self.vector3_fields.extend(&other.vector3_fields);
        for (n, args) in &other.barriers {
            let most = self.barriers.entry(*n).or_default();
            *most = (*most).max(*args);
        }
    }
}

/// Scans top-level `struct Vector3` declarations in `text` and records which of `X`, `Y`, `Z`
/// are already declared as fields or properties, so the prelude does not redeclare them (`CS0229`).
fn record_vector3_fields(fields: &mut BTreeSet<char>, text: &str) {
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.starts_with([' ', '\t']) {
            i += 1;
            continue;
        }
        let code = line.split("//").next().unwrap_or(line);
        let words: Vec<&str> = code.split_whitespace().take(8).collect();
        let is_vector3_struct = words
            .iter()
            .position(|w| *w == "struct")
            .and_then(|at| words.get(at + 1))
            .is_some_and(|name| {
                name.split(['<', ':', '{'])
                    .next()
                    .unwrap_or_default()
                    .trim_start_matches('@')
                    == "Vector3"
            });
        if !is_vector3_struct {
            i += 1;
            continue;
        }
        let mut depth = 0usize;
        let mut entered = false;
        let mut j = i;
        while j < lines.len() {
            let member_line = lines[j].split("//").next().unwrap_or(lines[j]);
            let opens = member_line.bytes().filter(|&b| b == b'{').count();
            let closes = member_line.bytes().filter(|&b| b == b'}').count();
            if entered && depth == 1 {
                extract_vector3_member_names(fields, member_line);
            } else if !entered {
                if let Some((_, rest)) = member_line.split_once('{') {
                    let body = rest.rsplit_once('}').map_or(rest, |(b, _)| b);
                    for stmt in body.split(';') {
                        extract_vector3_member_names(fields, stmt);
                    }
                }
            }
            if opens > 0 {
                entered = true;
            }
            depth = depth.saturating_add(opens).saturating_sub(closes);
            j += 1;
            if entered && depth == 0 {
                break;
            }
        }
        i = j;
    }
}

/// Extracts any declared `X`, `Y`, or `Z` field or property names from a direct member line of `struct Vector3`.
fn extract_vector3_member_names(fields: &mut BTreeSet<char>, line: &str) {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(['{', '}', '[', '#']) || trimmed.contains('(') {
        return;
    }
    let head = trimmed
        .split([';', '{', '='])
        .next()
        .unwrap_or_default()
        .trim();
    if head.is_empty() {
        return;
    }
    let mut parts = head.split(',');
    let Some(first) = parts.next() else {
        return;
    };
    let mut first_tokens = first.split_whitespace();
    let _first_ty = first_tokens.next();
    if let Some(name) = first_tokens.last() {
        record_xyz_ident(fields, name);
    }
    for extra in parts {
        if let Some(name) = extra.split_whitespace().last() {
            record_xyz_ident(fields, name);
        }
    }
}

fn record_xyz_ident(fields: &mut BTreeSet<char>, token: &str) {
    match token.trim_start_matches('@') {
        "X" => {
            fields.insert('X');
        }
        "Y" => {
            fields.insert('Y');
        }
        "Z" => {
            fields.insert('Z');
        }
        _ => {}
    }
}

/// Whether `name` looks like a native namespace identifier (uppercase ASCII letters, digits, or `_`, with at least one letter).
fn is_native_space(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && name.bytes().any(|b| b.is_ascii_uppercase())
}

/// Classifies the top-level arguments of a call whose `(` `rest` starts with.
fn call_shape(rest: &str) -> Option<Vec<ArgShape>> {
    let inner = rest.strip_prefix('(')?;
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut args = Vec::new();
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == quote {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' if depth == 0 => {
                let slice = inner[start..i].trim();
                if !slice.is_empty() || !args.is_empty() {
                    args.push(classify_arg(slice));
                }
                return Some(args);
            }
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                args.push(classify_arg(inner[start..i].trim()));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Classifies one trimmed argument expression of a native call.
fn classify_arg(raw: &str) -> ArgShape {
    if raw
        .strip_prefix("ref")
        .is_some_and(|rest| rest.starts_with(char::is_whitespace))
    {
        return ArgShape::Ref;
    }
    if raw.starts_with('&')
        || raw.starts_with("addr(")
        || raw.starts_with("byte_offset(")
        || raw.starts_with("stack_address(")
        || raw.starts_with("stack_alloc_zeroed(")
        || starts_with_pointer_cast(raw)
    {
        return ArgShape::Ptr;
    }
    ArgShape::Value
}

/// Whether `raw` begins with a C# pointer cast such as `(void*)x` or `(Cells2*)p`.
fn starts_with_pointer_cast(raw: &str) -> bool {
    let Some(rest) = raw.strip_prefix('(') else {
        return false;
    };
    let mut depth = 1usize;
    for (idx, b) in rest.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    let cast = rest[..idx].trim();
                    return cast.ends_with('*');
                }
            }
            _ => {}
        }
    }
    false
}

/// How many arguments the call whose `(` `rest` starts with hands: commas at its own depth, plus one.
fn arguments(rest: &str) -> usize {
    let Some(inner) = rest.strip_prefix('(') else {
        return 0;
    };
    let (mut depth, mut commas) = (0usize, 0usize);
    for c in inner.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' if depth == 0 => break,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => commas += 1,
            _ => {}
        }
    }
    if inner.starts_with(')') {
        0
    } else {
        commas + 1
    }
}

/// The integers and the floats a `Cell` turns into and is made of: C# reads a cell as any of them, as the conventions say.
const NUMBERS: [&str; 12] = [
    "long", "int", "uint", "ulong", "short", "ushort", "byte", "sbyte", "char", "bool", "float",
    "double",
];

/// The numeric types that meet a cell in mixed binary operators without C# overload ambiguity.
const MIXED_NUMBERS: [&str; 6] = ["int", "uint", "long", "ulong", "float", "double"];

/// The integral types that meet a cell in mixed bitwise operators (excluding `bool`, which would trigger `CS0217` on `&&`/`||`).
const MIXED_BITWISE: [&str; 4] = ["int", "uint", "long", "ulong"];

/// The members of a word that holds a number of no proved kind: made of and turned into any number, with every operator.
fn numeric(ty: &str) -> String {
    let mut out = String::new();
    for n in NUMBERS {
        let _ = writeln!(
            out,
            "    public static implicit operator {ty}({n} v) => default;"
        );
        let _ = writeln!(
            out,
            "    public static implicit operator {n}({ty} v) => default;"
        );
    }
    for op in ["+", "-", "*", "/", "%", "&", "|", "^"] {
        let _ = writeln!(
            out,
            "    public static {ty} operator {op}({ty} a, {ty} b) => default;"
        );
    }
    for op in ["+", "-", "*", "/", "%"] {
        for n in MIXED_NUMBERS {
            let _ = writeln!(
                out,
                "    public static {ty} operator {op}({ty} a, {n} b) => default;"
            );
            let _ = writeln!(
                out,
                "    public static {ty} operator {op}({n} a, {ty} b) => default;"
            );
        }
    }
    for op in ["&", "|", "^"] {
        for n in MIXED_BITWISE {
            let _ = writeln!(
                out,
                "    public static {ty} operator {op}({ty} a, {n} b) => default;"
            );
            let _ = writeln!(
                out,
                "    public static {ty} operator {op}({n} a, {ty} b) => default;"
            );
        }
    }
    for op in ["<<", ">>", ">>>"] {
        for rhs in ["int", "uint", ty] {
            let _ = writeln!(
                out,
                "    public static {ty} operator {op}({ty} a, {rhs} b) => default;"
            );
        }
    }
    for op in ["==", "!=", "<", ">", "<=", ">="] {
        let _ = writeln!(
            out,
            "    public static bool operator {op}({ty} a, {ty} b) => default;"
        );
        for n in MIXED_NUMBERS {
            let _ = writeln!(
                out,
                "    public static bool operator {op}({ty} a, {n} b) => default;"
            );
            let _ = writeln!(
                out,
                "    public static bool operator {op}({n} a, {ty} b) => default;"
            );
        }
    }
    for op in ["==", "!="] {
        let _ = writeln!(
            out,
            "    public static bool operator {op}({ty} a, bool b) => default;"
        );
        let _ = writeln!(
            out,
            "    public static bool operator {op}(bool a, {ty} b) => default;"
        );
    }
    for op in ["-", "~", "!", "++", "--"] {
        let _ = writeln!(
            out,
            "    public static {ty} operator {op}({ty} a) => default;"
        );
    }
    let _ = writeln!(
        out,
        "    public static bool operator true({ty} a) => default;"
    );
    let _ = writeln!(
        out,
        "    public static bool operator false({ty} a) => default;"
    );
    out.push_str("    public Cell this[Cell i] { get => default; set { } }\n");
    out.push_str("    public override bool Equals(object o) => default;\n");
    out.push_str("    public override int GetHashCode() => default;\n");
    out
}

/// The members of a value copied whole: compared whole, its cells reached by index, and read from where a cell stands, `(Cells2)x`.
fn whole(ty: &str) -> String {
    format!(
        "    public static bool operator ==({ty} a, {ty} b) => default;\n    \
         public static bool operator !=({ty} a, {ty} b) => default;\n    \
         public static bool operator ==(Cell a, {ty} b) => default;\n    \
         public static bool operator !=(Cell a, {ty} b) => default;\n    \
         public static implicit operator {ty}(Cell v) => default;\n    \
         public Cell this[Cell i] {{ get => default; set {{ }} }}\n    \
         public override bool Equals(object o) => default;\n    \
         public override int GetHashCode() => default;\n"
    )
}

/// The engine's handles a natives list types a value of two cells as, and the one that holds any of the world's kinds.
const HANDLES: &[&str] = &crate::names::natives::WIDE_HANDLES;

/// The helpers a source calls by name, each with the signature its uses take; one of a numbered family is written for each number the sources use.
const HELPERS: &str = r#"    public static AnyEnumerator GetEnumerator(this object self) => default;
    public static float as_f32(Cell v) => default;
    public static double as_f64(Cell v) => default;
    public static int as_i32(Cell v) => default;
    public static uint as_u32(Cell v) => default;
    public static long as_i64(Cell v) => default;
    public static ulong as_u64(Cell v) => default;
    public static float float_bits(Cell v) => default;
    public static double double_bits(Cell v) => default;
    public static long i32_to_i64(Cell v) => default;
    public static float i32_to_f32(Cell v) => default;
    public static double i32_to_f64(Cell v) => default;
    public static int f32_to_i32(Cell v) => default;
    public static long f32_to_i64(Cell v) => default;
    public static double f32_to_f64(Cell v) => default;
    public static float f64_to_f32(Cell v) => default;
    public static int f64_to_i32(Cell v) => default;
    public static long f64_to_i64(Cell v) => default;
    public static ulong u32_to_u64(Cell v) => default;
    public static float u32_to_f32(Cell v) => default;
    public static double u32_to_f64(Cell v) => default;
    public static float i64_to_f32(Cell v) => default;
    public static double i64_to_f64(Cell v) => default;
    public static float u64_to_f32(Cell v) => default;
    public static double u64_to_f64(Cell v) => default;
    public static int max_i32(Cell a, Cell b) => default;
    public static int min_i32(Cell a, Cell b) => default;
    public static int clamp_i32(Cell v, Cell low, Cell high) => default;
    public static int abs_i32(Cell v) => default;
    public static long max_i64(Cell a, Cell b) => default;
    public static long min_i64(Cell a, Cell b) => default;
    public static uint max_u32(Cell a, Cell b) => default;
    public static uint min_u32(Cell a, Cell b) => default;
    public static float max_f32(Cell a, Cell b) => default;
    public static float min_f32(Cell a, Cell b) => default;
    public static float clamp_f32(Cell v, Cell low, Cell high) => default;
    public static float abs_f32(Cell v) => default;
    public static float sign_f32(Cell v) => default;
    public static float lerp_f32(Cell a, Cell b, Cell t) => default;
    public static float round_half_up_f32(Cell v) => default;
    public static int integer_power_rounded(Cell a, Cell b) => default;
    public static float sqrtf(Cell v) => default;
    public static float sinf(Cell v) => default;
    public static float cosf(Cell v) => default;
    public static float tanf(Cell v) => default;
    public static float asinf(Cell v) => default;
    public static float acosf(Cell v) => default;
    public static float atanf(Cell v) => default;
    public static float atan2f(Cell y, Cell x) => default;
    public static float floorf(Cell v) => default;
    public static float ceilf(Cell v) => default;
    public static float powf(Cell a, Cell b) => default;
    public static Vector3 packed_vector_add(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_add(object a, object b, object c) => default;
    public static Vector3 packed_vector_add(object a, object b, object c, object d) => default;
    public static Vector3 packed_vector_subtract(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_subtract(object a, object b, object c) => default;
    public static Vector3 packed_vector_subtract(object a, object b, object c, object d) => default;
    public static Vector3 packed_vector_multiply(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_multiply(object a, object b, object c) => default;
    public static Vector3 packed_vector_multiply(object a, object b, object c, object d) => default;
    public static Vector3 packed_vector_divide(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_divide(object a, object b, object c) => default;
    public static Vector3 packed_vector_divide(object a, object b, object c, object d) => default;
    public static Vector3 packed_vector_min(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_min(object a, object b, object c) => default;
    public static Vector3 packed_vector_min(object a, object b, object c, object d) => default;
    public static Vector3 packed_vector_max(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_max(object a, object b, object c) => default;
    public static Vector3 packed_vector_max(object a, object b, object c, object d) => default;
    public static Vector3 packed_vector_clamp(Vector3 v, Vector3 low, Vector3 high) => default;
    public static Vector3 packed_vector_clamp(object a, object b, object c, object d) => default;
    public static Vector3 packed_vector_clamp(object a, object b, object c, object d, object e) => default;
    public static Vector3 packed_vector_clamp(object a, object b, object c, object d, object e, object f) => default;
    public static Vector3 packed_vector_lerp(Vector3 a, Vector3 b, Vector3 t) => default;
    public static Vector3 packed_vector_lerp(object a, object b, object c, object d) => default;
    public static Vector3 packed_vector_lerp(object a, object b, object c, object d, object e) => default;
    public static Vector3 packed_vector_lerp(object a, object b, object c, object d, object e, object f) => default;
    public static Vector3 packed_vector_fma(Vector3 a, Vector3 b, Vector3 c) => default;
    public static Vector3 packed_vector_fma(object a, object b, object c, object d) => default;
    public static Vector3 packed_vector_fma(object a, object b, object c, object d, object e) => default;
    public static Vector3 packed_vector_fma(object a, object b, object c, object d, object e, object f) => default;
    public static Vector3 packed_vector_scale(Cell by, Vector3 v) => default;
    public static Vector3 packed_vector_scale(object by, object v0, object v1) => default;
    public static Vector3 packed_vector_splat(Cell v) => default;
    public static Vector3 packed_vector_normalize3(Vector3 v) => default;
    public static Vector3 packed_vector_normalize3(object v0, object v1) => default;
    public static Vector3 packed_vector_normalize4(Vector3 v) => default;
    public static Vector3 packed_vector_normalize4(object v0, object v1) => default;
    public static Vector3 packed_vector_from_xyz(Cell x, Cell y, Cell z) => default;
    public static float packed_vector_dot3(Vector3 a, Vector3 b) => default;
    public static float packed_vector_dot3(object a, object b, object c) => default;
    public static float packed_vector_dot3(object a, object b, object c, object d) => default;
    public static float packed_vector_dot4(Vector3 a, Vector3 b) => default;
    public static float packed_vector_dot4(object a, object b, object c) => default;
    public static float packed_vector_dot4(object a, object b, object c, object d) => default;
    public static void zero_bytes(Cell at, int count) { }
    public static void zero_bytes(object at, int count) { }
    public static void store_bytes(Cell at, int offset, int count, Cell value) { }
    public static void store_bytes(Cell at, int offset, int count, object value) { }
    public static void store_bytes(object at, int offset, int count, Cell value) { }
    public static void store_bytes(object at, int offset, int count, object value) { }
    public static Cell load_bytes(Cell at, int offset, int count) => default;
    public static Cell load_bytes(object at, int offset, int count) => default;
    public static Cell extract_bytes(Cell value, int offset, int count) => default;
    public static Cell extract_bytes(object value, int offset, int count) => default;
    public static void store_f32_slots(Cell at, int offset, Cell value) { }
    public static void store_f32_slots(Cell at, int offset, object value) { }
    public static void store_f32_slots(object at, int offset, Cell value) { }
    public static void store_f32_slots(object at, int offset, object value) { }
    public static void initialize_from_constant(Cell array, int constant) { }
    public static void initialize_from_constant(object array, int constant) { }
    public static Cell addr<T>(ref T v) => default;
    public static Cell* stack_alloc_zeroed(int count, int align) => default;
    public static Cell* stack_address(int offset) => default;
    public static Cell* byte_offset(Cell at, Cell by) => default;
    public static Cell* byte_offset(object at, Cell by) => default;
    public static Cell byte_offset_cell(Cell a, int o) => default;
    public static Cell byte_offset_cell(object a, int o) => default;
    public static object weak_reference(Cell target) => default;
    public static object weak_reference(object target) => default;
    public static ScriptDelegate del(System.Delegate d) => default;
    public static ScriptDelegate make_delegate(object target, object fn) => default;
    public static ScriptDelegate make_delegate(object target, Cell fn) => default;
    public static ScriptDelegate make_delegate(Cell target, object fn) => default;
    public static ScriptDelegate make_delegate(Cell target, Cell fn) => default;
    public static Cell box<T>(Cell cell) => default;
    public static Cell box<T>(params object[] cells) => default;
    public static Cell box_at<T>(Cell at) => default;
    public static Cell box_at<T>(object at) => default;
    public static T try_cast<T>(Cell v) => default;
    public static T try_cast<T>(object v) => default;
    public static Cell Hash(string text) => default;
    public static Cell BuiltinGlobal(int index) => default;
    public static Cell BuiltinFunction(int ty, int method) => default;
    public static Cell VirtualFunction(Cell receiver, object type, int slot) => default;
    public static Cell VirtualFunction(object receiver, object type, int slot) => default;
    public static Cell VirtualFunction(Cell receiver, int slot) => default;
    public static Cell VirtualFunction(object receiver, int slot) => default;
"#;

/// Writes one `CellsN` struct, with a tuple conversion where `n` fits C#'s tuple arity (`2..=8`).
///
/// ⚠ Cross-type `==`/`!=` overloads always place the containing struct on the right (`(Other, T)`),
/// never on the left (`(T, Other)`). That guarantees `x == default` has `T.==(T, T)` as the unique
/// best match (identity on arg 1 beats every conversion; arg 2 ties on `default -> T`), while
/// `a == b` still has an exact `(A, B)` match declared on `B`.
// ⚠ A number is a cell, and a cell is read where a value of cells stands: the conversion from a
// number says in one step what the two say. `Bytes4` is the word of four bytes a field of no
// proved width is declared as, so a value of cells is stored in one and read from it.
fn cells_struct(out: &mut String, n: u32, own: &impl Fn(&str) -> bool, bytes4: bool) {
    let ty = format!("Cells{n}");
    let _ = write!(out, "public struct {ty}\n{{\n{}", whole(&ty));
    for number in ["int", "uint", "float"] {
        let _ = writeln!(
            out,
            "    public static implicit operator {ty}({number} v) => default;"
        );
    }
    if bytes4 {
        let _ = writeln!(
            out,
            "    public static implicit operator {ty}(Bytes4 v) => default;\n    \
             public static implicit operator Bytes4({ty} v) => default;"
        );
    }
    if (2..=8).contains(&n) {
        let tuple = vec!["Cell"; n as usize].join(", ");
        let _ = writeln!(
            out,
            "    public static implicit operator {ty}(({tuple}) v) => default;"
        );
    }
    if n == 2 {
        out.push_str(
            "    public static implicit operator Cells2(System.Collections.DictionaryEntry v) => default;\n",
        );
        out.push_str(
            "    public static implicit operator System.Collections.DictionaryEntry(Cells2 v) => default;\n",
        );
        // A `Guid` is sixteen bytes, as two cells are, and a pair of enum values is a cell each.
        out.push_str(
            "    public static implicit operator Cells2(System.Guid v) => default;\n    \
             public static implicit operator System.Guid(Cells2 v) => default;\n    \
             public static implicit operator (System.Enum, System.Enum)(Cells2 v) => default;\n",
        );
        for handle in HANDLES.iter().copied().filter(|handle| !own(handle)) {
            for op in ["==", "!="] {
                let _ = writeln!(
                    out,
                    "    public static bool operator {op}({handle} a, Cells2 b) => default;"
                );
            }
        }
        if !own("Handle") {
            for op in ["==", "!="] {
                let _ = writeln!(
                    out,
                    "    public static bool operator {op}(Handle a, Cells2 b) => default;"
                );
            }
        }
        for op in ["==", "!="] {
            let _ = writeln!(
                out,
                "    public static bool operator {op}(Vector3 a, Cells2 b) => default;"
            );
            let _ = writeln!(
                out,
                "    public static bool operator {op}((Cell, Cell) a, Cells2 b) => default;"
            );
        }
    }
    out.push_str("}\n\n");
}

/// A natives list's type as a parameter or a result of a stub: what the printer writes a value of it as.
fn native_type(ty: &NativeType, parameter: bool) -> String {
    let by_ref = |kind: &Kind| match native_kind(kind, ty) {
        Some(under) if parameter => format!("ref {under}"),
        Some(under) => format!("{under}*"),
        None => "void*".to_owned(),
    };
    match &ty.kind {
        Kind::Pointer => match &ty.pointee {
            Some(kind) => by_ref(kind),
            None => "void*".to_owned(),
        },
        kind => native_kind(kind, ty).unwrap_or_else(|| match ty.cells {
            0 => "void".to_owned(),
            1 => "Cell".to_owned(),
            n => format!("Cells{n}"),
        }),
    }
}

/// The C# spelling of a kind a natives list states; `None` for one it states nothing of.
fn native_kind(kind: &Kind, ty: &NativeType) -> Option<String> {
    Some(match kind {
        Kind::Bool => "bool".to_owned(),
        Kind::I32 => "int".to_owned(),
        Kind::F32 => "float".to_owned(),
        // ⚠ The helper `Hash("x")` takes the name: a hash is the number it is.
        Kind::Hash => "uint".to_owned(),
        Kind::Vector => "Vector3".to_owned(),
        Kind::String => "string".to_owned(),
        Kind::Handle => {
            let base = ty.ty.trim_end_matches('*').trim();
            if HANDLES.contains(&base) {
                base.to_owned()
            } else {
                "Handle".to_owned()
            }
        }
        _ => return None,
    })
}

/// The prelude of an export: the words, the helpers, the natives of the list `names` holds, and every numbered word and helper `used` says the sources name.
pub fn prelude(names: &Names, used: &Used) -> String {
    let mut out = String::from(
        "// OpenRage: the prelude of the decompiled GTA VI scripts, written so that the folder compiles as one C#\n\
         // project; every member is a stub of the shape the sources use, and does nothing.\n\
         global using static ScriptHelpers;\n\
         global using static Natives;\n\n",
    );
    let own = |ty: &str| used.declared.contains(ty);
    if !own("AnyEnumerator") {
        out.push_str(
            "public struct AnyEnumerator\n{\n    \
             public object Current => default;\n    \
             public bool MoveNext() => default;\n}\n\n",
        );
    }
    // ⚠ A cell of no proved kind may hold an address: it is made of and turned into a pointer too.
    // ⚠ No `object` equality overload: `cell == null` would then be ambiguous with `void*`.
    // ⚠ A cell that holds a reference is turned into a `Type`, an `Array` or a `Delegate` where
    // one is asked for, which also compares it with a `typeof`, by `Type`'s own `==`. None is
    // turned into a cell: `null` would then reach a cell by a pointer and by a class, and by
    // neither (`CS0037`).
    let _ = write!(
        out,
        "public unsafe struct Cell\n{{\n{}    \
         public AnyEnumerator GetEnumerator() => default;\n    \
         public bool MoveNext() => default;\n    \
         public object Current => default;\n    \
         public static implicit operator Cell(void* v) => default;\n    \
         public static implicit operator void*(Cell v) => default;\n    \
         public static implicit operator System.Type(Cell v) => default;\n    \
         public static implicit operator System.Array(Cell v) => default;\n    \
         public static implicit operator System.Delegate(Cell v) => default;\n    \
         public static bool operator ==(Cell a, void* b) => default;\n    \
         public static bool operator !=(Cell a, void* b) => default;\n    \
         public static bool operator ==(void* a, Cell b) => default;\n    \
         public static bool operator !=(void* a, Cell b) => default;\n    \
         public static bool operator ==((Cell, Cell) a, Cell b) => default;\n    \
         public static bool operator !=((Cell, Cell) a, Cell b) => default;\n    \
         public static bool operator ==(Cell a, (Cell, Cell) b) => default;\n    \
         public static bool operator !=(Cell a, (Cell, Cell) b) => default;\n}}\n\n",
        numeric("Cell")
    );
    if !own("ScriptDelegate") {
        out.push_str("public delegate Cell ScriptDelegate(params object[] args);\n\n");
    }
    let bytes4 = used.bytes.contains(&4);
    for n in &used.cells {
        cells_struct(&mut out, *n, &own, bytes4);
    }
    for n in &used.bytes {
        let ty = format!("Bytes{n}");
        let _ = write!(
            out,
            "public struct {ty}\n{{\n{}    public static implicit operator Cell({ty} v) => default;\n    \
             public static implicit operator {ty}(Cell v) => default;\n",
            numeric(&ty)
        );
        for op in ["+", "-", "*", "/", "%", "&", "|", "^"] {
            let _ = writeln!(
                out,
                "    public static Cell operator {op}({ty} a, Cell b) => default;"
            );
            let _ = writeln!(
                out,
                "    public static Cell operator {op}(Cell a, {ty} b) => default;"
            );
        }
        for op in ["<<", ">>", ">>>"] {
            let _ = writeln!(
                out,
                "    public static {ty} operator {op}({ty} a, Cell b) => default;"
            );
        }
        for op in ["==", "!=", "<", ">", "<=", ">="] {
            let _ = writeln!(
                out,
                "    public static bool operator {op}({ty} a, Cell b) => default;"
            );
            let _ = writeln!(
                out,
                "    public static bool operator {op}(Cell a, {ty} b) => default;"
            );
        }
        out.push_str("}\n\n");
    }
    if !own("Handle") {
        let _ = write!(out, "public struct Handle\n{{\n{}", whole("Handle"));
        out.push_str("    public static implicit operator Handle(Cells2 v) => default;\n");
        out.push_str("    public static implicit operator Cells2(Handle v) => default;\n");
        out.push_str("    public static implicit operator Handle((Cell, Cell) v) => default;\n");
        for handle in HANDLES.iter().filter(|handle| !own(handle)) {
            let _ = writeln!(
                out,
                "    public static implicit operator Handle({handle} v) => default;"
            );
            for op in ["==", "!="] {
                let _ = writeln!(
                    out,
                    "    public static bool operator {op}({handle} a, Handle b) => default;"
                );
            }
        }
        for op in ["==", "!="] {
            let _ = writeln!(
                out,
                "    public static bool operator {op}(Cells2 a, Handle b) => default;"
            );
            let _ = writeln!(
                out,
                "    public static bool operator {op}((Cell, Cell) a, Handle b) => default;"
            );
        }
        out.push_str("}\n\n");
    }
    for handle in HANDLES.iter().copied().filter(|handle| !own(handle)) {
        let _ = write!(out, "public struct {handle}\n{{\n{}", whole(handle));
        let _ = writeln!(
            out,
            "    public static implicit operator {handle}(Cells2 v) => default;"
        );
        let _ = writeln!(
            out,
            "    public static implicit operator Cells2({handle} v) => default;"
        );
        let _ = writeln!(
            out,
            "    public static implicit operator {handle}((Cell, Cell) v) => default;"
        );
        // ⚠ Only `(Other, handle)` lives on `handle` (never `(handle, Other)`): `handle == default`
        // then binds unambiguously to `(handle, handle)` while `(handle, Other)` lives on `Other`.
        for other in ["Cells2", "Handle", "(Cell, Cell)"] {
            for op in ["==", "!="] {
                let _ = writeln!(
                    out,
                    "    public static bool operator {op}({other} a, {handle} b) => default;"
                );
            }
        }
        let _ = writeln!(
            out,
            "    public static implicit operator {handle}(Handle v) => default;"
        );
        if handle == "Entity" {
            for other in HANDLES
                .iter()
                .copied()
                .filter(|other| *other != "Entity" && !own(other))
            {
                for op in ["==", "!="] {
                    let _ = writeln!(
                        out,
                        "    public static bool operator {op}({other} a, Entity b) => default;"
                    );
                }
            }
        } else if !own("Entity") {
            let _ = writeln!(
                out,
                "    public static implicit operator Entity({handle} v) => default;"
            );
            let _ = writeln!(
                out,
                "    public static implicit operator {handle}(Entity v) => default;"
            );
            for op in ["==", "!="] {
                let _ = writeln!(
                    out,
                    "    public static bool operator {op}(Entity a, {handle} b) => default;"
                );
            }
        }
        out.push_str("}\n\n");
    }
    // ⚠ A list may name a script's own type `Vector3` too, which its source declares with
    // fields of no proved kind and no constructor: the vector a native takes is this one.
    // Omit any `X`/`Y`/`Z` field that a source-declared `struct Vector3` already provides so
    // member accesses never hit `CS0229` ambiguity.
    let missing_xyz: Vec<&str> = [('X', "X"), ('Y', "Y"), ('Z', "Z")]
        .into_iter()
        .filter_map(|(ch, name)| (!used.vector3_fields.contains(&ch)).then_some(name))
        .collect();
    out.push_str("public struct Vector3\n{\n");
    if !missing_xyz.is_empty() {
        let _ = writeln!(out, "    public float {};", missing_xyz.join(", "));
    }
    if used.vector3_fields.is_empty() {
        out.push_str("    public Vector3(float x, float y, float z) { X = x; Y = y; Z = z; }\n");
    } else {
        out.push_str("    public Vector3(float x, float y, float z) { this = default; }\n");
    }
    out.push_str(
        "    public Cell this[Cell i] { get => default; set { } }\n    \
         public static implicit operator Vector3(Cell v) => default;\n    \
         public static implicit operator Vector3(Cells2 v) => default;\n    \
         public static implicit operator Cells2(Vector3 v) => default;\n    \
         public static implicit operator Vector3((Cell, Cell, Cell) v) => default;\n    \
         public static implicit operator Vector3((float, float, float) v) => default;\n    \
         public static bool operator ==(Vector3 a, Vector3 b) => default;\n    \
         public static bool operator !=(Vector3 a, Vector3 b) => default;\n    \
         public static bool operator ==(Cell a, Vector3 b) => default;\n    \
         public static bool operator !=(Cell a, Vector3 b) => default;\n    \
         public static bool operator ==(Cells2 a, Vector3 b) => default;\n    \
         public static bool operator !=(Cells2 a, Vector3 b) => default;\n    \
         public static Vector3 operator +(Vector3 a, Vector3 b) => default;\n    \
         public static Vector3 operator -(Vector3 a, Vector3 b) => default;\n    \
         public static Vector3 operator -(Vector3 a) => default;\n    \
         public static Vector3 operator *(Vector3 a, Vector3 b) => default;\n    \
         public static Vector3 operator *(Vector3 a, float b) => default;\n    \
         public static Vector3 operator *(float a, Vector3 b) => default;\n    \
         public static Vector3 operator *(Vector3 a, Cell b) => default;\n    \
         public static Vector3 operator *(Cell a, Vector3 b) => default;\n    \
         public static Vector3 operator /(Vector3 a, Vector3 b) => default;\n    \
         public static Vector3 operator /(Vector3 a, float b) => default;\n    \
         public static Vector3 operator /(Vector3 a, Cell b) => default;\n    \
         public override bool Equals(object o) => default;\n    \
         public override int GetHashCode() => default;\n}\n\n",
    );
    if !used.cells.contains(&2) {
        cells_struct(&mut out, 2, &own, bytes4);
    }
    out.push_str("public static unsafe class ScriptHelpers\n{\n");
    out.push_str(HELPERS);
    for n in &used.equal {
        let _ = writeln!(
            out,
            "    public static bool bytes_equal_{n}(void* a, void* b) => default;"
        );
    }
    for n in &used.casts {
        let _ = writeln!(
            out,
            "    public static T cast_mode_{n}<T>(Cell value) => default;"
        );
        let _ = writeln!(
            out,
            "    public static T cast_mode_{n}<T>(object value) => default;"
        );
    }
    for (n, args) in &used.barriers {
        let params: Vec<String> = (0..*args).map(|i| format!("int a{i}")).collect();
        let _ = writeln!(
            out,
            "    public static void replication_barrier_{n}({}) {{ }}",
            params.join(", ")
        );
        let _ = writeln!(
            out,
            "    public static void replication_barrier_{n}(params object[] args) {{ }}"
        );
    }
    out.push_str("}\n\n");
    natives(&mut out, names, used);
    out.push_str(
        "namespace System\n{\n    public static unsafe class Rage\n    {\n        \
         public static Cell CompareExchange(Cell location, Cell value, Cell comparand) => default;\n        \
         public static Cell CompareExchange(Cell location, Cell value, object comparand) => default;\n        \
         public static Cell CompareExchange(Cell location, object value, Cell comparand) => default;\n        \
         public static Cell CompareExchange(Cell location, object value, object comparand) => default;\n        \
         public static Cell CompareExchange(object location, Cell value, Cell comparand) => default;\n        \
         public static Cell CompareExchange(object location, Cell value, object comparand) => default;\n        \
         public static Cell CompareExchange(object location, object value, Cell comparand) => default;\n        \
         public static Cell CompareExchange(object location, object value, object comparand) => default;\n        \
         public static Cell CompareExchange<T>(ref T location, Cell value, Cell comparand) => default;\n        \
         public static Cell CompareExchange<T>(ref T location, Cell value, object comparand) => default;\n        \
         public static Cell CompareExchange<T>(ref T location, object value, Cell comparand) => default;\n        \
         public static Cell CompareExchange<T>(ref T location, object value, object comparand) => default;\n        \
         public static Cell CompareExchange(params object[] args) => default;\n    }\n}\n",
    );
    out
}

fn stub_line(result: &str, name: &str, generics: Option<&str>, params: &str) -> String {
    let type_params = generics.map_or_else(String::new, |g| format!("<{g}>"));
    match result {
        "void" => format!("    public static void {name}{type_params}({params}) {{ }}"),
        result => format!("    public static {result} {name}{type_params}({params}) => default;"),
    }
}

fn push_unique(overloads: &mut Vec<String>, line: String) {
    if !overloads.contains(&line) {
        overloads.push(line);
    }
}

struct RefParam {
    under: String,
    name: String,
    typed_ptr: String,
    void_ptr: String,
}

struct TypedParam {
    declared: String,
    name: String,
    accepts_ptr: bool,
    pointer: Option<RefParam>,
}

/// Generates the full overload set for a native, combining its natives-list signature (if any) with observed pointer/`ref` call-site shapes.
fn native_overloads(
    name: &str,
    signature: Option<&NativeSignature>,
    scanned: Option<&BTreeSet<Vec<ArgShape>>>,
    own: &impl Fn(&str) -> bool,
) -> String {
    let result = signature
        .and_then(|signature| signature.result.as_ref())
        .map_or_else(|| "Cell".to_owned(), |ty| native_type(ty, false));
    let Some(params) = signature.and_then(|signature| signature.params.as_ref()) else {
        let mut overloads: Vec<String> = Vec::new();
        if let Some(shapes) = scanned {
            let refs: Vec<&Vec<ArgShape>> = shapes.iter().collect();
            push_call_site_overloads(&mut overloads, name, &result, &refs);
        }
        push_unique(
            &mut overloads,
            stub_line(&result, name, None, "params object[] args"),
        );
        return overloads.join("\n");
    };
    // ⚠ The source hands a stated pointer as `ref x` where x holds what it reaches, as `&x` where
    // it does not, and as `void*` / `Cell*` where the pointee is not proved; a `params object[]`
    // fallback catches arity or type drift in GTA VI.
    let typed: Vec<TypedParam> = params
        .iter()
        .enumerate()
        .map(|(n, p)| {
            // ⚠ A list may give a name C# does not take (`1`): it is then the parameter's place.
            let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
            let named = p.name.bytes().all(plain)
                && p.name.bytes().next().is_some_and(|b| !b.is_ascii_digit());
            let pname = match named {
                false => format!("p{n}"),
                true => super::ident(&p.name),
            };
            let ty = native_type(&p.ty, true);
            let pointer = ty.strip_prefix("ref ").map(|under| RefParam {
                under: under.to_owned(),
                name: pname.clone(),
                typed_ptr: format!("{under}* {pname}"),
                void_ptr: format!("void* {pname}"),
            });
            let accepts_ptr = pointer.is_some() || ty == "void*" || ty == "Cell";
            TypedParam {
                declared: format!("{ty} {pname}"),
                name: pname,
                accepts_ptr,
                pointer,
            }
        })
        .collect();
    let refs = typed.iter().filter(|tp| tp.pointer.is_some()).count();
    let forms = if refs <= 3 { 1usize << refs } else { 1 };
    let mut overloads: Vec<String> = Vec::new();
    for form in 0..forms {
        let mut k = 0;
        let written: Vec<&str> = typed
            .iter()
            .map(|tp| match &tp.pointer {
                Some(rp) => {
                    let bit = form >> k & 1;
                    k += 1;
                    if bit == 1 {
                        rp.typed_ptr.as_str()
                    } else {
                        tp.declared.as_str()
                    }
                }
                None => tp.declared.as_str(),
            })
            .collect();
        push_unique(
            &mut overloads,
            stub_line(&result, name, None, &written.join(", ")),
        );
    }
    if (1..=3).contains(&refs) {
        for form in 1..forms {
            let mut k = 0;
            let written: Vec<&str> = typed
                .iter()
                .map(|tp| match &tp.pointer {
                    Some(rp) => {
                        let bit = form >> k & 1;
                        k += 1;
                        if bit == 1 {
                            rp.void_ptr.as_str()
                        } else {
                            tp.declared.as_str()
                        }
                    }
                    None => tp.declared.as_str(),
                })
                .collect();
            push_unique(
                &mut overloads,
                stub_line(&result, name, None, &written.join(", ")),
            );
        }
    } else if refs > 3 {
        let written: Vec<&str> = typed
            .iter()
            .map(|tp| match &tp.pointer {
                Some(rp) => rp.void_ptr.as_str(),
                None => tp.declared.as_str(),
            })
            .collect();
        push_unique(
            &mut overloads,
            stub_line(&result, name, None, &written.join(", ")),
        );
    }
    if refs == 1 {
        let ref_under = typed
            .iter()
            .find_map(|tp| tp.pointer.as_ref().map(|rp| rp.under.as_str()))
            .unwrap_or_default();
        let mut loose: Vec<&str> = vec!["Cell", "Bytes4"];
        if HANDLES.contains(&ref_under) || ref_under == "Handle" {
            if !own("Handle") {
                loose.push("Handle");
            }
            loose.push("Cells2");
            for handle in HANDLES.iter().copied().filter(|h| !own(h)) {
                loose.push(handle);
            }
        } else if ref_under == "Vector3" {
            loose.push("Cells2");
        }
        for loose_ty in loose {
            let written: Vec<String> = typed
                .iter()
                .map(|tp| match &tp.pointer {
                    Some(rp) => format!("ref {loose_ty} {}", rp.name),
                    None => tp.declared.clone(),
                })
                .collect();
            push_unique(
                &mut overloads,
                stub_line(&result, name, None, &written.join(", ")),
            );
        }
    }
    // Generic `ref` fallback catches any remaining exact-type mismatch on `ref` parameters;
    // C# always prefers non-generic concrete overloads when both match.
    if (1..=3).contains(&refs) {
        for form in 0..(forms - 1) {
            let mut k = 0usize;
            let mut tparams: Vec<String> = Vec::new();
            let written: Vec<String> = typed
                .iter()
                .map(|tp| match &tp.pointer {
                    Some(rp) => {
                        let bit = form >> k & 1;
                        k += 1;
                        if bit == 1 {
                            rp.void_ptr.clone()
                        } else {
                            let tp_name = format!("TRef{}", tparams.len());
                            let param = format!("ref {tp_name} {}", rp.name);
                            tparams.push(tp_name);
                            param
                        }
                    }
                    None => tp.declared.clone(),
                })
                .collect();
            push_unique(
                &mut overloads,
                stub_line(
                    &result,
                    name,
                    Some(&tparams.join(", ")),
                    &written.join(", "),
                ),
            );
        }
    }
    // Add call-site overloads only for shapes not covered by the DB overloads above, keeping
    // disjoint arities and mismatched/`>3` `ref` sets separate from same-arity extra pointers
    // so no DB-typed native ever introduces `CS0121` ambiguity.
    if let Some(shapes) = scanned {
        let mut disjoint: Vec<&Vec<ArgShape>> = Vec::new();
        let mut same_arity_extra_ptr: Vec<&Vec<ArgShape>> = Vec::new();
        for shape in shapes {
            if shape.len() != typed.len() {
                disjoint.push(shape);
                continue;
            }
            let has_mismatched_ref = shape
                .iter()
                .enumerate()
                .any(|(i, kind)| *kind == ArgShape::Ref && typed[i].pointer.is_none());
            let has_uncovered_many_ref = refs > 3 && shape.contains(&ArgShape::Ref);
            if has_mismatched_ref || has_uncovered_many_ref {
                disjoint.push(shape);
                continue;
            }
            let has_extra_ptr = shape
                .iter()
                .enumerate()
                .any(|(i, kind)| *kind == ArgShape::Ptr && !typed[i].accepts_ptr);
            if has_extra_ptr {
                same_arity_extra_ptr.push(shape);
            }
        }
        if !disjoint.is_empty() {
            push_call_site_overloads(&mut overloads, name, &result, &disjoint);
        }
        if !same_arity_extra_ptr.is_empty() {
            push_same_arity_ptr_overloads(
                &mut overloads,
                name,
                &result,
                &typed,
                &same_arity_extra_ptr,
            );
        }
    }
    push_unique(
        &mut overloads,
        stub_line(&result, name, None, "params object[] args"),
    );
    overloads.join("\n")
}

/// Closes a non-empty set of pointer bitmasks under bitwise OR when the union has at most 4 bits, else collapses to the union.
fn close_ptr_masks(ptr_masks: BTreeSet<u128>) -> BTreeSet<u128> {
    let union = ptr_masks.iter().copied().fold(0u128, |a, b| a | b);
    if union.count_ones() <= 4 {
        let mut set = ptr_masks;
        loop {
            let mut extra = Vec::new();
            for &a in &set {
                for &b in &set {
                    let m = a | b;
                    if !set.contains(&m) {
                        extra.push(m);
                    }
                }
            }
            if extra.is_empty() {
                break;
            }
            set.extend(extra);
        }
        set
    } else {
        BTreeSet::from([union])
    }
}

/// Appends `(Cell / object / ref TRef{k})` overloads matching observed pointer and `ref` call-site shapes.
fn push_call_site_overloads(
    overloads: &mut Vec<String>,
    name: &str,
    result: &str,
    shapes: &[&Vec<ArgShape>],
) {
    // Group call sites by `(arity, ref_positions)` and close pointer masks under bitwise OR
    // so that multiple pointer call sites of the same arity form a join-semilattice with
    // zero C# overload ambiguity (`Cell` strictly beats `object` for every `Cell`/pointer/number).
    let mut groups: BTreeMap<(usize, Vec<usize>), BTreeSet<u128>> = BTreeMap::new();
    for shape in shapes {
        let arity = shape.len();
        if arity > 128 {
            continue;
        }
        let mut ref_positions = Vec::new();
        let mut ptr_mask = 0u128;
        for (i, kind) in shape.iter().enumerate() {
            match kind {
                ArgShape::Ref => ref_positions.push(i),
                ArgShape::Ptr => ptr_mask |= 1u128 << i,
                ArgShape::Value => {}
            }
        }
        if ref_positions.is_empty() && ptr_mask == 0 {
            continue;
        }
        groups
            .entry((arity, ref_positions))
            .or_default()
            .insert(ptr_mask);
    }
    for ((arity, ref_positions), ptr_masks) in groups {
        for ptr_mask in close_ptr_masks(ptr_masks) {
            let mut params = Vec::with_capacity(arity);
            let mut tparams = Vec::with_capacity(ref_positions.len());
            for i in 0..arity {
                if ref_positions.contains(&i) {
                    let tp = format!("TRef{}", tparams.len());
                    params.push(format!("ref {tp} a{i}"));
                    tparams.push(tp);
                } else if (ptr_mask >> i) & 1 == 1 {
                    params.push(format!("Cell a{i}"));
                } else {
                    params.push(format!("object a{i}"));
                }
            }
            let generics = (!tparams.is_empty()).then(|| tparams.join(", "));
            push_unique(
                overloads,
                stub_line(result, name, generics.as_deref(), &params.join(", ")),
            );
        }
    }
}

/// Appends same-arity overloads for DB-typed natives that receive a pointer at a non-pointer parameter slot,
/// preserving the DB parameter types at non-pointer slots so existing typed calls never become `CS0121` ambiguous.
fn push_same_arity_ptr_overloads(
    overloads: &mut Vec<String>,
    name: &str,
    result: &str,
    typed: &[TypedParam],
    shapes: &[&Vec<ArgShape>],
) {
    let arity = typed.len();
    if arity > 128 {
        return;
    }
    let mut groups: BTreeMap<Vec<usize>, BTreeSet<u128>> = BTreeMap::new();
    for shape in shapes {
        let mut ref_positions = Vec::new();
        let mut extra_ptr_mask = 0u128;
        for (i, kind) in shape.iter().enumerate() {
            match kind {
                ArgShape::Ref => ref_positions.push(i),
                ArgShape::Ptr if !typed[i].accepts_ptr => extra_ptr_mask |= 1u128 << i,
                ArgShape::Ptr | ArgShape::Value => {}
            }
        }
        if extra_ptr_mask != 0 {
            groups
                .entry(ref_positions)
                .or_default()
                .insert(extra_ptr_mask);
        }
    }
    for (ref_positions, ptr_masks) in groups {
        for ptr_mask in close_ptr_masks(ptr_masks) {
            let mut params = Vec::with_capacity(arity);
            let mut tparams = Vec::with_capacity(ref_positions.len());
            for (i, tp) in typed.iter().enumerate() {
                if ref_positions.contains(&i) {
                    let tp_name = format!("TRef{}", tparams.len());
                    params.push(format!("ref {tp_name} {}", tp.name));
                    tparams.push(tp_name);
                } else if (ptr_mask >> i) & 1 == 1 {
                    params.push(format!("Cell {}", tp.name));
                } else if let Some(rp) = &tp.pointer {
                    params.push(rp.void_ptr.clone());
                } else {
                    params.push(tp.declared.clone());
                }
            }
            let generics = (!tparams.is_empty()).then(|| tparams.join(", "));
            push_unique(
                overloads,
                stub_line(result, name, generics.as_deref(), &params.join(", ")),
            );
        }
    }
}

/// A stub of each native the natives list of `names` names, in a class of its namespace; `Natives` holds those of none and those `used` calls by hash, and a source calls them bare.
fn natives(out: &mut String, names: &Names, used: &Used) {
    let own = |ty: &str| used.declared.contains(ty);
    let mut spaces: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    if let Some(db) = &names.natives {
        for hash in db.hashes() {
            let Some(native) = db.name(hash) else {
                continue;
            };
            let space = native
                .namespace
                .clone()
                .unwrap_or_else(|| "Natives".to_owned());
            // ⚠ C# names no member as its class.
            if native.name == space {
                continue;
            }
            let signature = names.native_signature(hash);
            let scanned = if used.named_calls.is_empty() {
                None
            } else {
                used.named_calls.get(&(space.clone(), native.name.clone()))
            };
            let lines = native_overloads(&native.name, signature, scanned, &own);
            spaces
                .entry(space)
                .or_default()
                .entry(native.name.clone())
                .or_insert(lines);
        }
    }
    let bare = spaces.entry("Natives".to_owned()).or_default();
    for name in &used.hashed {
        let signature = name
            .strip_prefix("_0x")
            .and_then(|hex| u64::from_str_radix(hex, 16).ok())
            .and_then(|hash| names.native_signature(hash));
        let scanned = used.hashed_calls.get(name);
        let lines = native_overloads(name, signature, scanned, &own);
        if scanned.is_some() {
            bare.insert(name.clone(), lines);
        } else {
            bare.entry(name.clone()).or_insert(lines);
        }
    }
    for (space, stubs) in spaces {
        let _ = writeln!(out, "public static unsafe class {space}\n{{");
        for line in stubs.values() {
            let _ = writeln!(out, "{line}");
        }
        out.push_str("}\n\n");
    }
}

#[cfg(test)]
mod tests;

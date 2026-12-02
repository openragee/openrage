//! The prelude an export writes beside its sources, so that the whole folder compiles as one C#
//! project: the words of the conventions (`Cell`, `CellsN`, `BytesN`, `Handle`), the helpers a
//! source calls for what C# has no operator for, every native of the natives list with the
//! signature the list states, and the project file.

// ⚠ A stub states a shape and does nothing: the prelude is for a compiler to bind the sources
// against, and a source that does not bind says where the decompile is not yet C#.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use super::super::ir::Kind;
use super::super::names::{Names, NativeType};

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
    /// The types the sources declare, which the prelude leaves to them: a list may name one `Vector3`.
    declared: BTreeSet<String>,
}

impl Used {
    /// Takes in what `text`, one source, names.
    pub fn read(&mut self, text: &str) {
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
            } else if let Some(n) = number("replication_barrier_") {
                let args = arguments(&text[end..]);
                let most = self.barriers.entry(n).or_default();
                *most = (*most).max(args);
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
        self.declared.extend(other.declared.iter().cloned());
        for (n, args) in &other.barriers {
            let most = self.barriers.entry(*n).or_default();
            *most = (*most).max(*args);
        }
    }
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
    for op in ["<<", ">>", ">>>"] {
        let _ = writeln!(
            out,
            "    public static {ty} operator {op}({ty} a, int b) => default;"
        );
    }
    for op in ["==", "!=", "<", ">", "<=", ">="] {
        let _ = writeln!(
            out,
            "    public static bool operator {op}({ty} a, {ty} b) => default;"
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
         public static implicit operator {ty}(Cell v) => default;\n    \
         public Cell this[Cell i] {{ get => default; set {{ }} }}\n    \
         public override bool Equals(object o) => default;\n    \
         public override int GetHashCode() => default;\n"
    )
}

/// The engine's handles a natives list types a value of two cells as, and the one that holds any of the world's kinds.
const HANDLES: [&str; 7] = [
    "Ped", "Vehicle", "Object", "Pickup", "PersChar", "PropSet", "Entity",
];

/// The helpers a source calls by name, each with the signature its uses take; one of a numbered family is written for each number the sources use.
const HELPERS: &str = r#"    public static float as_f32(Cell v) => default;
    public static double as_f64(Cell v) => default;
    public static int as_i32(Cell v) => default;
    public static uint as_u32(Cell v) => default;
    public static long as_i64(Cell v) => default;
    public static float float_bits(Cell v) => default;
    public static long i32_to_i64(int v) => default;
    public static float i32_to_f32(int v) => default;
    public static double i32_to_f64(int v) => default;
    public static int f32_to_i32(float v) => default;
    public static double f32_to_f64(float v) => default;
    public static float f64_to_f32(double v) => default;
    public static int f64_to_i32(double v) => default;
    public static ulong u32_to_u64(uint v) => default;
    public static float u32_to_f32(uint v) => default;
    public static float i64_to_f32(long v) => default;
    public static int max_i32(int a, int b) => default;
    public static int min_i32(int a, int b) => default;
    public static int clamp_i32(int v, int low, int high) => default;
    public static int abs_i32(int v) => default;
    public static long max_i64(long a, long b) => default;
    public static long min_i64(long a, long b) => default;
    public static uint max_u32(uint a, uint b) => default;
    public static uint min_u32(uint a, uint b) => default;
    public static float max_f32(float a, float b) => default;
    public static float min_f32(float a, float b) => default;
    public static float clamp_f32(float v, float low, float high) => default;
    public static float abs_f32(float v) => default;
    public static float sign_f32(float v) => default;
    public static float lerp_f32(float a, float b, float t) => default;
    public static float round_half_up_f32(float v) => default;
    public static int integer_power_rounded(int a, int b) => default;
    public static float sqrtf(float v) => default;
    public static float sinf(float v) => default;
    public static float cosf(float v) => default;
    public static float tanf(float v) => default;
    public static float asinf(float v) => default;
    public static float acosf(float v) => default;
    public static float atanf(float v) => default;
    public static float atan2f(float y, float x) => default;
    public static float floorf(float v) => default;
    public static float ceilf(float v) => default;
    public static float powf(float a, float b) => default;
    public static Vector3 packed_vector_add(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_subtract(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_multiply(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_divide(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_min(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_max(Vector3 a, Vector3 b) => default;
    public static Vector3 packed_vector_clamp(Vector3 v, Vector3 low, Vector3 high) => default;
    public static Vector3 packed_vector_lerp(Vector3 a, Vector3 b, Vector3 t) => default;
    public static Vector3 packed_vector_fma(Vector3 a, Vector3 b, Vector3 c) => default;
    public static Vector3 packed_vector_scale(float by, Vector3 v) => default;
    public static Vector3 packed_vector_splat(float v) => default;
    public static Vector3 packed_vector_normalize3(Vector3 v) => default;
    public static Vector3 packed_vector_normalize4(Vector3 v) => default;
    public static Vector3 packed_vector_from_xyz(float x, float y, float z) => default;
    public static float packed_vector_dot3(Vector3 a, Vector3 b) => default;
    public static float packed_vector_dot4(Vector3 a, Vector3 b) => default;
    public static void zero_bytes(void* at, int count) { }
    public static void store_bytes(void* at, int offset, int count, object value) { }
    public static void store_bytes(object at, int offset, int count, object value) { }
    public static Cell load_bytes(void* at, int offset, int count) => default;
    public static Cell load_bytes(object at, int offset, int count) => default;
    public static Cell extract_bytes(object value, int offset, int count) => default;
    public static void store_f32_slots(void* at, int offset, object value) { }
    public static void store_f32_slots(object at, int offset, object value) { }
    public static void initialize_from_constant(object array, int constant) { }
    public static void* stack_alloc_zeroed(int count, int align) => default;
    public static void* stack_address(int offset) => default;
    public static void* byte_offset(void* at, long by) => default;
    public static void* byte_offset(object at, long by) => default;
    public static object weak_reference(object target) => default;
    public static Cell box<T>(params object[] cells) => default;
    public static Cell box_at<T>(void* at) => default;
    public static Cell box_at<T>(object at) => default;
    public static uint Hash(string text) => default;
    public static Cell BuiltinGlobal(int index) => default;
"#;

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
        Kind::Handle if HANDLES.contains(&ty.ty.as_str()) => ty.ty.clone(),
        Kind::Handle => "Handle".to_owned(),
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
    // ⚠ A cell of no proved kind may hold an address: it is made of and turned into a pointer too.
    let _ = write!(
        out,
        "public unsafe struct Cell\n{{\n{}    public static implicit operator Cell(void* v) => default;\n    \
         public static implicit operator void*(Cell v) => default;\n}}\n\n",
        numeric("Cell")
    );
    for n in &used.cells {
        let _ = write!(
            out,
            "public struct Cells{n}\n{{\n{}}}\n\n",
            whole(&format!("Cells{n}"))
        );
    }
    for n in &used.bytes {
        let ty = format!("Bytes{n}");
        let _ = write!(
            out,
            "public struct {ty}\n{{\n{}    public static implicit operator Cell({ty} v) => default;\n    \
             public static implicit operator {ty}(Cell v) => default;\n}}\n\n",
            numeric(&ty)
        );
    }
    let own = |ty: &str| used.declared.contains(ty);
    if !own("Handle") {
        let _ = write!(out, "public struct Handle\n{{\n{}", whole("Handle"));
        for handle in HANDLES.iter().filter(|handle| !own(handle)) {
            let _ = writeln!(
                out,
                "    public static implicit operator Handle({handle} v) => default;"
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
        // ⚠ A handle and two cells convert both ways: a comparison of the two says its own operator.
        for other in ["Cells2", "Handle"] {
            for op in ["==", "!="] {
                let _ = writeln!(
                    out,
                    "    public static bool operator {op}({handle} a, {other} b) => default;"
                );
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
        if handle != "Entity" && !own("Entity") {
            let _ = writeln!(
                out,
                "    public static implicit operator Entity({handle} v) => default;"
            );
        }
        out.push_str("}\n\n");
    }
    // ⚠ A list may name a script's own type `Vector3` too, which its source declares with
    // fields of no proved kind and no constructor: the vector a native takes is this one.
    out.push_str({
        "public struct Vector3\n{\n    public float X, Y, Z;\n    \
         public Vector3(float x, float y, float z) { X = x; Y = y; Z = z; }\n    \
         public static implicit operator Vector3(Cells2 v) => default;\n    \
         public static implicit operator Cells2(Vector3 v) => default;\n}\n\n"
    });
    if !used.cells.contains(&2) {
        let _ = write!(out, "public struct Cells2\n{{\n{}}}\n\n", whole("Cells2"));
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
    }
    out.push_str("}\n\n");
    natives(&mut out, names, used);
    out
}

/// A stub of each native the natives list of `names` names, in a class of its namespace; `Natives` holds those of none and those `used` calls by hash, and a source calls them bare.
fn natives(out: &mut String, names: &Names, used: &Used) {
    let mut spaces: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let stub = |result: &str, name: &str, params: &str| match result {
        "void" => format!("    public static void {name}({params}) {{ }}"),
        result => format!("    public static {result} {name}({params}) => default;"),
    };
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
            let result = (signature.and_then(|signature| signature.result.as_ref()))
                .map_or_else(|| "Cell".to_owned(), |ty| native_type(ty, false));
            let lines = match signature.and_then(|signature| signature.params.as_ref()) {
                // ⚠ The source hands a stated pointer as `ref x` where x holds what it reaches,
                // and as the address `&x` where it does not: each such parameter is declared
                // both ways, up to three of them.
                Some(params) => {
                    let typed: Vec<(String, Option<String>)> = params
                        .iter()
                        .enumerate()
                        .map(|(n, p)| {
                            // ⚠ A list may give a name C# does not take (`1`): it is then the parameter's place.
                            let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
                            let named = p.name.bytes().all(plain)
                                && p.name.bytes().next().is_some_and(|b| !b.is_ascii_digit());
                            let name = match named {
                                false => format!("p{n}"),
                                true => super::ident(&p.name),
                            };
                            let ty = native_type(&p.ty, true);
                            let pointer = ty
                                .strip_prefix("ref ")
                                .map(|under| format!("{under}* {name}"));
                            (format!("{ty} {name}"), pointer)
                        })
                        .collect();
                    let refs = typed
                        .iter()
                        .filter(|(_, pointer)| pointer.is_some())
                        .count();
                    let forms = if refs <= 3 { 1usize << refs } else { 1 };
                    (0..forms)
                        .map(|form| {
                            let mut k = 0;
                            let written: Vec<&str> = typed
                                .iter()
                                .map(|(declared, pointer)| match pointer {
                                    Some(pointer) => {
                                        let bit = form >> k & 1;
                                        k += 1;
                                        if bit == 1 {
                                            pointer.as_str()
                                        } else {
                                            declared.as_str()
                                        }
                                    }
                                    None => declared.as_str(),
                                })
                                .collect();
                            stub(&result, &native.name, &written.join(", "))
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                }
                None => stub(&result, &native.name, "params object[] args"),
            };
            spaces
                .entry(space)
                .or_default()
                .entry(native.name.clone())
                .or_insert(lines);
        }
    }
    let bare = spaces.entry("Natives".to_owned()).or_default();
    for name in &used.hashed {
        bare.entry(name.clone())
            .or_insert_with(|| stub("Cell", name, "params object[] args"));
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
#[path = "print_prelude_tests.rs"]
mod tests;

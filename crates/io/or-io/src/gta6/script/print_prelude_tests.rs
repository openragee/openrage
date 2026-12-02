use super::*;
use crate::gta5::script::natives::{NativeDb, NativeName, NativeParam};

fn param(ty: &str, name: &str) -> NativeParam {
    NativeParam {
        ty: ty.to_owned(),
        name: name.to_owned(),
    }
}

fn native(
    namespace: Option<&str>,
    name: &str,
    params: Vec<NativeParam>,
    returns: Option<&str>,
) -> NativeName {
    NativeName {
        namespace: namespace.map(str::to_owned),
        name: name.to_owned(),
        params,
        returns: returns.map(str::to_owned),
    }
}

#[test]
fn the_prelude_declares_the_words_the_helpers_and_each_native_as_its_list_states_it() {
    let stated = native(
        Some("DEMO"),
        "IS_THING_DONE",
        vec![param("Ped", "ped"), param("int", "flags")],
        Some("BOOL"),
    );
    let pointed = native(
        Some("DEMO"),
        "GET_TWO",
        vec![param("int*", "a"), param("float*", "b")],
        Some("void"),
    );
    let hashed = native(
        Some("DEMO"),
        "MAKE",
        vec![param("Hash", "model")],
        Some("Vehicle"),
    );
    let bare = native(None, "LOOSE_ONE", Vec::new(), None);
    // A list's names that are no C# names: led by a digit, or holding a sign.
    let numbered = native(
        Some("DEMO"),
        "IN_AREA",
        vec![param("int", "1"), param("int", "a-b"), param("int", "c")],
        Some("void"),
    );
    let names = Names {
        natives: Some(NativeDb::from_names(
            "a test's",
            [
                (0xA1, stated),
                (0xA2, pointed),
                (0xA3, hashed),
                (0xA4, bare),
                (0xA5, numbered),
            ],
        )),
        ..Names::default()
    };
    let mut used = Used::default();
    used.read("Cells3 x = default; Bytes4 y; bytes_equal_12(&a, &b); replication_barrier_461(1, 2, f(3, 4)); _0x00000000000000BB(1);");
    let mut more = Used::default();
    more.read("Cells2 z; cast_mode_2<T>(v); replication_barrier_461(1);");
    used.add(&more);
    let text = prelude(&names, &used);
    for line in [
        "global using static ScriptHelpers;",
        "public unsafe struct Cell",
        "public struct Cells3",
        "public struct Cells2",
        "public struct Bytes4",
        "    public static implicit operator Entity(Ped v) => default;",
        "    public static bool bytes_equal_12(void* a, void* b) => default;",
        // A value of several cells is boxed from each of them.
        "    public static Cell box<T>(params object[] cells) => default;",
        "    public static T cast_mode_2<T>(object value) => default;",
        // The most arguments a call hands it, its own: the inner call's are not.
        "    public static void replication_barrier_461(int a0, int a1, int a2) { }",
        "public static unsafe class DEMO",
        "    public static bool IS_THING_DONE(Ped ped, int flags) => default;",
        // A stated pointer is declared both ways: `ref x` and `&x`.
        "    public static void GET_TWO(ref int a, ref float b) { }",
        "    public static void GET_TWO(int* a, ref float b) { }",
        "    public static void GET_TWO(ref int a, float* b) { }",
        "    public static void GET_TWO(int* a, float* b) { }",
        // A hash is the number it is: the helper `Hash("x")` holds the name.
        "    public static Vehicle MAKE(uint model) => default;",
        "    public static void IN_AREA(int p0, int p1, int c) { }",
        "public static unsafe class Natives",
        "    public static Cell LOOSE_ONE(params object[] args) => default;",
        "    public static Cell _0x00000000000000BB(params object[] args) => default;",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "no line `{line}` in:\n{text}"
        );
    }
    // Nothing a source does not name: no `Cells7`.
    assert!(!text.contains("Cells7"), "{text}");
}

#[test]
fn a_type_a_source_declares_is_left_to_it_but_the_vector_a_native_takes() {
    let names = Names::default();
    let mut used = Used::default();
    used.read("unsafe struct Vector3 : IEquatable\n{\n    float X;\n}\nstruct Handle\n{\n}\n");
    let text = prelude(&names, &used);
    assert!(text.contains("public struct Vector3"), "{text}");
    assert!(!text.contains("public struct Handle"), "{text}");
    assert!(prelude(&names, &Used::default()).contains("public struct Handle"));
}

#[test]
fn mixed_operators_enumerators_pointers_and_tuples_bind_cleanly() {
    let many_refs = native(
        Some("DEMO"),
        "GET_FOUR",
        vec![
            param("int*", "a"),
            param("int*", "b"),
            param("float*", "c"),
            param("float*", "d"),
        ],
        Some("void"),
    );
    let two_refs = native(
        Some("DEMO"),
        "GET_TWO",
        vec![param("int*", "a"), param("float*", "b")],
        Some("void"),
    );
    let plain = native(
        Some("DEMO"),
        "IS_THING_DONE",
        vec![param("Ped", "ped"), param("int", "flags")],
        Some("BOOL"),
    );
    let names = Names {
        natives: Some(NativeDb::from_names(
            "a test's",
            [(0xB1, many_refs), (0xB2, two_refs), (0xB3, plain)],
        )),
        ..Names::default()
    };
    let mut used = Used::default();
    used.read(
        "Cells1 c1; Cells3 c3; Cells8 c8; Cells9 c9; Bytes4 b4; cast_mode_5<T>(v); replication_barrier_99(1);",
    );
    let text = prelude(&names, &used);
    for line in [
        // Mixed operators on Cell and BytesN, shifts, and pointer equality without object ambiguity.
        "    public static Cell operator +(Cell a, int b) => default;",
        "    public static Cell operator +(float a, Cell b) => default;",
        "    public static Cell operator &(Cell a, bool b) => default;",
        "    public static Cell operator <<(Cell a, uint b) => default;",
        "    public static Cell operator <<(Cell a, Cell b) => default;",
        "    public static bool operator ==(Cell a, void* b) => default;",
        "    public static bool operator !=(void* a, Cell b) => default;",
        "    public static Cell operator +(Bytes4 a, Cell b) => default;",
        "    public static bool operator ==(Cell a, Bytes4 b) => default;",
        "    public static bool operator ==(Ped a, Entity b) => default;",
        "    public static bool operator !=(Entity a, Ped b) => default;",
        // Enumerators for foreach on Cell and object.
        "public struct AnyEnumerator",
        "    public AnyEnumerator GetEnumerator() => default;",
        "    public static AnyEnumerator GetEnumerator(this object self) => default;",
        // Pointer helpers return Cell* so dereferencing and pointer arithmetic bind.
        "    public static Cell* stack_alloc_zeroed(int count, int align) => default;",
        "    public static Cell* stack_address(int offset) => default;",
        "    public static Cell* byte_offset(void* at, Cell by) => default;",
        "    public static Cell* byte_offset(object at, Cell by) => default;",
        // Helpers: Cell return for Hash, Cell numeric params, void* overloads, and missing helpers.
        "    public static Cell Hash(string text) => default;",
        "    public static float i32_to_f32(Cell v) => default;",
        "    public static float sqrtf(Cell v) => default;",
        "    public static ulong as_u64(Cell v) => default;",
        "    public static double double_bits(Cell v) => default;",
        "    public static long f64_to_i64(Cell v) => default;",
        "    public static double u32_to_f64(Cell v) => default;",
        "    public static long f32_to_i64(Cell v) => default;",
        "    public static float u64_to_f32(Cell v) => default;",
        "    public static double i64_to_f64(Cell v) => default;",
        "    public static double u64_to_f64(Cell v) => default;",
        "    public static Cell BuiltinFunction(int ty, int method) => default;",
        "    public static Cell VirtualFunction(object receiver, object type, int slot) => default;",
        "    public static Cell VirtualFunction(object receiver, int slot) => default;",
        "    public static void store_bytes(void* at, int offset, int count, void* value) { }",
        "    public static void store_f32_slots(object at, int offset, void* value) { }",
        "    public static Cell extract_bytes(void* value, int offset, int count) => default;",
        "    public static void initialize_from_constant(void* array, int constant) { }",
        "    public static object weak_reference(void* target) => default;",
        "    public static Cell box<T>(void* cell) => default;",
        "    public static T cast_mode_5<T>(void* value) => default;",
        "    public static void replication_barrier_99(params object[] args) { }",
        // Vector3 operators and tuple conversions.
        "    public static implicit operator Vector3(Cell v) => default;",
        "    public static implicit operator Vector3((Cell, Cell, Cell) v) => default;",
        "    public static implicit operator Vector3((float, float, float) v) => default;",
        "    public static Vector3 operator +(Vector3 a, Vector3 b) => default;",
        "    public static Vector3 operator *(Vector3 a, float b) => default;",
        "    public static Vector3 operator *(Vector3 a, Cell b) => default;",
        "    public static Vector3 operator -(Vector3 a) => default;",
        "    public static implicit operator Handle((Cell, Cell) v) => default;",
        "    public static implicit operator Ped((Cell, Cell) v) => default;",
        "    public static implicit operator Cells2((Cell, Cell) v) => default;",
        "    public static implicit operator Cells3((Cell, Cell, Cell) v) => default;",
        "    public static implicit operator Cells8((Cell, Cell, Cell, Cell, Cell, Cell, Cell, Cell) v) => default;",
        // Native void* pointer overloads and params object[] fallback.
        "    public static bool IS_THING_DONE(params object[] args) => default;",
        "    public static void GET_TWO(void* a, ref float b) { }",
        "    public static void GET_TWO(ref int a, void* b) { }",
        "    public static void GET_TWO(void* a, void* b) { }",
        "    public static void GET_TWO(params object[] args) { }",
        "    public static void GET_FOUR(void* a, void* b, void* c, void* d) { }",
        "    public static void GET_FOUR(params object[] args) { }",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "no line `{line}` in:\n{text}"
        );
    }
    // No bitwise operators on floats, no Cell == object ambiguity, and no tuple on Cells1/Cells9.
    assert!(!text.contains("operator &(Cell a, float b)"), "{text}");
    assert!(!text.contains("operator |(Cell a, double b)"), "{text}");
    assert!(!text.contains("operator ==(Cell a, object b)"), "{text}");
    assert!(!text.contains("operator Cells1((Cell)"), "{text}");
    assert!(!text.contains("operator Cells9(("), "{text}");
}

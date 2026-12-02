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

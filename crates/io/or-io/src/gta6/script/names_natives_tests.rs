use super::*;
use crate::gta5::script::natives::NativeParam;

fn native(params: &[(&str, &str)], returns: Option<&str>) -> NativeName {
    NativeName {
        namespace: Some("DEMO".to_owned()),
        name: "DEMO_THING".to_owned(),
        params: (params.iter())
            .map(|(ty, name)| NativeParam {
                ty: (*ty).to_owned(),
                name: (*name).to_owned(),
            })
            .collect(),
        returns: returns.map(str::to_owned),
    }
}

#[test]
fn a_handle_of_the_world_takes_two_cells_and_a_player_one_as_an_int() {
    let listed = native(
        &[
            ("Ped", "ped"),
            ("Player", "player"),
            ("Vector3", "coords"),
            ("int*", "out"),
        ],
        Some("BOOL"),
    );
    let signature = NativeSignature::of(&listed).expect("a list that types the native");
    let params = signature.params.as_ref().expect("its parameters");
    let kinds: Vec<(&Kind, u32)> = params.iter().map(|p| (&p.ty.kind, p.ty.cells)).collect();
    assert_eq!(
        kinds,
        [
            (&Kind::Handle, 2),
            (&Kind::I32, 1),
            (&Kind::Vector, 2),
            (&Kind::Pointer, 1)
        ]
    );
    assert_eq!(
        params[3].ty.pointee,
        Some(Kind::I32),
        "an int* points at an int"
    );
    assert_eq!(params[0].ty.handle(), Some("Ped"));
    assert_eq!(params[1].ty.handle(), Some("Player"));
    assert_eq!(params[2].ty.handle(), None, "a vector is no handle");
    assert_eq!(params[0].name, "ped");
    assert_eq!(signature.param_cells(), Some(6));
    let result = signature.result.as_ref().expect("its result");
    assert_eq!((&result.kind, result.cells), (&Kind::Bool, 1));
}

#[test]
fn a_list_that_states_no_type_states_no_signature() {
    assert_eq!(NativeSignature::of(&native(&[], None)), None);
    let void = NativeSignature::of(&native(&[], Some("void"))).expect("a stated result");
    assert_eq!(void.params, None, "no parameter stated");
    assert_eq!(void.result.map(|r| r.cells), Some(0));
    let any = NativeType::of("Any*");
    assert_eq!((any.kind, any.pointee), (Kind::Pointer, None));
    assert_eq!(
        NativeType::of("const char*").kind,
        Kind::String,
        "a string is no pointer"
    );
}

#[test]
fn a_signature_is_read_from_the_list_the_names_hold_and_no_other() {
    let list = NativeDb::from_names("first", [(0xA1, native(&[("float", "x")], Some("Hash")))]);
    let names = Names {
        natives: Some(list),
        ..Names::default()
    };
    let read = names.native_signature(0xA1).expect("the list types it");
    assert_eq!(read.result.as_ref().map(|r| &r.kind), Some(&Kind::Hash));
    assert_eq!(
        names.native_signature(0xB2),
        None,
        "a hash the list does not name"
    );
    let mut later = names.clone();
    later.natives = Some(NativeDb::from_names("second", [(0xA1, native(&[], None))]));
    assert_eq!(
        later.native_signature(0xA1),
        None,
        "a list put in place of the one read states nothing"
    );
}

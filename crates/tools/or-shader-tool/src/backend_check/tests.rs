use super::*;

/// The SPIR-V naga writes for `source`, standing in for a legalized module.
fn spirv_of(source: &str) -> Vec<u8> {
    let module = naga::front::wgsl::parse_str(source).expect("the WGSL parses");
    let info = Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .expect("it validates");
    naga::back::spv::write_vec(&module, &info, &naga::back::spv::Options::default(), None)
        .expect("naga writes it")
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect()
}

const PLAIN: &str =
    "@fragment fn main() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.5, 0.0, 1.0); }";

/// A vertex stage that reads the first instance of the draw, as a Vulkan shader may and a Direct3D one has no register for.
fn first_instance_vertex() -> Vec<u8> {
    let mut module = naga::front::wgsl::parse_str(
        "@vertex fn main(@builtin(instance_index) first: u32) -> @builtin(position) vec4<f32> {
            return vec4<f32>(f32(first));
        }",
    )
    .expect("the WGSL parses");
    module.entry_points[0].function.arguments[0].binding =
        Some(naga::Binding::BuiltIn(naga::BuiltIn::BaseInstance));
    let info = Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .expect("it validates");
    naga::back::spv::write_vec(&module, &info, &naga::back::spv::Options::default(), None)
        .expect("naga writes it")
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect()
}

#[test]
fn a_first_instance_is_written_for_direct3d_once_the_legalizer_has_zeroed_it_and_not_before() {
    let raw = first_instance_vertex();
    assert_eq!(
        check_module(&raw)[&Backend::Hlsl51],
        Err("builtin BaseInstance".to_string()),
        "the writer has no register for it"
    );
    let (legal, _) = crate::legalize::legalize(&raw).expect("the legalizer takes it");
    let results = check_module(&legal);
    for backend in Backend::ALL {
        assert_eq!(results[&backend], Ok(()), "{backend:?}");
    }
}

/// The reference validator when the machine has one.
fn reference_validator() -> Option<std::path::PathBuf> {
    std::env::var_os("OPENRAGE_SPIRV_VAL")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .map(|d| d.join("spirv-val"))
                .find(|p| p.is_file())
        })
}

#[test]
#[ignore = "needs SPIRV-Tools' spirv-val on PATH or in OPENRAGE_SPIRV_VAL: cargo test -- --ignored"]
fn the_reference_validator_accepts_what_naga_writes_for_a_plain_module_and_refuses_a_broken_one() {
    let tool = reference_validator().expect("spirv-val is on PATH or in OPENRAGE_SPIRV_VAL");
    let words: Vec<u32> = spirv_of(PLAIN)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let validator = SpirvVal::new(tool);
    assert_eq!(validate_vulkan(&validator, &words), Ok(()));
    // The id bound, the fifth word of the header, below an id the module uses
    let mut broken = words;
    broken[3] = 2;
    assert!(validate_vulkan(&validator, &broken).is_err());
}

use super::*;

fn key<'a>(hlsl: &'a str, arguments: &'a [String], compiler: &'a str, adapter: &'a str) -> Key<'a> {
    Key {
        hlsl,
        arguments,
        compiler,
        adapter,
    }
}

#[test]
fn a_kept_stage_is_keyed_by_its_source_arguments_compiler_and_adapter() {
    let plain = arguments("main", "vs_6_6", false);
    let half = arguments("main", "vs_6_6", true);
    let other_profile = arguments("main", "vs_6_5", false);
    let first = key("float4 a;", &plain, "dxc 1.8", "a card 1.0").digest();
    assert_eq!(
        first,
        key("float4 a;", &plain, "dxc 1.8", "a card 1.0").digest()
    );
    let changed = [
        key("float4 b;", &plain, "dxc 1.8", "a card 1.0").digest(),
        key("float4 a;", &half, "dxc 1.8", "a card 1.0").digest(),
        key("float4 a;", &other_profile, "dxc 1.8", "a card 1.0").digest(),
        key("float4 a;", &plain, "dxc 1.7", "a card 1.0").digest(),
        key("float4 a;", &plain, "dxc 1.8", "a card 1.1").digest(),
    ];
    for (at, other) in changed.iter().enumerate() {
        assert_ne!(
            *other, first,
            "the part changed at {at} leaves the key as it was"
        );
    }
    // A part's bytes moved into its neighbour make another key.
    assert_ne!(digest(&["ab", "c"]), digest(&["a", "bc"]));
}

#[test]
fn a_kept_stage_reads_back_whole_and_a_cut_changed_or_foreign_file_is_refused() {
    let dxil = b"DXBC and the rest of a stage".to_vec();
    let mine = digest(&["mine"]);
    let file = encode(&dxil, &mine);
    assert_eq!(decode(&file, &mine), Some(dxil.as_slice()));
    // Cut short, at any length.
    for cut in [0, 4, MAGIC.len(), MAGIC.len() + DIGEST, file.len() - 1] {
        assert_eq!(decode(&file[..cut], &mine), None, "cut at {cut}");
    }
    // Another key's stage, a byte changed, and a file of another form.
    assert_eq!(decode(&file, &digest(&["theirs"])), None);
    let mut changed = file.clone();
    *changed.last_mut().expect("the file holds the stage") ^= 1;
    assert_eq!(decode(&changed, &mine), None);
    let mut other_form = file.clone();
    other_form[MAGIC.len() - 1] ^= 1;
    assert_eq!(decode(&other_form, &mine), None);
    // A file holding no stage at all.
    assert_eq!(decode(&encode(&[], &mine), &mine), None);
}

#[test]
fn a_pass_refused_with_a_stage_handed_deletes_it_and_is_built_again_and_one_built_keeps_it() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let file = folder.path().join("a.dxil");
    std::fs::write(&file, b"a stage").expect("the stage is written");
    let hand = || HANDED.with(|handed| handed.borrow_mut().push(file.clone()));
    // A pass that was built forgets what it was handed and keeps the file.
    hand();
    assert!(!forget_handed(false));
    assert!(file.is_file());
    // Nothing was handed for a pass refused after that: it is not built again.
    assert!(!forget_handed(true));
    hand();
    assert!(forget_handed(true));
    assert!(!file.exists());
    // The pass is built again with no stage of this module, and the next one with them.
    let again: Result<(), ()> = without(|| {
        assert!(OFF.with(Cell::get));
        Err(())
    });
    assert_eq!(again, Err(()));
    assert!(!OFF.with(Cell::get));
}

fn parsed(source: &str) -> naga::Module {
    naga::front::wgsl::parse_str(source).expect("the test's stage parses")
}

#[test]
fn a_function_of_a_choice_between_bare_floats_compiles_for_direct3d_12() {
    // A layer chosen among constants and rounded, as a translated stage samples an array by.
    let vertex = parsed(
        "@vertex fn shade_vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
            return vec4<f32>(f32(i));
        }",
    );
    let mut fragment = parsed(
        "@fragment fn shade_pixel(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
            let layer = select(select(0.0, 1.0, at.x > 1.0), 2.0, at.y > 1.0);
            return vec4<f32>(round(layer), floor(select(3.0, 4.0, at.z > 0.5)), 0.0, 1.0);
        }",
    );
    typed_literals(&mut fragment);
    let model = hlsl::ShaderModel::V6_0;
    let written = hlsl_of((&vertex, &fragment), ShaderStage::Fragment, model).expect("written");
    let Some(dxc) = dxc::compiler() else {
        or_test_support::skip_device(
            "a_function_of_a_choice_between_bare_floats_compiles_for_direct3d_12",
            "no DXC: set WGPU_DX12_COMPILER=dxc with dxcompiler.dll on PATH",
        );
        return;
    };
    let arguments = arguments(
        &written.entry,
        &profile(ShaderStage::Fragment, model),
        false,
    );
    let compiled = dxc.compile(&written.source, &arguments);
    assert!(compiled.is_ok(), "{compiled:?}\n{}", written.source);
}

#[test]
fn late_keep_in_updates_the_cache_folder_and_refusal_mark() {
    let first = tempfile::tempdir().expect("first scratch folder");
    let second = tempfile::tempdir().expect("second scratch folder");
    let slot = FolderSlot::new();

    // Reading before configuration leaves the slot open to a later `keep_in`.
    assert_eq!(slot.folder(), None);
    assert_eq!(slot.mark(), None);

    slot.set(first.path().to_path_buf());
    assert_eq!(slot.folder().as_deref(), Some(first.path()));
    let first_mark = slot.mark_for(first.path(), "adapter 1.0", "dxc 1.8");
    assert_eq!(first_mark.parent(), Some(first.path()));
    assert_eq!(slot.mark().as_deref(), Some(first_mark.as_path()));

    // Setting the same folder again keeps the cached mark intact.
    slot.set(first.path().to_path_buf());
    assert_eq!(slot.mark().as_deref(), Some(first_mark.as_path()));

    // A later `keep_in` with a new folder takes effect and invalidates the previous mark.
    slot.set(second.path().to_path_buf());
    assert_eq!(slot.folder().as_deref(), Some(second.path()));
    assert_eq!(slot.mark(), None);
    let second_mark = slot.mark_for(second.path(), "adapter 1.0", "dxc 1.8");
    assert_eq!(second_mark.parent(), Some(second.path()));
    assert_ne!(second_mark, first_mark);
    assert_eq!(slot.mark().as_deref(), Some(second_mark.as_path()));
}

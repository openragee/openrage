//! A content whose files are those of a singleplayer DLC pack is installed by an `.oiv` inside the
//! `dlc.rpf` the package adds, with the two documents that make it a pack, and the files of the
//! contents that are not a pack land where they always did.

use or_project::{
    plan_with, Container, Contribution, ManifestEntry, Module, Origin, Output, OutputKind, Plan,
    PlannedFile,
};

fn document(path: &str, text: &str) -> PlannedFile {
    PlannedFile {
        path: path.to_string(),
        origin: Origin::Document(text.to_string()),
    }
}

fn container() -> Container {
    let mut output = Output::of(
        OutputKind::OivPackage,
        "oiv",
        "uniforms",
        &["files", "wardrobe"],
    );
    output
        .extra
        .insert("author".into(), serde_json::json!("Ann"));
    Container {
        modules: vec![
            Module::files("files"),
            Module::clothing("wardrobe", "wardrobe"),
        ],
        outputs: vec![output],
    }
}

fn contributions() -> Vec<Contribution> {
    let mut files = Contribution::of("files");
    files.files = vec![document("readme.txt", "read me")];
    let mut pack = Contribution::of("wardrobe");
    pack.pack = true;
    pack.files = vec![
        document("x64/models/cdimages/u_female.rpf/stem/a.txt", "a"),
        document("x64/models/cdimages/u_female.rpf/stem.txt", "stem"),
        document("common/data/u_shop.meta", "<shop/>"),
    ];
    pack.manifest = vec![ManifestEntry {
        key: "data_file".into(),
        values: vec![
            "SHOP_PED_APPAREL_META_FILE".into(),
            "common/data/u_shop.meta".into(),
        ],
    }];
    vec![files, pack]
}

fn planned() -> Plan {
    plan_with(
        &container(),
        "oiv",
        std::path::Path::new("/projects/uniforms"),
        &contributions(),
    )
    .expect("the output is declared")
}

fn paths(plan: &Plan) -> Vec<&str> {
    plan.files.iter().map(|f| f.path.as_str()).collect()
}

#[test]
fn the_files_of_a_pack_are_installed_inside_the_dlc_rpf_with_the_documents_that_register_them() {
    let plan = planned();
    assert!(plan.is_buildable(), "{:?}", plan.problems);
    let root = "update/x64/dlcpacks/uniforms/dlc.rpf";
    let got = paths(&plan);
    for want in [
        "assembly.xml".to_string(),
        "readme.txt".to_string(),
        format!("{root}/content.xml"),
        format!("{root}/setup2.xml"),
        format!("{root}/common/data/u_shop.meta"),
        format!("{root}/x64/models/cdimages/u_female.rpf/stem/a.txt"),
    ] {
        assert!(got.contains(&want.as_str()), "{want} in {got:?}");
    }

    let content = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("/content.xml"))
        .expect("the pack's content.xml");
    let Origin::Document(text) = &content.origin else {
        panic!("a document")
    };
    assert!(
        text.contains("SHOP_PED_APPAREL_META_FILE") && text.contains("u_shop.meta"),
        "{text}"
    );
    assert!(
        text.contains("RPF_FILE") && text.contains("u_female.rpf"),
        "{text}"
    );
    assert_eq!(plan.dlclist_entry.as_deref(), Some("dlcpacks:/uniforms/"));
    assert!(
        plan.notes.iter().any(|n| n.contains("dlclist.xml")),
        "{:?}",
        plan.notes
    );
}

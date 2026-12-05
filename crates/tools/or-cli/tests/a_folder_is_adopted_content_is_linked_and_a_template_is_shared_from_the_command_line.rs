//! `openrage-cli project` adopts a folder that exists and lists what it could not place, links the
//! folder of a pack of another project, and makes a project from a template another one made.

use std::path::Path;
use std::process::ExitCode;

use or_project::Project;
use or_wardrobe::Wardrobe;

mod support;

fn project(args: &[&str]) -> ExitCode {
    let mut all = vec!["project".to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    support::scratch_config();
    or_cli::run(&all)
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a scratch path is UTF-8")
}

fn write(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

#[test]
fn the_folder_of_a_pack_is_linked_read_and_unlinked_without_a_file_of_the_source_changing() {
    let dir = tempfile::tempdir().unwrap();
    let pack = dir.path().join("brand").join("modules").join("uniforms");
    let mut wardrobe = Wardrobe::new("brand");
    wardrobe.garments.clear();
    write(&pack.join("placeholder.txt"), b"x");
    wardrobe.write(&pack).unwrap();
    write(&dir.path().join("brand").join("brand.openrage-proj"), b"{}");

    let folder = dir.path().join("police");
    write(&folder.join("client.lua"), b"x");
    assert_eq!(
        project(&["create", text(&folder), text(&folder.join("client.lua"))]),
        ExitCode::SUCCESS
    );
    let file = folder.join("police.openrage-proj");
    let source_before = std::fs::read(pack.join("wardrobe.json")).unwrap();
    std::fs::create_dir_all(dir.path().join("empty")).unwrap();

    assert_eq!(
        project(&["link", text(&file), text(&pack), "--id", "brand"]),
        ExitCode::SUCCESS
    );
    assert_eq!(project(&["links", text(&file)]), ExitCode::SUCCESS);
    let loaded = Project::load(&file).unwrap();
    let linked = loaded.container.module("brand").expect("linked");
    assert!(linked.is_link());
    assert_eq!(linked.path(), Some("../brand/modules/uniforms"));
    assert_eq!(loaded.container.outputs[0].take, ["files", "brand"]);

    assert_eq!(project(&["plan", text(&file)]), ExitCode::SUCCESS);
    assert_eq!(
        project(&["link", text(&file), text(&pack)]),
        ExitCode::FAILURE,
        "the same folder twice"
    );
    assert_eq!(
        project(&["link", text(&file), text(&folder)]),
        ExitCode::FAILURE,
        "a project's own folder is no link"
    );
    assert_eq!(
        project(&["link", text(&file), text(&dir.path().join("empty"))]),
        ExitCode::FAILURE,
        "a folder that holds no content this build knows is no link"
    );

    assert_eq!(
        project(&["unlink", text(&file), "brand"]),
        ExitCode::SUCCESS
    );
    assert!(Project::load(&file)
        .unwrap()
        .container
        .module("brand")
        .is_none());
    assert_eq!(
        project(&["unlink", text(&file), "files"]),
        ExitCode::FAILURE
    );
    assert_eq!(
        std::fs::read(pack.join("wardrobe.json")).unwrap(),
        source_before
    );
    assert!(pack.join("placeholder.txt").is_file());
}

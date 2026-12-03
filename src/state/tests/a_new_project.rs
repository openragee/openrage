//! What the New project dialog writes, and what Make this a project does: nothing before Create, exactly the tree shown, and nothing of an adopted folder moved.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use or_project::ModuleKind;

use crate::state::front_door::{NewProject, Template};
use crate::state::project::load_project;

/// Every file and folder under `root`, relative and with `/`, folders ending in `/`.
fn walk(root: &Path) -> BTreeSet<String> {
    fn inside(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).expect("a folder").flatten() {
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .expect("inside the root")
                .to_string_lossy()
                .replace('\\', "/");
            if path.is_dir() {
                out.insert(format!("{relative}/"));
                inside(root, &path, out);
            } else {
                out.insert(relative);
            }
        }
    }
    let mut out = BTreeSet::new();
    inside(root, root, &mut out);
    out
}

fn write(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, body).expect("a file");
}

#[test]
fn adopting_a_folder_moves_nothing_and_adds_only_the_project_file_and_the_git_files_it_had_none_of()
{
    let dir = tempfile::tempdir().expect("a scratch folder");
    let folder = dir.path().join("police_pack");
    write(&folder.join("fxmanifest.lua"), b"fx_version 'cerulean'");
    write(&folder.join("stream/a.ydd"), b"drawable");
    write(&folder.join("client/main.lua"), b"print('hi')");
    write(&folder.join("logo.textures.src/asset.json"), b"{}");
    write(&folder.join("build/old/fxmanifest.lua"), b"old build");
    write(&folder.join("vfs/common/x.dat"), b"shadow");
    write(&folder.join(".git/config"), b"hidden");
    let before = walk(&folder);
    let bytes_before = std::fs::read(folder.join("stream/a.ydd")).expect("a file");

    let mut adopting = NewProject::new(Template::Adopt, folder.clone());
    adopting.pick_place(&folder);
    assert_eq!(adopting.name, "police_pack");
    assert_eq!(adopting.resource, "police_pack");
    assert_eq!(adopting.refusal(), None);
    assert_eq!(walk(&folder), before, "choosing a folder wrote something");
    let tree = adopting.tree();
    assert!(!tree[0].new, "the folder is shown as it is");
    assert_eq!(
        tree.len(),
        4,
        "three new lines: the project file and the two Git files the folder has none of"
    );

    let created = adopting.create().expect("the folder is adopted");

    let after = walk(&folder);
    let added: Vec<&String> = after.difference(&before).collect();
    assert_eq!(
        added,
        [".gitattributes", ".gitignore", "police_pack.openrage-proj"],
        "only the project file and the Git files"
    );
    assert!(before.is_subset(&after), "something was removed or moved");
    assert_eq!(
        std::fs::read(folder.join("stream/a.ydd")).expect("a file"),
        bytes_before
    );

    let loaded = load_project(&created.file).expect("it reads");
    let held: BTreeSet<PathBuf> = loaded
        .project
        .documents
        .iter()
        .map(|d| d.path.clone())
        .collect();
    let expected: BTreeSet<PathBuf> = ["fxmanifest.lua", "stream/a.ydd", "client/main.lua"]
        .iter()
        .map(|p| folder.join(p))
        .collect();
    assert_eq!(
        held, expected,
        "the folder's files, and not its builds, shadow, sources or hidden folders"
    );
    assert_eq!(created.adopted, 3);
    assert!(!created.truncated);
    assert_eq!(loaded.project.container.modules[0].kind, ModuleKind::Files);
    assert_eq!(loaded.project.container.outputs[0].name, "police_pack");
}

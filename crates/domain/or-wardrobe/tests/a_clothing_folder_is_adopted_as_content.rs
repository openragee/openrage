//! Adopting the folder of a resource that exists: its clothing becomes a clothing content, what the
//! engine writes again is not carried twice, and what it could not place is listed and still ships.
//!
//! The pack is laid out from the engine's own layout functions with files that only have names:
//! an import reads names and metadata, and a plan at `Depth::Stat` reads neither a model nor a texture.

use std::path::{Path, PathBuf};

use or_project::adopt::{analyse, Adoption};
use or_wardrobe::adopt::Clothing;
use or_wardrobe::{layout, Component, Ped, Skin, Slot, Wardrobe};

const JBIB: Slot = Slot::Component(Component::Jbib);

fn put(folder: &Path, rel: &str, body: &[u8]) {
    let path = folder.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

/// A resource of the pack `harbor`: two jackets of the male ped, each with a texture, beside the files a resource has.
fn resource(dir: &Path) -> PathBuf {
    let folder = dir.join("harbor_resource");
    let collection = "mp_m_harbor";
    let directory = layout::directory("harbor", Ped::Male, collection, JBIB);
    for position in 0..2 {
        let model = layout::model_name(Ped::Male, collection, JBIB, position, Skin::Universal);
        let texture = layout::texture_name(Ped::Male, collection, JBIB, position, 0, "uni");
        put(&folder, &format!("{directory}/{model}"), b"model");
        put(&folder, &format!("{directory}/{texture}"), b"texture");
    }
    put(
        &folder,
        "fxmanifest.lua",
        b"fx_version 'cerulean'\nclient_script 'client/main.lua'\n",
    );
    put(&folder, "client/main.lua", b"print('hi')");
    put(&folder, "html/index.html", b"<html></html>");
    // Written again by a build, at the path the engine writes it.
    put(
        &folder,
        &layout::shop_path(Ped::Male, collection),
        b"<shop/>",
    );
    // Named so that nothing states the slot, a cloth file, and a metadata file nothing here reads.
    put(&folder, "stream/harbor/odd.ydd", b"odd");
    put(&folder, "stream/harbor/cape.yld", b"cloth");
    put(&folder, "stream/harbor/other.ymt", b"not metadata");
    // Never adopted.
    put(&folder, ".git/config", b"x");
    put(&folder, "build/old/a.ydr", b"x");
    folder
}

fn rel(folder: &Path, files: &[PathBuf]) -> Vec<String> {
    files
        .iter()
        .map(|f| {
            f.strip_prefix(folder)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect()
}

fn unplaced<'a>(adoption: &'a Adoption, path: &str) -> &'a str {
    adoption
        .unplaced
        .iter()
        .find(|u| u.path == path)
        .map(|u| u.why.as_str())
        .unwrap_or_else(|| panic!("{path} is not listed: {:#?}", adoption.unplaced))
}

#[test]
fn a_resource_with_clothing_is_clothing_content_and_files_and_a_list_of_what_could_not_be_placed() {
    let dir = tempfile::tempdir().unwrap();
    let folder = resource(dir.path());
    let adoption = analyse(&folder, &[&Clothing]);

    assert_eq!(adoption.found.len(), 1, "{adoption:#?}");
    let module = &adoption.found[0].module;
    assert_eq!((module.id.as_str(), module.path()), ("clothing", Some(".")));
    assert!(
        adoption.found[0].summary.contains("2 model(s)"),
        "{}",
        adoption.found[0].summary
    );

    // What stays Files: the scripts and the page, and what the pack could not place, which ships as it is.
    assert_eq!(
        rel(&folder, &adoption.files),
        [
            "client/main.lua",
            "html/index.html",
            "stream/harbor/cape.yld",
            "stream/harbor/odd.ydd",
            "stream/harbor/other.ymt",
        ]
    );
    assert!(unplaced(&adoption, "stream/harbor/odd.ydd").contains("name does not state"));
    assert!(unplaced(&adoption, "stream/harbor/cape.yld").contains("ships as it is"));
    assert!(unplaced(&adoption, "stream/harbor/other.ymt").contains("neither variation metadata"));
    assert!(
        unplaced(&adoption, "fxmanifest.lua").contains("writes its own"),
        "the manifest is the build's, and what the old one stated is said to be compared by hand"
    );
    assert!(
        unplaced(&adoption, &layout::shop_path(Ped::Male, "mp_m_harbor"))
            .contains("writes it again")
    );

    // The pack is a file the adoption adds, and nothing else is.
    assert_eq!(adoption.writes.len(), 1);
    assert_eq!(adoption.writes[0].path, folder.join("wardrobe.json"));
    adoption.write().expect("it is added beside the files");
    let wardrobe = Wardrobe::read(&folder).expect("it reads back");
    assert_eq!(wardrobe.pack, "harbor");
    let positions: Vec<Option<u32>> = wardrobe.garments.iter().map(|g| g.position).collect();
    assert_eq!(
        positions,
        [Some(0), Some(1)],
        "pinned at the numbers the names carry"
    );
}

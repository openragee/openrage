//! A deletion planned over the map files of a pack takes an entity with its chain of far models across files, leaves a far model
//! that stands for another entity and lowers its count, and is one list of operations whose inverses put every file back.
//!
//! The pack is three map files built by hand, each the parent map of the next: `city_slod`, `city_lod` and `city`. After every
//! deletion the files are cooked and read as value trees, and judged by `or_world`: the checks of one file, the checks of the group,
//! and every LOD link by the identity of the two entities it joins, which a renumbering that is off by one does not keep.
//!
//! ⚠ The files are the crate's samples, so the clean checkout runs this.

use std::path::{Path, PathBuf};

use or_maps::delete::{self, DeleteReason, Deletion, Note};
use or_maps::import::{add_files, Incoming};
use or_maps::operation::EntityAddress;
use or_maps::sample::{child_map_file, map_file, Entity};
use or_maps::Maps;

fn at(source: &str, index: usize) -> EntityAddress {
    EntityAddress {
        source: source.to_string(),
        index,
    }
}

/// An entity that names the entity `parent` of the parent map as its LOD parent.
fn under<'a>(archetype: &'a str, position: [f32; 3], guid: u32, parent: i32) -> Entity<'a> {
    Entity {
        parent,
        in_parent_map: true,
        ..Entity::at(archetype, position, guid)
    }
}

/// The entities the plan takes out, with why, in the order it says them.
fn goes(planned: &Deletion) -> Vec<(EntityAddress, DeleteReason)> {
    (planned.goes.iter())
        .map(|going| (going.entity.at.clone(), going.why.clone()))
        .collect()
}

/// The LOD link and the count of children of each entity of the source `source`, in order.
fn links_of(folder: &Path, source: &str) -> Vec<(i32, u32)> {
    (0..)
        .map_while(|index| or_maps::edit::read_entity(&folder.join(source), index).ok())
        .map(|entity| (entity.parent_index, entity.num_children))
        .collect()
}

/// A pack of the map files `files`, each a file name and its bytes.
fn pack_of(dir: &Path, files: &[(&str, Vec<u8>)]) -> PathBuf {
    let folder = dir.join("maps");
    let incoming: Vec<Incoming> = (files.iter())
        .map(|(name, bytes)| Incoming {
            name,
            bytes,
            from_game: false,
            virtual_path: None,
        })
        .collect();
    let added = add_files(&folder, &incoming, None).unwrap();
    assert_eq!(added.refused, Vec::<(String, String)>::new());
    folder
}

#[test]
fn a_link_into_a_parent_map_leads_into_the_file_called_so_and_never_into_one_that_states_its_name()
{
    let extents = ([0.0; 3], [1000.0; 3]);
    // `depot.ymap` states the name `quay`, as a file renamed without its name does: it is the map `depot` all the same.
    let depot = || {
        let hut = Entity::at("prop_depot_hut", [500.0, 500.0, 0.5], 71);
        let shed = Entity::at("prop_depot_shed", [520.0, 500.0, 0.5], 72);
        map_file("quay", &[hut, shed], extents)
    };
    let quay_hd = || {
        let crane = under("prop_crane", [10.0, 20.0, 0.5], 21, 0);
        child_map_file("quay_hd", "quay", &[crane], extents)
    };
    let crane = [at("quay_hd.metadata.src", 0)];

    // The parent map is not in the pack: the crane goes alone, the plan says where its far model is, and the depot keeps its two.
    let scratch = tempfile::tempdir().unwrap();
    let files = [("depot.ymap", depot()), ("quay_hd.ymap", quay_hd())];
    let folder = pack_of(scratch.path(), &files);
    let planned = delete::plan(&folder, &crane).unwrap();
    assert_eq!(goes(&planned), [(crane[0].clone(), DeleteReason::Chosen)]);
    assert!(
        matches!(
            planned.notes.as_slice(),
            [Note::ParentMapNotAmongSources { parent, .. }] if parent.hash == or_io::string_hash(b"quay")
        ),
        "{:?}",
        planned.notes
    );
    delete::apply(&folder, &planned).unwrap();
    assert_eq!(links_of(&folder, "depot.metadata.src"), [(-1, 0), (-1, 0)]);

    // The parent map is in the pack beside it: the far model in `quay.ymap` goes with the crane, and no file is said to split a map.
    let scratch = tempfile::tempdir().unwrap();
    let far = Entity {
        children: 1,
        ..Entity::at("prop_crane_far", [10.0, 20.0, 0.5], 1)
    };
    let quay = map_file("quay", &[far], extents);
    let files = [
        ("depot.ymap", depot()),
        ("quay.ymap", quay),
        ("quay_hd.ymap", quay_hd()),
    ];
    let folder = pack_of(scratch.path(), &files);
    let planned = delete::plan(&folder, &crane).unwrap();
    assert_eq!(
        goes(&planned),
        [
            (crane[0].clone(), DeleteReason::Chosen),
            (at("quay.metadata.src", 0), DeleteReason::LeftWithNoChild)
        ]
    );
    assert_eq!(planned.notes, Vec::new());
    delete::apply(&folder, &planned).unwrap();
    assert_eq!(links_of(&folder, "depot.metadata.src"), [(-1, 0), (-1, 0)]);
    assert_eq!(links_of(&folder, "quay.metadata.src"), []);
}

#[test]
fn an_entity_taken_out_of_a_map_renumbers_the_links_of_the_maps_under_its_file_and_of_no_other() {
    let extents = ([0.0; 3], [100.0; 3]);
    let far = |archetype: &'static str, x: f32, guid: u32, children: u32| Entity {
        children,
        ..Entity::at(archetype, [x, 10.0, 0.0], guid)
    };
    // `f_lod.ymap` states the name `x_lod`: the maps under it are those that name `f_lod`, and `x` is under another file.
    let f_lod = map_file(
        "x_lod",
        &[
            far("f_solo", 1.0, 10, 0),
            far("f_far_a", 10.0, 11, 1),
            far("f_far_b", 20.0, 12, 1),
        ],
        extents,
    );
    let houses = [
        under("house_a", [10.0, 10.0, 0.0], 21, 1),
        under("house_b", [20.0, 10.0, 0.0], 22, 2),
    ];
    let shops = [
        under("shop_a", [60.0, 60.0, 0.0], 41, 1),
        under("shop_b", [70.0, 60.0, 0.0], 42, 2),
    ];
    let scratch = tempfile::tempdir().unwrap();
    let files = [
        ("f_lod.ymap", f_lod),
        ("f.ymap", child_map_file("f", "f_lod", &houses, extents)),
        ("x.ymap", child_map_file("x", "x_lod", &shops, extents)),
    ];
    let folder = pack_of(scratch.path(), &files);
    let planned = delete::plan(&folder, &[at("f_lod.metadata.src", 0)]).unwrap();
    assert_eq!(planned.goes.len(), 1);
    delete::apply(&folder, &planned).unwrap();
    assert_eq!(
        links_of(&folder, "f.metadata.src"),
        [(0, 0), (1, 0)],
        "the houses name the far models they named"
    );
    assert_eq!(
        links_of(&folder, "x.metadata.src"),
        [(1, 0), (2, 0)],
        "the shops name entities of `x_lod.ymap`, which lost nothing"
    );
    // The rules name the file that states another name than its own.
    let model = Maps::read(&folder).unwrap();
    let facts = or_maps::inspect(&folder, &model, or_maps::Depth::Open);
    let found = or_maps::rules::check(&model, &facts, None);
    let named: Vec<&str> = (found.iter())
        .filter(|finding| finding.code == "map-named-otherwise")
        .filter_map(|finding| finding.place.source.as_deref())
        .collect();
    assert_eq!(named, ["f_lod.metadata.src"]);
    assert!(
        found
            .iter()
            .all(|f| f.code != "lod-children-uncounted" && f.code != "parent-link-broken"),
        "the links and the counts of the pack hold: {found:?}"
    );
}

//! A query over a pack selects exactly the garments the pack states: by tag, slot, ped, polygon count, a missing level of detail,
//! a copy of another garment, a problem code and a name. A saved query is kept in the pack and selects the same garments after
//! the pack is built and read again, wherever they now stand in the list.

mod common;

use common::ytd;
use or_source::sample::drawable_dictionary_with_levels as drawables;
use or_wardrobe::measure::{measure, Measure};
use or_wardrobe::query::{Query, Subject};
use or_wardrobe::{inspect, plan, Depth, Wardrobe};

#[test]
fn a_model_that_is_a_source_is_counted_from_its_glb_as_the_file_it_came_from_is() {
    // Models as a project holds them: dropped game files, decompiled into sources, which no cook is needed to count.
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    or_wardrobe::edit::create(at, "sourced").unwrap();
    let drop = at.join("drop");
    std::fs::create_dir_all(&drop).unwrap();
    let c = "mp_m_freemode_01_mp_m_sourced";
    let shapes = [(90usize, 3usize), (300, 1), (600, 2), (30, 3)];
    let mut counted: Vec<(Option<u64>, bool)> = Vec::new();
    for (n, (vertices, levels)) in shapes.iter().enumerate() {
        let bytes = drawables("x", *vertices, n as f32, *levels);
        // What the reader that opens the compiled file says, before it is a source.
        let said = Measure::of(&measure(&format!("m{n}.ydd"), &bytes).unwrap()).unwrap();
        counted.push((
            said.drawables[0].lods[0].map(|l| l.triangles),
            said.drawables[0].lods[1].is_none() || said.drawables[0].lods[2].is_none(),
        ));
        std::fs::write(drop.join(format!("{c}^jbib_{n:03}_u.ydd")), bytes).unwrap();
        std::fs::write(
            drop.join(format!("{c}^jbib_diff_{n:03}_a_uni.ytd")),
            ytd(&format!("t{n}")),
        )
        .unwrap();
    }
    or_wardrobe::edit::add_clothes(at, &[drop]).unwrap();
    let w = Wardrobe::read(at).unwrap();
    assert!(
        w.garments.iter().all(|g| g
            .model
            .as_deref()
            .is_some_and(|m| m.ends_with(".drawables.src"))),
        "every model is a source: {:?}",
        w.garments.iter().map(|g| &g.model).collect::<Vec<_>>()
    );
    let planned = plan(&w, &inspect(at, &w, Depth::Measure), "wardrobe", at);
    for (n, garment) in w.garments.iter().enumerate() {
        let place = planned.allocation.of(n).unwrap().position as usize;
        assert_eq!(
            (planned.counts[n].triangles, planned.counts[n].lod_missing),
            counted[place],
            "{:?} at place {place}",
            garment.model
        );
    }
    // The terms select what the files state, for a source as for a compiled file.
    let subject = Subject::new(&w, &planned.allocation, &planned.findings, &planned.counts);
    let wanted: Vec<usize> = (0..w.garments.len())
        .filter(|&n| {
            let place = planned.allocation.of(n).unwrap().position as usize;
            counted[place].0.is_some_and(|t| t > 40) && counted[place].1
        })
        .collect();
    assert!(!wanted.is_empty() && wanted.len() < w.garments.len());
    assert_eq!(
        Query::parse("polys>40 lod:missing")
            .unwrap()
            .select(&subject),
        wanted
    );
}

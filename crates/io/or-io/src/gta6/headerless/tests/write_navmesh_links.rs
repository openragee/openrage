use super::*;

/// [`deletable`] as the body of the cell east of it: its edges name its own polygons, its links 0
/// and 1 run between polygons 2 and 1 of the cell west of it, link 2 from its polygon 7 into 1.
fn east() -> Image {
    let built = deletable();
    let mut img = built.img;
    img.u32(0xC8, OTHER);
    let edges = first_item(&img, built.adjacency);
    for j in 0..CORNERS.iter().map(|c| c.len()).sum::<usize>() {
        if u32_at(&img.bytes, edges + 12 * j) == CELL {
            img.u32(edges + 12 * j, OTHER);
        }
    }
    img
}

fn reads_back_loose(s: &Rpf9Sections) {
    let file = write_rpf9_resource(s).expect("written");
    let (find, bytes) = read_rpf9_body(Cursor::new(&file), 0, u64::MAX).expect("it reads");
    assert_eq!(&Rpf9Sections::of(&find, &bytes).expect("a resource"), s);
}

#[test]
fn a_neighbouring_body_s_links_are_renumbered_with_the_cell_and_written_in_place() {
    let m = read_navmesh(&deletable().img.bytes).expect("the cell reads");
    let mut s = sections_of(&east());
    let body = read_navmesh(&s.virtual_section).expect("the east body reads");
    let made = deletion(&m, 0, &[&body]).expect("deleted");
    let links = (relinked(&body, &m, &made).expect("resolved")).expect("renumbered");
    let ends: Vec<_> = (links.iter())
        .map(|l| (l.from_mesh, l.from_polygon, l.to_polygon))
        .collect();
    assert_eq!(ends, [(CELL, 1, 0), (CELL, 1, 0), (OTHER, 7, 0)]);

    let len = s.virtual_section.len();
    let read = write_links(&mut s, links.clone()).expect("written");
    assert_eq!(read.special_links, links);
    // Filed by number whichever mesh it names: links 0 and 2 under 0, link 0 under 1.
    assert_eq!(read.special_link_indices, [0, 2, 0]);
    let runs: Vec<_> = read.polygons.iter().map(|p| p.link_run()).collect();
    assert_eq!(runs, [0..2, 2..3, 3..3, 3..3]);
    assert_ne!(read.polygons[2].word_20 & (1 << 23), 0, "bit 23 as read");
    assert_eq!(read.vertices, body.vertices);
    assert_eq!(read.edges, body.edges);
    assert_eq!(s.virtual_section.len(), len, "nothing moves");
    reads_back_loose(&s);

    let kept = s.clone();
    write_links(&mut s, links).expect("the links it holds");
    assert_eq!(s, kept, "no byte changes");
    assert!(relinked(&m, &m, &made).expect("its own").is_none());
    let cut_only = disabling(&m, 1, &[]).expect("disabled");
    assert!(
        relinked(&body, &m, &cut_only)
            .expect("nothing renumbered")
            .is_none(),
        "a disable that removes no record"
    );
}

#[test]
fn a_neighbouring_body_s_link_into_a_deleted_polygon_goes_and_its_lists_shrink() {
    let m = read_navmesh(&deletable().img.bytes).expect("the cell reads");
    let mut img = east();
    // Link 2 now runs into polygon 0 of the cell west, which goes.
    let links = target(&img.bytes, 0xA8);
    img.u16(links + 64 + 0x0E, 0);
    let mut s = sections_of(&img);
    let body = read_navmesh(&s.virtual_section).expect("the patched body reads");
    let made = deletion(&m, 0, &[&body]).expect("deleted");
    let links = (relinked(&body, &m, &made).expect("resolved")).expect("changed");
    assert_eq!(links.len(), 2, "link 2 goes");
    let len = s.virtual_section.len();
    let read = write_links(&mut s, links).expect("written");
    assert_eq!(read.special_link_indices, [0, 0]);
    let runs: Vec<_> = read.polygons.iter().map(|p| p.link_run()).collect();
    assert_eq!(runs, [0..1, 1..2, 2..2, 2..2]);
    let v = &s.virtual_section;
    assert_eq!((u32_at(v, 0xD4), u32_at(v, 0xD8)), (2, 2));
    let total = 6 * read.vertices.len() + 14 * read.indices.len() + 44 * 4 + 32 * 2;
    assert_eq!(u32_at(v, 0xCC) as usize, total);
    assert_eq!(v.len(), len - 32, "one link's 32 bytes given back");
    reads_back_loose(&s);
}

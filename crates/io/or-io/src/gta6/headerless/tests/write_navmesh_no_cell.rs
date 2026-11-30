use super::*;

/// [`deletable`] as a body of no cell: mesh 0 wherever it named its own cell; link 0 from polygon 2
/// to 1, link 1 from polygon 2 to none, link 2 from polygon 1 to 2, each filed under its from
/// number alone with an empty run at the running total.
fn no_cell() -> Image {
    let built = deletable();
    let mut img = built.img;
    img.u32(0xC8, 0);
    let edges = first_item(&img, built.adjacency);
    for j in 0..CORNERS.iter().map(|c| c.len()).sum::<usize>() {
        if u32_at(&img.bytes, edges + 12 * j) == CELL {
            img.u32(edges + 12 * j, 0);
        }
    }
    let links = target(&img.bytes, 0xA8);
    for (k, (from, to_mesh, to)) in [(2, 0, 1), (2, NOWHERE, 0xFFFF), (1, 0, 2)]
        .into_iter()
        .enumerate()
    {
        let l = links + 32 * k;
        img.u16(l + 0x0C, from);
        img.u16(l + 0x0E, to);
        img.u32(l + 0x10, 0);
        img.u32(l + 0x14, to_mesh);
    }
    // The end that names nowhere still holds a position.
    img.u16(links + 32 + 0x06, 0x1234);
    for (k, i) in [2u16, 0, 1].iter().enumerate() {
        img.u16(built.link_list + 2 * k, *i);
    }
    let records = first_item(&img, built.polygons);
    for (q, run) in [0, 1, (1 << 23) | (1 << 6) | 2, 3 << 6].iter().enumerate() {
        img.u32(records + 44 * q + 0x20, *run);
    }
    read_navmesh(&img.bytes).expect("the body of no cell reads");
    img
}

#[test]
fn a_deletion_in_a_body_of_no_cell_renumbers_no_link_of_a_cell_body() {
    let m = read_navmesh(&no_cell().bytes).expect("it reads");
    let cell = read_navmesh(&deletable().img.bytes).expect("a cell body reads");
    let made = deletion(&m, 0, &[&cell]).expect("deleted");
    assert!(matches!(relinked(&cell, &m, &made), Ok(None)));
}

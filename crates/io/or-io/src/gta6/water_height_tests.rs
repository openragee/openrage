use super::*;

/// A grid of 4 by 2 tiles of 64 m about (0, 0), whose fallback is 16 m a texel.
fn atlas() -> GridAtlas {
    GridAtlas {
        origin: [0.0, 0.0],
        size: [256.0, 128.0],
        tile_size: 64.0,
        ..GridAtlas::default()
    }
}

/// A fallback texel's value: a ramp east and a steeper one south, so no two blocks are alike.
fn under(c: u32, r: u32) -> u16 {
    (30_000 + 37 * c + 911 * r) as u16
}

fn fallback() -> Heights {
    let values = (0..8)
        .flat_map(|r| (0..16).map(move |c| under(c, r)))
        .collect();
    Heights::new(16, 8, values).expect("16 by 8")
}

/// A 1 m tile of the block at `col`, `row`: the fallback there, give or take a little.
fn tile(col: u32, row: u32) -> Heights {
    let values = (0..64)
        .flat_map(|j| {
            (0..64).map(move |i| u32::from(under(col * 4 + i / 16, row * 4 + j / 16)) + (i + j) % 3)
        })
        .map(|v| v as u16)
        .collect();
    Heights::new(64, 64, values).expect("64 by 64")
}

#[test]
fn a_tile_is_laid_where_its_means_match_the_fallback_and_read_there_at_its_own_texels() {
    let mut ground = WaterGround::new(&atlas(), fallback()).expect("fits");
    assert_eq!(ground.add_tile(tile(2, 1)), Some((2, 1)));
    assert_eq!(ground.add_tile(tile(0, 0)), Some((0, 0)));
    assert_eq!(ground.tiles(), 2);
    // Ten metres east and twenty south into tile (2, 1): its texel (10, 20).
    let (x, y) = (-128.0 + 2.0 * 64.0 + 10.5, 64.0 - 64.0 - 20.5);
    let own = tile(2, 1).at(10, 20).expect("in the tile");
    assert_eq!(ground.ground(x, y), Some(height(own)));
    // A place no tile is laid on reads the fallback.
    assert_eq!(
        ground.ground(-128.0 + 64.0 + 1.0, 63.0),
        Some(height(under(4, 0)))
    );
}

#[test]
fn a_grid_of_more_tiles_than_a_number_holds_is_refused_and_never_a_panic() {
    // Sixteen texels a side over 8 tiles is a block of 2, and the grid states 2^32 rows of them.
    for size in [[128.0, 1e30], [1e30, 128.0], [1e30, 1e30]] {
        let far = GridAtlas {
            size,
            tile_size: 16.0,
            ..atlas()
        };
        assert!(WaterGround::new(&far, fallback()).is_err(), "{size:?}");
    }
}

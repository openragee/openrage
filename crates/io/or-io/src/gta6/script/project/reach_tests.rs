use super::*;
use crate::gta6::script::listing::Listing;
use crate::gta6::script::project::signatures::tests::{function, listing};

/// The settled reaches of the functions of one listing of program 1, each read as the indexer reads it: as lowered, before any pass.
fn reaches(functions: &[String]) -> Project {
    let mut project = Project::default();
    let text = listing(1, functions);
    let listing = Listing::open(&text).expect("the listing opens");
    for read in listing.functions() {
        let f = cfg::lower(read.expect("the function reads")).expect("the function lowers");
        of_function(&mut project, &f);
    }
    settle(&mut project);
    project
}

fn key(at: u32) -> FunctionKey {
    FunctionKey::new(1, at)
}

#[test]
fn a_cell_reaches_what_the_functions_loads_and_stores_through_it_and_its_callees_reach() {
    let functions = [
        // Eight bytes at 8, and the four at 0x10 of the second cell.
        function(
            "void",
            0x10,
            2,
            "store_u64(p0, 0x8, 1UL); Native.DEMO.USE(load_i32(p1, 0x10)); return;",
        ),
        // Handed on moved by 0x20 bytes, and tested against zero.
        function(
            "void",
            0x20,
            1,
            "if (((as_u64(p0) != 0))) { func_000010(byte_offset(p0, 0x20), p0); } return;",
        ),
        // Kept, and handed to a native.
        function("void", 0x30, 1, "Native.DEMO.USE(p0); return;"),
        function("void", 0x40, 1, "func_000030(p0); return;"),
        // Handed to a function the project holds no reach of.
        function("void", 0x50, 1, "func_000090(p0); return;"),
        // A ring that moves the address on every round grows without end.
        function(
            "void",
            0x60,
            1,
            "func_000060(byte_offset(p0, 0x8)); return;",
        ),
        // A ring that does not is bounded by what it touches.
        function(
            "void",
            0x70,
            1,
            "store_i32(p0, 0x4, 1); func_000070(p0); return;",
        ),
    ];
    let project = reaches(&functions);
    let reach = |at: u32, cell: u32| project.reach(key(at), cell);
    assert_eq!((reach(0x10, 0), reach(0x10, 1)), (Some(16), Some(20)));
    // Its own load says nothing, and what it hands on reaches 0x20 + 16 bytes, or 20 as the second cell.
    assert_eq!(reach(0x20, 0), Some(0x30));
    assert_eq!(reach(0x30, 0), Some(UNBOUNDED));
    assert_eq!(reach(0x40, 0), Some(UNBOUNDED));
    assert_eq!(reach(0x50, 0), Some(UNBOUNDED));
    assert_eq!(reach(0x60, 0), Some(UNBOUNDED));
    assert_eq!(reach(0x70, 0), Some(8));
    assert_eq!(project.reach(key(0x90), 0), None);
}

#[test]
fn a_cell_is_in_out_or_ref_by_what_every_path_does_with_its_bytes_before_it_reads_them() {
    let functions = [
        // Reads four bytes at 8 of the first cell; writes the first four of the second.
        function("void", 0x10, 2, "store_i32(p1, 0x0, load_i32(p0, 0x8)); return;"),
        // Reads only what it wrote first.
        function(
            "void",
            0x20,
            1,
            "store_u64(p0, 0x0, 1UL); Native.DEMO.USE(load_i32(p0, 0x0)); return;",
        ),
        // Reads what the caller left, then writes.
        function(
            "void",
            0x30,
            1,
            "Native.DEMO.USE(load_i32(p0, 0x0)); store_i32(p0, 0x0, 2); return;",
        ),
        // Writes on both ways.
        function(
            "void",
            0x40,
            2,
            "if (((as_u64(p1) != 0))) { store_u64(p0, 0x0, 1UL); } else { store_u64(p0, 0x0, 2UL); } return;",
        ),
        // Writes on one way only.
        function(
            "void",
            0x50,
            2,
            "if (((as_u64(p1) != 0))) { store_u64(p0, 0x0, 1UL); } return;",
        ),
        // A call that writes the bytes comes before the read.
        function(
            "void",
            0x60,
            1,
            "func_000020(p0); Native.DEMO.USE(load_i32(p0, 0x0)); return;",
        ),
        // A ring that writes on the way that returns.
        function(
            "void",
            0xA0,
            2,
            "if (((as_u64(p1) != 0))) { func_0000A0(p0, p1); } else { store_u64(p0, 0x0, 1UL); } return;",
        ),
        // Only held against zero.
        function(
            "void",
            0xB0,
            1,
            "if (((as_u64(p0) != 0))) { Native.DEMO.USE(1); } return;",
        ),
        // Hands on to one that reads what the caller left.
        function("void", 0xC0, 1, "func_000030(p0); return;"),
        // Hands on to a native, to a function the project holds no reach of, and to one that keeps it.
        function("void", 0xD0, 1, "Native.DEMO.USE(p0); return;"),
        function("void", 0xE0, 1, "func_000900(p0); return;"),
        function("void", 0xF0, 1, "func_0000D0(p0); return;"),
        // Hands on moved by 8 bytes: the eight bytes after the first are written.
        function("void", 0x100, 1, "func_000020(byte_offset(p0, 0x8)); return;"),
    ];
    let project = reaches(&functions);
    let mode = |at: u32, cell: u32| project.param_mode(key(at), cell);
    let covered = |at: u32, cell: u32| project.param_covered(key(at), cell);
    let cells = |at: u32, cell: u32| project.reach_cells(key(at), cell);
    assert_eq!((mode(0x10, 0), cells(0x10, 0)), (Some(Mode::In), Some(2)));
    assert_eq!(
        (mode(0x10, 1), covered(0x10, 1)),
        (Some(Mode::Out), Some(4))
    );
    assert_eq!(cells(0x10, 1), Some(1));
    assert_eq!(
        (mode(0x20, 0), covered(0x20, 0)),
        (Some(Mode::Out), Some(8))
    );
    assert_eq!((mode(0x30, 0), covered(0x30, 0)), (Some(Mode::Ref), None));
    assert_eq!(
        (mode(0x40, 0), covered(0x40, 0)),
        (Some(Mode::Out), Some(8))
    );
    assert_eq!((mode(0x50, 0), covered(0x50, 0)), (Some(Mode::Ref), None));
    assert_eq!(
        (mode(0x60, 0), covered(0x60, 0)),
        (Some(Mode::Out), Some(8))
    );
    assert_eq!(
        (mode(0xA0, 0), covered(0xA0, 0)),
        (Some(Mode::Out), Some(8))
    );
    assert_eq!(mode(0xB0, 0), Some(Mode::Untouched));
    assert_eq!(mode(0xC0, 0), Some(Mode::Ref));
    assert_eq!(
        (mode(0xD0, 0), mode(0xE0, 0), mode(0xF0, 0)),
        (None, None, None)
    );
    assert_eq!(
        (mode(0x100, 0), covered(0x100, 0)),
        (Some(Mode::Out), Some(0))
    );
    assert_eq!(cells(0x100, 0), Some(2));
    assert_eq!(project.param_mode(key(0x900), 0), None);
    // Settled, nothing of the order of the uses is kept.
    let kept = project.reach.values().flat_map(|cells| cells.values());
    assert!(kept
        .clone()
        .all(|held| held.flow.is_none() && held.uses.is_none()));
    assert!(kept.clone().all(|held| held.handed.is_empty()));
}

#[test]
fn an_address_dies_with_the_call_unless_the_function_or_one_it_hands_it_to_may_keep_it() {
    let functions = [
        function("void", 0x20, 1, "store_u64(p0, 0x0, 1UL); return;"),
        function(
            "void",
            0x30,
            1,
            "func_000020(byte_offset(p0, 0x8)); return;",
        ),
        // A ring that keeps nothing.
        function(
            "void",
            0x40,
            2,
            "if (((as_u64(p1) != 0))) { func_000040(p0, p1); } return;",
        ),
        function("VmValue", 0x50, 1, "return p0;"),
        function("void", 0x60, 1, "Native.DEMO.USE(p0); return;"),
        function("void", 0x70, 1, "func_000900(p0); return;"),
        function("void", 0x80, 1, "func_000030(p0); func_000060(p0); return;"),
        function("void", 0x90, 1, "func_000050(p0); return;"),
    ];
    let project = reaches(&functions);
    let dies = |at: u32| project.address_dies(key(at), 0);
    assert_eq!(
        (dies(0x20), dies(0x30), dies(0x40)),
        (Some(true), Some(true), Some(true))
    );
    assert_eq!(
        (dies(0x50), dies(0x60), dies(0x70)),
        (Some(false), Some(false), Some(false))
    );
    assert_eq!((dies(0x80), dies(0x90)), (Some(false), Some(false)));
    assert_eq!(dies(0x900), None);
}

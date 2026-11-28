//! What a flush of GTA V's edit store writes, as the two suites that ask it share it: a move of the first child of the hand-built
//! ladder, compared with the game's file, the same after its inverse, and a move made for a state the source has left.

use std::path::Path;
use std::sync::Arc;

use or_job::{Cancel, Progress};
use or_maps::changes::{source_changes, EntityChange, MapChanges, SourceChanges};
use or_maps::store;
use or_world::contract::{Address, EditPlace, Keys, Opening, WorldInstall};
use or_world::kept;
use or_world::model::Index;

use crate::edit_fixture::{child, fixture, TO};

/// What the source in `dir` changed of the game's file it was made of.
fn changes(dir: &Path) -> MapChanges {
    match source_changes(dir).expect("the source compares with its base") {
        SourceChanges::Map(changes) => changes,
        SourceChanges::Types(_) => panic!("{} is a map file", dir.display()),
    }
}

/// Move the child through the store, flush, and hold the source to exactly that move; then the inverse, flushed, to no change.
pub fn a_move_flushed_is_that_move_and_its_inverse_flushed_is_no_change() {
    let fixture = fixture();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (cancel, progress) = (Cancel::new(), Progress::new());
    let opening = Opening {
        config: scratch.path(),
        keys: Keys::None,
        cancel: &cancel,
        progress: &progress,
    };
    let install = (fixture.title.open(&fixture.world, &opening)).expect("the world opens");
    let file = scratch.path().join("the.index");
    let (index, _) =
        kept::refresh(fixture.title.id(), &fixture.world, &*install, &file).expect("it links");
    let (install, index): (Arc<dyn WorldInstall>, Arc<Index>) = (install, Arc::new(index));
    let edit = fixture.edit.as_ref().expect("the fixture has a store");
    let folder = edit.folder.clone().expect("the store is a folder");
    let place = EditPlace {
        install: &install,
        index: &index,
        folder: Some(&folder),
    };
    let mut session = edit.title.open(&place).expect("the store opens");

    // The move as the World screen makes one: the turn and the scales stay the file's.
    let at = child();
    let address = Address(at.file.clone());
    let archetype = u64::from(crate::world_fixture::hash("hd_a"));
    let op = store::move_to(&at, archetype, TO.to_array(), session.guard(&address));
    let applied = session.apply(&op).expect("the move applies");
    let source = folder.join("maps").join("m_hd.metadata.src");
    assert!(source.is_dir(), "the game's map became a source");
    assert!(
        changes(&source).is_empty(),
        "the move was written before a flush"
    );

    let written = session.flush().expect("the flush writes");
    let named: Vec<&Address> = written.iter().map(|wrote| &wrote.at).collect();
    assert_eq!(named, [&address]);
    assert!(written[0].bytes > 0);
    let now = changes(&source);
    assert!(now.added.is_empty() && now.deleted.is_empty() && now.root.is_empty());
    let [kept] = now.changed.as_slice() else {
        panic!("{} entities changed", now.changed.len());
    };
    assert_eq!(kept.base.guid, at.guid);
    assert_eq!(
        kept.changes,
        [EntityChange::Moved {
            from: [150.0, 0.0, 0.0],
            to: TO.to_array()
        }]
    );

    // Two moves made for one state of the source: the second finds another state, and is refused with nothing changed.
    let stood = session.guard(&address);
    let first = store::move_to(&at, archetype, [1.0, 2.0, 3.0], stood.clone());
    let second = store::move_to(&at, archetype, [4.0, 5.0, 6.0], stood);
    let moved = session.apply(&first).expect("the first of the two applies");
    let refused = session.apply(&second);
    assert!(
        matches!(&refused, Err(or_world::contract::EditError::Stale(at)) if *at == address),
        "{:?}",
        refused.map(|applied| applied.maps)
    );
    session.apply(&moved.inverse).expect("its inverse applies");

    // The inverse, flushed, leaves the source stating what the game's file states.
    session
        .apply(&applied.inverse)
        .expect("the inverse applies");
    session.flush().expect("the flush writes");
    assert!(changes(&source).is_empty());
}

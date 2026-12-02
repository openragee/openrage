use glam::Vec3;
use or_job::{Cancel, Progress};

use super::*;
use crate::contract::{EditPlace, EditTitle, Keys, Opening, WorldTitle};
use crate::fake::{self, FakeTitle};
use crate::kept;
use crate::model::{is_interior_key, Gate, MapRow};
use crate::streaming::MapBox;
use std::collections::HashMap;

struct Opened {
    title: FakeTitle,
    install: Arc<dyn WorldInstall>,
    index: Arc<Index>,
    _folder: tempfile::TempDir,
}

fn open() -> Opened {
    open_title(FakeTitle::new())
}

fn open_title(title: FakeTitle) -> Opened {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let (cancel, progress) = (Cancel::new(), Progress::new());
    let opening = Opening {
        config: folder.path(),
        keys: Keys::None,
        cancel: &cancel,
        progress: &progress,
    };
    let world = FakeTitle::spec();
    let install = title.open(&world, &opening).expect("the fake world opens");
    let file = kept::file_for(folder.path(), title.id(), &world);
    let (index, _) = kept::refresh(title.id(), &world, &*install, &file).expect("the index builds");
    Opened {
        title,
        install,
        index: Arc::new(index),
        _folder: folder,
    }
}

impl Opened {
    fn driver(&self) -> Driver<'static> {
        Driver::new(Arc::clone(&self.install), Arc::clone(&self.index))
    }

    fn id(&self, name: u64) -> MapId {
        self.index.named(name).expect("a map of the fake world")
    }
}

fn view(driver: &Driver<'_>, eye: Vec3) -> View {
    (driver.policy()).view(eye, Vec3::ZERO, std::f32::consts::FRAC_PI_4)
}

/// [`view`], where a local of that name hides it.
fn view_of(driver: &Driver<'_>, eye: Vec3) -> View {
    view(driver, eye)
}

fn noon() -> Moment {
    Moment::noon(fake::WEATHER)
}

fn ready(_: AssetKey) -> NodeState {
    NodeState::Ready
}

fn maps(streamed: &Streamed) -> Vec<MapId> {
    streamed.wanted.iter().map(|(map, _)| *map).collect()
}

#[test]
fn a_held_map_is_read_once() {
    let opened = open();
    let mut driver = opened.driver();
    let none = Switched::default();
    for eye in [
        fake::NEAR_EYE,
        fake::FAR_EYE,
        fake::NEAR_EYE,
        fake::YARD_EYE,
        fake::NEAR_EYE,
    ] {
        let view = view(&driver, eye);
        driver.stream(&view, &noon(), &none, None, usize::MAX);
        driver.select(&view, &noon(), &ready);
    }
    let counts = opened.title.counts();
    for name in [fake::FAR, fake::NEAR, fake::YARD] {
        assert_eq!(counts.reads_of(name), 1, "the map {name:#x}");
    }
    assert_eq!(counts.reads_of(fake::NIGHT), 0);
    assert_eq!(driver.held_maps(), 3);
}

#[test]
fn an_edit_session_is_asked_before_the_reader_and_its_body_taken_once() {
    let opened = open();
    let near = opened.id(fake::NEAR);
    let edits = opened.title.edits();
    let place = EditPlace {
        install: &opened.install,
        index: &opened.index,
        folder: None,
    };
    let mut session = edits.open(&place).expect("the fake store opens");
    let to = Vec3::new(-10.0, 30.0, 0.0);
    let op = fake::move_node(&*session, fake::NEAR, 0, to);
    session.apply(&op).expect("the move applies");

    let mut driver = opened.driver();
    let none = Switched::default();
    let view = view(&driver, fake::NEAR_EYE);
    let counts = opened.title.counts();
    for _ in 0..3 {
        let streamed = driver.stream(&view, &noon(), &none, Some(&*session), usize::MAX);
        assert!(maps(&streamed).contains(&near));
    }
    assert_eq!(
        counts.reads_of(fake::NEAR),
        0,
        "the session's body is never read"
    );
    let selected = driver.select(&view, &noon(), &ready);
    let moved = selected
        .instances
        .node
        .iter()
        .position(|node| *node == (near.key(), 0));
    assert_eq!(
        moved.and_then(|at| selected.instances.position(at)),
        Some(to)
    );
    assert_eq!(counts.flushes(), 0);

    // Flushed, the session holds the map no more, and the reader's body stands again, moved.
    session.flush().expect("the fake store flushes");
    driver.stream(&view, &noon(), &none, Some(&*session), usize::MAX);
    assert_eq!(counts.reads_of(fake::NEAR), 1);
    let selected = driver.select(&view, &noon(), &ready);
    let moved = selected
        .instances
        .node
        .iter()
        .position(|node| *node == (near.key(), 0));
    assert_eq!(
        moved.and_then(|at| selected.instances.position(at)),
        Some(to)
    );
}

#[test]
fn a_body_given_after_its_map_left_the_view_stands_in_no_forest() {
    let opened = open();
    let near = opened.id(fake::NEAR);
    let mut driver = opened.driver();
    let none = Switched::default();
    let at_near = view(&driver, fake::NEAR_EYE);
    driver.stream(&at_near, &noon(), &none, None, usize::MAX);
    assert_eq!(driver.len().0, 2);

    // A second read of the map, asked for while the first was under way, comes in after the view left.
    let nowhere = view(&driver, fake::NOWHERE);
    assert!(driver.want(&nowhere, &noon(), &none, None).is_empty());
    let mut worker = Worker::new();
    let late = opened.install.maps().read(&opened.index, near, &mut worker);
    driver.give(near, late);
    let streamed = driver.settle(&nowhere);
    assert!(streamed.wanted.is_empty() && streamed.read.is_empty());
    assert!(driver.is_empty(), "{:?} stand in the forest", driver.len());
    assert!(driver
        .select(&nowhere, &noon(), &ready)
        .instances
        .is_empty());
}

#[test]
fn an_interior_follows_its_instance_when_an_edit_moves_it() {
    let opened = open();
    let edits = opened.title.edits();
    let place = EditPlace {
        install: &opened.install,
        index: &opened.index,
        folder: None,
    };
    let mut session = edits.open(&place).expect("the fake store opens");
    // The instance of the interior is the yard's first node.
    let to = fake::YARD_EYE + Vec3::new(0.0, 20.0, 0.0);
    let op = fake::move_node(&*session, fake::YARD, 0, to);
    session.apply(&op).expect("the move applies");

    let mut driver = opened.driver();
    let none = Switched::default();
    let view = view(&driver, fake::YARD_EYE);
    for _ in 0..3 {
        let streamed = driver.stream(&view, &noon(), &none, Some(&*session), usize::MAX);
        assert_eq!(streamed.interiors.len(), 1);
    }
    assert_eq!(
        opened.title.counts().interior_reads(),
        1,
        "a session's body that stands is taken once, and its interior read once"
    );
    let selected = driver.select(&view, &noon(), &ready);
    let of = &selected.instances;
    let mut inside: Vec<Vec3> = (0..of.len())
        .filter(|at| is_interior_key(of.node[*at].0))
        .filter_map(|at| of.position(at))
        .collect();
    inside.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(
        inside,
        [to - Vec3::new(3.0, 0.0, 0.0), to + Vec3::new(3.0, 0.0, 0.0)],
        "the interior's nodes stand about the instance where the edit put it"
    );
}

#[test]
fn a_body_read_before_an_apply_does_not_take_the_place_of_the_sessions() {
    let opened = open();
    let (far, near) = (opened.id(fake::FAR), opened.id(fake::NEAR));
    let mut driver = opened.driver();
    let none = Switched::default();
    let view = view(&driver, fake::NEAR_EYE);
    // The map is asked of the reader, and an apply moves a node of it while the read is under way.
    assert_eq!(driver.want(&view, &noon(), &none, None), [far, near]);
    let mut worker = Worker::new();
    let mut read = |map: MapId| opened.install.maps().read(&opened.index, map, &mut worker);
    let (far_read, near_read) = (read(far), read(near));
    let edits = opened.title.edits();
    let place = EditPlace {
        install: &opened.install,
        index: &opened.index,
        folder: None,
    };
    let mut session = edits.open(&place).expect("the fake store opens");
    let op = fake::move_node(&*session, fake::NEAR, 0, fake::MOVED_TO);
    session.apply(&op).expect("the move applies");

    assert_eq!(driver.want(&view, &noon(), &none, Some(&*session)), [far]);
    driver.give(far, far_read);
    driver.give(near, near_read);
    let streamed = driver.settle(&view);
    assert_eq!(maps(&streamed), [far, near]);
    assert_eq!(
        streamed.read,
        [far],
        "the session's body was read by no reader"
    );
    let selected = driver.select(&view, &noon(), &ready);
    let moved = (selected.instances.node.iter()).position(|node| *node == (near.key(), 0));
    assert_eq!(
        moved.and_then(|at| selected.instances.position(at)),
        Some(fake::MOVED_TO)
    );
}

#[test]
fn a_body_says_what_draws_its_nodes_once_a_moment_and_never_once_a_node() {
    let opened = open();
    let (far, near) = (opened.id(fake::FAR).key(), opened.id(fake::NEAR).key());
    let mut driver = opened.driver();
    let none = Switched::default();
    let view = view(&driver, fake::NEAR_EYE);
    driver.stream(&view, &noon(), &none, None, usize::MAX);
    let counts = opened.title.counts();
    assert_eq!(
        counts.draws_of(near),
        0,
        "nothing is asked before a selection"
    );
    for _ in 0..3 {
        driver.select(&view, &noon(), &ready);
    }
    // Two nodes, three selections, one moment.
    assert_eq!((counts.draws_of(near), counts.draws_of(far)), (1, 1));
    let later = Moment {
        hour: 13.0,
        weather: fake::WEATHER,
    };
    driver.select(&view, &later, &ready);
    assert_eq!((counts.draws_of(near), counts.draws_of(far)), (2, 2));

    // A map that left the view and came back is asked again: its body may be another.
    let nowhere = view_of(&driver, fake::NOWHERE);
    driver.stream(&nowhere, &later, &none, None, usize::MAX);
    assert!(
        driver.told.is_empty(),
        "nothing is kept of a body that left the forest"
    );
    driver.stream(&view, &later, &none, None, usize::MAX);
    driver.select(&view, &later, &ready);
    assert_eq!(counts.draws_of(near), 3);
}

#[test]
fn a_refusal_given_after_a_body_leaves_the_body_in_the_forest() {
    let opened = open();
    let near = opened.id(fake::NEAR);
    let mut driver = opened.driver();
    let none = Switched::default();
    let view = view(&driver, fake::NEAR_EYE);
    // The map was asked for twice before either read came back, and the second read failed.
    driver.want(&view, &noon(), &none, None);
    let body = (opened.install.maps()).read(&opened.index, near, &mut Worker::new());
    driver.give(near, body);
    driver.give(near, Err(WorldError::NoSuchMap(near)));
    let streamed = driver.settle(&view);
    assert!(streamed.unread.is_empty());
    assert_eq!(maps(&streamed), [near]);
}

#[test]
fn a_parent_several_wanted_maps_name_is_wanted_as_the_parent_of_the_first_in_the_indexs_order() {
    let opened = open();
    let span = (Vec3::splat(-10.0), Vec3::splat(10.0));
    let row = |name: u64, boxes: Option<MapBox>, parents: &[u32]| MapRow {
        name,
        label: format!("{name}"),
        boxes,
        parents: parents.iter().map(|at| MapId(*at)).collect(),
        gate: Gate::Always,
        archive: 0,
    };
    let own = Some(MapBox {
        streaming: span,
        entities: span,
    });
    // Rows 1, 2 and 3 name row 0, which streams by no box of its own; row 4 names row 3 and
    // then row 5, and row 5 names row 6; row 7 names rows 8 and 9, which both name row 10.
    let rows = vec![
        row(10, None, &[]),
        row(11, own, &[0]),
        row(12, own, &[0]),
        row(13, own, &[0]),
        row(14, own, &[3, 5]),
        row(15, None, &[6]),
        row(16, None, &[]),
        row(17, own, &[8, 9]),
        row(18, None, &[10]),
        row(19, None, &[10]),
        row(20, None, &[]),
    ];
    let index = Arc::new(Index::new(rows).expect("rows that link"));
    let mut driver = Driver::new(Arc::clone(&opened.install), index);
    driver.policy.streams_in = |_, _| true;
    let view = view(&driver, Vec3::ZERO);
    driver.want(&view, &noon(), &Switched::default(), None);
    let whys: Vec<(MapId, StreamReason)> = (driver.wanted.iter())
        .map(|(map, (why, _))| (*map, *why))
        .collect();
    assert_eq!(
        whys,
        [
            (MapId(0), StreamReason::ParentOf(MapId(1))),
            (MapId(1), StreamReason::Own),
            (MapId(2), StreamReason::Own),
            (MapId(3), StreamReason::Own),
            (MapId(4), StreamReason::Own),
            (MapId(5), StreamReason::ParentOf(MapId(4))),
            (MapId(6), StreamReason::ParentOf(MapId(5))),
            (MapId(7), StreamReason::Own),
            (MapId(8), StreamReason::ParentOf(MapId(7))),
            (MapId(9), StreamReason::ParentOf(MapId(7))),
            // Of a map's parents the first is followed first.
            (MapId(10), StreamReason::ParentOf(MapId(8))),
        ]
    );
}

#[test]
fn a_map_of_the_sessions_own_streams_by_its_box_is_asked_of_no_reader_and_goes_with_the_session() {
    let opened = open();
    let edits = opened.title.edits();
    let place = EditPlace {
        install: &opened.install,
        index: &opened.index,
        folder: None,
    };
    let mut session = edits.open(&place).expect("the fake store opens");
    let op = fake::add_node(&*session, fake::OWN_AT);
    let applied = session.apply(&op).expect("the node is added");
    let own = MapId(opened.index.maps().len() as u32);
    assert_eq!(applied.maps, [own]);

    let mut driver = opened.driver();
    let none = Switched::default();
    let inside = view(&driver, fake::OWN_EYE);
    let asked = driver.want(&inside, &noon(), &none, Some(&*session));
    assert_eq!(asked, [], "no reader is asked for the session's own map");
    let streamed = driver.settle(&inside);
    assert_eq!(streamed.wanted, [(own, StreamReason::Own)]);
    assert_eq!(driver.own(own).map(|row| row.name), Some(fake::OWN));
    let selected = driver.select(&inside, &noon(), &ready);
    assert_eq!(selected.instances.node, [(own.key(), 0)]);
    assert_eq!(selected.instances.position(0), Some(fake::OWN_AT));
    let name = driver.name((own.key(), 0)).expect("the node is named");
    assert_eq!(driver.node_at(&name.address).ok(), Some((own.key(), 0)));

    let outside = view(&driver, fake::NOWHERE);
    let streamed = driver.stream(&outside, &noon(), &none, Some(&*session), usize::MAX);
    assert_eq!(streamed.wanted, []);
    assert!(driver.is_empty());

    // Back inside, then the session takes its node out and states the map no more.
    driver.stream(&inside, &noon(), &none, Some(&*session), usize::MAX);
    assert_eq!(driver.held_maps(), 1);
    session
        .apply(&applied.inverse)
        .expect("the node is taken out");
    let streamed = driver.stream(&inside, &noon(), &none, Some(&*session), usize::MAX);
    assert_eq!(streamed.wanted, []);
    assert_eq!((driver.held_maps(), driver.is_empty()), (0, true));
    assert!(driver.own(own).is_none());
}

/// A session that states `rows` as maps of its own and answers `bodies`.
struct Stating {
    rows: Vec<OwnMap>,
    bodies: HashMap<MapId, Arc<dyn MapBody>>,
}

impl EditSession for Stating {
    fn guard(&self, _at: &crate::contract::Address) -> crate::contract::Guard {
        crate::contract::Guard::Unwritten(0)
    }

    fn apply(
        &mut self,
        op: &crate::contract::Envelope,
    ) -> Result<crate::contract::Applied, crate::contract::EditError> {
        Err(crate::contract::EditError::NoSuchOperation(op.kind))
    }

    fn body(&self, map: MapId) -> Option<Arc<dyn MapBody>> {
        self.bodies.get(&map).cloned()
    }

    fn own_maps(&self) -> Vec<OwnMap> {
        self.rows.clone()
    }

    fn flush(&mut self) -> Result<Vec<crate::contract::Written>, crate::contract::EditError> {
        Ok(Vec::new())
    }

    fn base(&self, _at: &crate::contract::Address) -> Option<crate::contract::Base> {
        None
    }
}

#[test]
fn a_map_stated_under_a_rows_name_or_id_is_not_streamed_and_one_with_no_body_says_so() {
    let opened = open();
    let rows = opened.index.maps().len() as u32;
    let near = opened.id(fake::NEAR);
    let mut driver = opened.driver();
    let none = Switched::default();
    let at = view(&driver, fake::NEAR_EYE);
    let body = driver.stream(&at, &noon(), &none, None, usize::MAX);
    assert!(maps(&body).contains(&near));
    let body = driver.placing(near).cloned().expect("the near map is held");

    let span = (Vec3::splat(-500.0), Vec3::splat(500.0));
    let here = Some(MapBox {
        streaming: span,
        entities: span,
    });
    let row = |id: u32, name: u64, parents: Vec<MapId>| OwnMap {
        id: MapId(id),
        name,
        label: format!("own {id}"),
        boxes: here,
        parents,
        gate: Gate::Always,
    };
    let (named_as_a_row, a_row, bodiless, parent, twice) = (rows, 0, rows + 1, rows + 2, rows + 3);
    let session = Stating {
        rows: vec![
            row(named_as_a_row, fake::NEAR, Vec::new()),
            row(a_row, 0xBEEF, Vec::new()),
            row(bodiless, 0xB0D1, vec![MapId(parent)]),
            OwnMap {
                boxes: None,
                ..row(parent, 0xB0D2, Vec::new())
            },
            row(twice, 0xB0D1, Vec::new()),
        ],
        bodies: [named_as_a_row, parent, twice]
            .into_iter()
            .map(|id| (MapId(id), Arc::clone(&body)))
            .collect(),
    };
    let asked = driver.want(&at, &noon(), &none, Some(&session));
    assert_eq!(asked, []);
    let streamed = driver.settle(&at);
    let wanted = maps(&streamed);
    assert!(!wanted.contains(&MapId(named_as_a_row)) && !wanted.contains(&MapId(twice)));
    // A map with no box of its own is wanted as the parent of one that has.
    assert!(streamed
        .wanted
        .contains(&(MapId(parent), StreamReason::ParentOf(MapId(bodiless)))));
    let unread: Vec<MapId> = streamed.unread.iter().map(|(map, _)| *map).collect();
    assert_eq!(unread, [MapId(bodiless)]);
    assert!(streamed.waiting.is_empty(), "no reader is waited for");
    // None of the three refused is a map of the session's own to the driver, and the row an id was taken of stays the index's.
    for refused in [named_as_a_row, a_row, twice] {
        assert!(driver.own(MapId(refused)).is_none(), "{refused}");
    }
    assert!(driver.own(MapId(bodiless)).is_some() && driver.own(MapId(parent)).is_some());
}

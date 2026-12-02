//! What a person typed, answered from a GTA VI index: a place read from the forms the world core
//! takes, the places the world-state data outlines by name, and the maps by name or by hash.
//!
//! ⚠ The index holds no name: every name is the vocabulary's, handed in, and a map or a place the
//! vocabulary does not name is found by its hash alone. An archetype is a word of 64 bits whose
//! name no table of the index states, and a map's entities are not rows of it, so a model and a
//! placed object are groups this find does not answer in.

use glam::Vec3;
use or_world::contract::WorldError;
use or_world::find::{
    place_row, Asked, FindAnswer, FindAsk, FindGroup, FindKind, FindRow, Found, Group, Look,
};
use or_world::place::{read_pasted, Pasted};
use or_world::sentence;

use crate::index::WorldIndex;

/// The group of the places the world-state data names.
pub const NAMED_PLACES: Group = Group::Own(1);
/// The nearest and the furthest a box or an outline is looked at from, in metres.
const BACK: (f32, f32) = (20.0, 3000.0);
/// A box wider than this, a far level of detail's, says nothing of how tall what stands at a place is.
const WIDEST_BOX: f32 = 400.0;

/// The groups a GTA VI find answers in.
pub fn kinds() -> Vec<FindKind> {
    vec![
        FindKind {
            group: Group::Places,
            word: "place",
            label: sentence!("Place"),
        },
        FindKind {
            group: NAMED_PLACES,
            word: "named-place",
            label: sentence!("Named place"),
        },
        FindKind {
            group: Group::Maps,
            word: "map",
            label: sentence!("Map"),
        },
    ]
}

/// The top of the tallest box of entities that holds the column at `x`, `y`: the height a place with none is looked at.
fn top_at(index: &WorldIndex, x: f32, y: f32) -> Option<f32> {
    let tops = index.maps.iter().filter_map(|map| {
        let (low, high) = map.boxes().entities;
        let holds = low.x <= x && x <= high.x && low.y <= y && y <= high.y;
        let narrow = (high.x - low.x).max(high.y - low.y) <= WIDEST_BOX;
        (holds && narrow && high.z.is_finite()).then_some(high.z)
    });
    tops.reduce(f32::max)
}

/// How a name answers `text`, in lower case: the name itself first, then one that begins with it, then one that holds it.
fn rank(name: &str, text: &str) -> Option<u8> {
    let name = name.to_lowercase();
    match name.find(text)? {
        0 if name.len() == text.len() => Some(0),
        0 => Some(1),
        _ => Some(2),
    }
}

/// What `ask` finds in `index`, each name the one `name_of` gives a hash; an error where what was typed has the shape of a place or a hash and is neither.
pub fn find(
    index: &WorldIndex,
    name_of: &dyn Fn(u32) -> Option<String>,
    ask: &FindAsk,
) -> Result<FindAnswer, WorldError> {
    let mut answer = FindAnswer::default();
    let Asked::Typed(text) = &ask.what else {
        // The index holds no row of what a map places.
        return Ok(answer);
    };
    let pasted = read_pasted(text).map_err(|why| WorldError::Asked(why.to_string()))?;
    let (text, hash) = match pasted {
        Pasted::Place(place) => {
            let row = place_row(&place, top_at(index, place.x, place.y));
            answer.push(FindGroup::cut(Group::Places, vec![row], ask.most.max(1)));
            return Ok(answer);
        }
        Pasted::Hash(hash) => (String::new(), Some(hash)),
        Pasted::Text(text) => (text.to_lowercase(), None),
    };
    let answers = |named: &Option<String>, number: u32| match (hash, named) {
        (Some(hash), _) => (hash == number).then_some(0),
        (None, Some(name)) if !text.is_empty() => rank(name, &text),
        _ => None,
    };
    let unnamed = |number: u32| format!("hash_{number:08X}");
    let back = |span: f32| (span * 0.75).clamp(BACK.0, BACK.1);

    let mut places: Vec<(u8, String, FindRow)> = Vec::new();
    for (place, outline) in index.places() {
        // A place is called by its label where the vocabulary names it, else by its own name.
        let label = (place.label != 0).then(|| name_of(place.label)).flatten();
        let named = label.or_else(|| name_of(place.name));
        let by_name = answers(&named, place.name);
        let by_label = answers(&named, place.label).filter(|_| place.label != 0);
        let Some(rank) = by_name.into_iter().chain(by_label).min() else {
            continue;
        };
        let count = outline.len().max(1) as f32;
        let middle = outline.iter().fold([0.0f32; 2], |sum, point| {
            [sum[0] + point[0] / count, sum[1] + point[1] / count]
        });
        let height = top_at(index, middle[0], middle[1]).unwrap_or(0.0);
        let look = Look {
            at: Vec3::new(middle[0], middle[1], height),
            back: back(place.area.max(0.0).sqrt()),
        };
        let name = named.unwrap_or_else(|| unnamed(place.name));
        let row = FindRow {
            found: Found::Own {
                name: name.clone(),
                detail: format!("0x{:08X}", place.name),
            },
            look: Some(look).filter(Look::sound),
        };
        places.push((rank, name, row));
    }
    // Best first, and a tie by name, so that the list is the same every run.
    places.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let rows = places.into_iter().map(|(_, _, row)| row).collect();
    answer.push(FindGroup::cut(NAMED_PLACES, rows, ask.most));

    let mut maps: Vec<(u8, String, FindRow)> = Vec::new();
    for map in &index.maps {
        let named = name_of(map.name);
        let Some(rank) = answers(&named, map.name) else {
            continue;
        };
        let (low, high) = map.boxes().entities;
        let boxed = low.is_finite() && high.is_finite() && low.cmple(high).all();
        let look = boxed.then(|| Look {
            at: (low + high) * 0.5,
            back: back(low.distance(high)),
        });
        let name = named.unwrap_or_else(|| unnamed(map.name));
        let archive = index.archives.get(map.archive as usize);
        let row = FindRow {
            found: Found::Map {
                hash: u64::from(map.name),
                name: name.clone(),
                file: archive.map_or_else(String::new, |path| path.display().to_string()),
                span: boxed.then_some((low, high)),
            },
            look: look.filter(Look::sound),
        };
        maps.push((rank, name, row));
    }
    maps.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let rows = maps.into_iter().map(|(_, _, row)| row).collect();
    answer.push(FindGroup::cut(Group::Maps, rows, ask.most));
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use or_io::gta6::world_state::Place;

    use super::*;
    use crate::index::MapRow;

    const DOWNTOWN: u32 = 0x00D0_0001;
    const DOCKS: u32 = 0x00D0_0002;
    const BEACH: u32 = 0x00B0_0001;
    const BEACH_LABEL: u32 = 0x00B0_0002;
    const NAMELESS: u32 = 0x00FF_0001;

    fn map(name: u32, low: [f32; 3], high: [f32; 3]) -> MapRow {
        let mut boxes = [0.0; 12];
        boxes[..3].copy_from_slice(&low);
        boxes[3..6].copy_from_slice(&high);
        boxes[6..9].copy_from_slice(&low);
        boxes[9..].copy_from_slice(&high);
        MapRow {
            archive: 0,
            name,
            block: 0,
            flags: 0,
            content_flags: 0,
            held: 0,
            parents_from: 0,
            parents_len: 0,
            group: 0,
            modes: 1,
            offset: u64::from(name),
            boxes,
        }
    }

    /// A world of three maps, one of them unnamed, and a square the world-state data outlines over the first.
    fn world() -> WorldIndex {
        let mut index = crate::index::tests_support::index_with(
            vec![PathBuf::from("levels.rpf")],
            &[],
            vec![
                map(DOWNTOWN, [0.0, 0.0, 0.0], [100.0, 100.0, 40.0]),
                map(DOCKS, [1000.0, 0.0, 0.0], [1100.0, 200.0, 10.0]),
                map(NAMELESS, [5000.0, 0.0, 0.0], [5100.0, 100.0, 10.0]),
            ],
            Vec::new(),
        );
        index.lay_places(vec![Place {
            name: BEACH,
            label: BEACH_LABEL,
            kind: 0,
            outline: vec![[0.0, 0.0], [80.0, 0.0], [80.0, 80.0], [0.0, 80.0]],
        }]);
        index
    }

    fn name_of(hash: u32) -> Option<String> {
        let name = match hash {
            DOWNTOWN => "dn_downtown_01",
            DOCKS => "po_docks_02",
            BEACH => "region_beach",
            BEACH_LABEL => "Vice Beach",
            _ => return None,
        };
        Some(name.to_owned())
    }

    fn typed(text: &str, most: usize) -> FindAnswer {
        let ask = FindAsk {
            what: Asked::Typed(text.to_owned()),
            near: None,
            most,
        };
        find(&world(), &name_of, &ask).expect("the text is read")
    }

    fn names(answer: &FindAnswer, group: Group) -> Vec<String> {
        let rows = answer.group(group).map_or(&[][..], |held| &held.rows);
        let name = |row: &FindRow| match &row.found {
            Found::Map { name, .. } | Found::Own { name, .. } => name.clone(),
            other => format!("{other:?}"),
        };
        rows.iter().map(name).collect()
    }

    #[test]
    fn a_map_is_found_by_a_part_of_its_name_and_by_its_hash_and_looked_at_in_the_middle_of_its_box()
    {
        let found = typed("DOCK", 8);
        assert_eq!(names(&found, Group::Maps), ["po_docks_02"]);
        let row = &found.group(Group::Maps).expect("a map").rows[0];
        let Found::Map {
            hash, file, span, ..
        } = &row.found
        else {
            panic!("a map's row");
        };
        assert_eq!((*hash, file.as_str()), (u64::from(DOCKS), "levels.rpf"));
        let (low, high) = span.expect("its box");
        assert_eq!(row.look.map(|look| look.at), Some((low + high) * 0.5));
        // A map the vocabulary does not name is found by its hash, typed as a tool writes it, and by nothing else.
        let hashed = typed(&format!("0x{NAMELESS:08X}"), 8);
        assert_eq!(
            names(&hashed, Group::Maps),
            [format!("hash_{NAMELESS:08X}")]
        );
        assert!(typed("hash_", 8).groups.is_empty());
        // Both named maps hold an underscore and a digit: the name that begins with the text comes first.
        assert_eq!(
            names(&typed("d", 8), Group::Maps),
            ["dn_downtown_01", "po_docks_02"]
        );
        let cut = typed("_0", 1);
        let cut = cut.group(Group::Maps).expect("maps");
        assert_eq!((cut.rows.len(), cut.left_out), (1, 1));
    }

    #[test]
    fn a_place_the_world_state_data_names_is_found_by_its_label_and_looked_at_over_what_stands_there(
    ) {
        let found = typed("beach", 8);
        assert_eq!(names(&found, NAMED_PLACES), ["Vice Beach"]);
        let row = &found.group(NAMED_PLACES).expect("a place").rows[0];
        // The middle of its outline, at the top of the box of the map that holds it.
        assert_eq!(
            row.look.map(|look| look.at),
            Some(Vec3::new(40.0, 40.0, 40.0))
        );
        // By the hash of its own name too, under its label.
        assert_eq!(
            names(&typed(&format!("0x{BEACH:08X}"), 8), NAMED_PLACES),
            ["Vice Beach"]
        );
        assert!(found.group(Group::Models).is_none() && found.group(Group::Placed).is_none());
        let stated: Vec<Group> = kinds().iter().map(|kind| kind.group).collect();
        assert!(found.groups.iter().all(|held| stated.contains(&held.group)));
    }

    #[test]
    fn coordinates_are_a_place_and_the_placements_of_a_model_are_nothing_the_index_states() {
        let found = typed("vector3(10.5, 20.0, 3.0)", 8);
        let [group] = &found.groups[..] else {
            panic!("a place alone: {found:?}");
        };
        assert_eq!(group.group, Group::Places);
        assert_eq!(
            group.rows[0].look.map(|look| look.at),
            Some(Vec3::new(10.5, 20.0, 3.0))
        );
        // Two numbers are looked at over the box that holds their column, and nowhere where none does.
        let flat = &typed("10, 20", 8).groups[0].rows[0];
        assert_eq!(flat.look.map(|look| look.at.z), Some(40.0));
        assert_eq!(typed("-9000, -9000", 8).groups[0].rows[0].look, None);
        let ask = FindAsk {
            what: Asked::PlacedOf(7),
            near: None,
            most: 8,
        };
        assert_eq!(
            find(&world(), &name_of, &ask).map(|a| a.groups.len()).ok(),
            Some(0)
        );
        let refused = FindAsk {
            what: Asked::Typed("vector3(1e39, 0, 0)".to_owned()),
            ..ask
        };
        assert!(matches!(
            find(&world(), &name_of, &refused),
            Err(WorldError::Asked(_))
        ));
    }
}

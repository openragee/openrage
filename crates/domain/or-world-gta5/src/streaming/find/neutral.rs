//! GTA V's find as the world contract asks it: what [`find`](super::find) answers a text with, and
//! the placements of one model, as the rows every title gives.
//!
//! ⚠ A text opens no map file: how often a model is placed is what the world index counted of each
//! map. The placements of a model open the maps that place it and no other, twice: once for where
//! each stands, and once, within a budget, for what only its map states of those listed.

use std::collections::HashMap;

use or_io::NameIndex;
use or_world::contract::WorldError;
use or_world::find::{
    place_row, seen_from, Asked as What, FindAnswer, FindAsk, FindGroup, FindKind, FindRow,
    Found as Row, Group, Look,
};
use or_world::place::PastedPlace;
use or_world::sentence;

use super::{
    answering, find, names_of, placements_of, Asked, Budget, Detail, GroundFound, Install,
    MapFound, SearchNames,
};
use crate::catalogue::Catalogue;
use crate::placement::PlacementIndex;
use crate::world_collision::WorldCollision;
use crate::world_index::{parse, WorldIndex, WorldSource};
use crate::MapData;

/// The bytes of map files read to say what only its map states of each placement listed.
const MAPS_BUDGET: u64 = 64 << 20;
/// The bytes of colliders the ground of one place may hold.
const COLLISION_BUDGET: u64 = 256 << 20;
/// The nearest and the furthest a map's box is looked at from, in metres.
const MAP_BACK: (f32, f32) = (20.0, 3000.0);

/// The groups GTA V's find answers in.
pub fn kinds() -> Vec<FindKind> {
    vec![
        FindKind {
            group: Group::Places,
            word: "place",
            label: sentence!("Place"),
        },
        FindKind {
            group: Group::Models,
            word: "model",
            label: sentence!("Model"),
        },
        FindKind {
            group: Group::Placed,
            word: "placed",
            label: sentence!("Placed object"),
        },
        FindKind {
            group: Group::Maps,
            word: "map",
            label: sentence!("Map"),
        },
    ]
}

/// What a find reads of a linked mount once and keeps: its files by name, the names its entries state, and each model's maps.
pub(crate) struct Kept {
    catalogue: Catalogue,
    names: NameIndex,
    search: SearchNames,
    /// How often each archetype is placed, and each map that places it by its place among the index's maps.
    placed: HashMap<u32, (usize, Vec<u32>)>,
}

impl Kept {
    pub(crate) fn of(world: &WorldIndex, source: &dyn WorldSource) -> Self {
        let (catalogue, names) = names_of(source);
        let search = SearchNames::new(world, &names);
        let mut placed: HashMap<u32, (usize, Vec<u32>)> = HashMap::new();
        for (at, map) in (0u32..).zip(world.maps()) {
            for (archetype, count) in &map.placed {
                let (total, maps) = placed.entry(*archetype).or_default();
                *total += *count as usize;
                maps.push(at);
            }
        }
        Self {
            catalogue,
            names,
            search,
            placed,
        }
    }
}

fn map_row(map: &MapFound) -> FindRow {
    let look = map
        .extents
        .zip(map.centre)
        .map(|((min, max), centre)| Look {
            at: centre,
            back: (min.distance(max) * 0.75).clamp(MAP_BACK.0, MAP_BACK.1),
        });
    FindRow {
        found: Row::Map {
            hash: u64::from(map.hash),
            name: map.name.clone(),
            file: map.logical.clone(),
            span: map.extents,
        },
        look: look.filter(Look::sound),
    }
}

/// The placements of `model`: the maps that place it read for where each stands, then those listed for what their map states.
fn placed_of(
    world: &WorldIndex,
    source: &dyn WorldSource,
    kept: &Kept,
    model: u32,
    ask: &FindAsk,
) -> FindGroup {
    let mut placements = PlacementIndex::watching([model]);
    let maps = kept.placed.get(&model).map_or(&[][..], |(_, maps)| maps);
    for map in maps.iter().filter_map(|at| world.maps().get(*at as usize)) {
        let root = (source.open(map.archive, &map.logical)).and_then(|bytes| parse(&bytes));
        if let Some(data) = root.as_ref().and_then(MapData::new) {
            placements.add(&data);
        }
    }
    let install = Install {
        world,
        catalogue: &kept.catalogue,
        names: &kept.names,
        search: &kept.search,
        placements: &placements,
    };
    let budget = Budget {
        placements: ask.most,
        bytes: MAPS_BUDGET,
    };
    let found = placements_of(model, &install, source, ask.near, &budget);
    let model_name = super::name_of(&kept.names, model);
    let radius = world.archetype(model).map_or(0.0, |of| of.sphere.1);
    let rows = found.listed.iter().map(|placement| {
        let address = match (&placement.logical, placement.detail) {
            (Some(logical), Detail::Entity { index, guid, .. }) => {
                Some(crate::named::address(logical, index, guid))
            }
            _ => None,
        };
        let look = placement.position.map(|at| Look {
            at,
            back: seen_from(radius),
        });
        FindRow {
            found: Row::Placed {
                model: u64::from(model),
                model_name: model_name.clone(),
                file: (placement.logical.clone())
                    .unwrap_or_else(|| format!("0x{:08X}", placement.map)),
                address,
                heading: placement.heading(),
            },
            look: look.filter(Look::sound),
        }
    });
    FindGroup {
        group: Group::Placed,
        rows: rows.collect(),
        left_out: found.known - found.listed.len(),
    }
}

/// What `ask` finds in `world`, read through `source`, with what `kept` holds of it.
pub(crate) fn ask(
    world: &WorldIndex,
    source: &dyn WorldSource,
    kept: &Kept,
    ask: &FindAsk,
) -> Result<FindAnswer, WorldError> {
    let mut answer = FindAnswer::default();
    let text = match &ask.what {
        What::PlacedOf(model) => {
            // A GTA V archetype is named by 32 bits: a wider number names none.
            if let Ok(model) = u32::try_from(*model) {
                answer.push(placed_of(world, source, kept, model, ask));
            }
            return Ok(answer);
        }
        What::Typed(text) => text,
    };
    // ⚠ No placement is handed to the question: it would walk every map for them.
    let none = PlacementIndex::watching([]);
    let install = Install {
        world,
        catalogue: &kept.catalogue,
        names: &kept.names,
        search: &kept.search,
        placements: &none,
    };
    let asked = Asked {
        near: None,
        limit: ask.most,
    };
    let mut collision = WorldCollision::new(world, source, COLLISION_BUDGET);
    let found = find(text, &install, &asked, Some(&mut collision))
        .map_err(|why| WorldError::Asked(why.to_string()))?;
    let (mut more_models, mut more_maps) = (0, 0);
    if found.more_models || found.more_maps {
        let (models, maps) = answering(text, world, &kept.search);
        more_models = models.saturating_sub(found.models.len());
        more_maps = maps.saturating_sub(found.maps.len());
    }
    if let Some(place) = &found.place {
        let ground = match place.ground {
            GroundFound::At { height, .. } => Some(height),
            GroundFound::Nothing | GroundFound::Unasked => None,
        };
        let typed = PastedPlace {
            x: place.x,
            y: place.y,
            z: place.z,
            heading: place.heading,
        };
        answer.push(FindGroup::cut(
            Group::Places,
            vec![place_row(&typed, ground)],
            ask.most.max(1),
        ));
        // The maps that stream there, which is what a person at that place edits.
        let there = place.maps.iter().filter_map(|file| {
            let map = world.map(or_io::string_hash(file.name.as_bytes()))?;
            Some(map_row(&super::map_found(map, super::Rank::Exact)))
        });
        more_maps = place.maps_held.saturating_sub(place.maps.len());
        answer.push(FindGroup {
            group: Group::Maps,
            rows: there.collect(),
            left_out: more_maps,
        });
        return Ok(answer);
    }
    let models = found.models.iter().map(|model| FindRow {
        found: Row::Model {
            hash: u64::from(model.hash),
            name: model.name.clone(),
            placed: Some(kept.placed.get(&model.hash).map_or(0, |(count, _)| *count)),
        },
        look: None,
    });
    answer.push(FindGroup {
        group: Group::Models,
        rows: models.collect(),
        left_out: more_models,
    });
    answer.push(FindGroup {
        group: Group::Maps,
        rows: found.maps.iter().map(map_row).collect(),
        left_out: more_maps,
    });
    Ok(answer)
}

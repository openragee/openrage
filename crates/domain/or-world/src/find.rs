//! Finding in an opened world: what a person typed, or the placements of one model, answered as
//! rows of plain data in groups, best first, each row with where to look where it has a place.
//!
//! ⚠ A group is cut at the count asked and says how many rows it left out: a screen that lists an
//! answer never lists a group whole without saying so.
//!
//! ⚠ A question may open files, so it is asked off the thread that draws.

use glam::Vec3;

use crate::place::PastedPlace;
use crate::sentence::Sentence;

/// How far from a place a person typed the camera is put to look at it, in metres.
pub const PLACE_BACK: f32 = 30.0;

/// What the rows of a group are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    /// The text read as a place.
    Places,
    Models,
    /// The objects the maps place.
    Placed,
    Maps,
    /// A kind of the title's own, by the title's number of it.
    Own(u32),
}

/// One group a world's find answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindKind {
    pub group: Group,
    /// What a command line names it by, which never changes.
    pub word: &'static str,
    pub label: Sentence,
}

/// What is asked.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// What a person typed: a place, a hash or a part of a name.
    Typed(String),
    /// The placements of the model of this hash, as a row of [`Group::Models`] states it.
    PlacedOf(u64),
}

/// One question.
#[derive(Debug, Clone, PartialEq)]
pub struct FindAsk {
    pub what: Asked,
    /// Where the view stands, in metres: placements are listed nearest it first.
    pub near: Option<Vec3>,
    /// The most rows of each group.
    pub most: usize,
}

/// Where to look at what a row found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub at: Vec3,
    /// How far to stand back from it, in metres.
    pub back: f32,
}

impl Look {
    /// Whether it is a place a camera can be put before: finite, and stood back from.
    pub fn sound(&self) -> bool {
        self.at.is_finite() && self.back.is_finite() && self.back > 0.0
    }

    /// Where a camera that looks along the unit vector `forward` stands to look at it.
    pub fn eye(&self, forward: Vec3) -> Vec3 {
        self.at - forward * self.back
    }
}

/// How far from a thing of radius `radius` to stand back to see it whole in a field of view of 60 degrees, in metres, and never nearer than a prop is seen whole from.
pub fn seen_from(radius: f32) -> f32 {
    match radius.is_finite() {
        true => (radius * 2.2).max(6.0),
        false => 6.0,
    }
}

/// What a row found.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    /// The place typed, as it was typed.
    Place(PastedPlace),
    Model {
        hash: u64,
        /// `None` where the title knows no name for the hash.
        name: Option<String>,
        /// How many times the maps place it; `None` where the world states no placement.
        placed: Option<usize>,
    },
    Placed {
        model: u64,
        model_name: Option<String>,
        /// The map file that places it, by the title's own name of the file.
        file: String,
        /// What an edit and a pick name it by; `None` for what the title names no node of.
        address: Option<String>,
        /// Degrees about the upright, where the title states one.
        heading: Option<f32>,
    },
    Map {
        hash: u64,
        name: String,
        /// The file of the map, by the title's own name of the file; empty where it states none.
        file: String,
        /// The least and the greatest corner of its box, where it states one.
        span: Option<(Vec3, Vec3)>,
    },
    /// A row of a kind of the title's own.
    Own { name: String, detail: String },
}

/// One row of an answer.
#[derive(Debug, Clone, PartialEq)]
pub struct FindRow {
    pub found: Found,
    /// `None` for what has no place.
    pub look: Option<Look>,
}

/// The rows of one group.
#[derive(Debug, Clone, PartialEq)]
pub struct FindGroup {
    pub group: Group,
    /// Best first.
    pub rows: Vec<FindRow>,
    /// How many more answer, none better than the last row given.
    pub left_out: usize,
}

impl FindGroup {
    /// The first `most` of `rows`, which hold every row that answers, with the count of the rest.
    pub fn cut(group: Group, mut rows: Vec<FindRow>, most: usize) -> Self {
        let left_out = rows.len().saturating_sub(most);
        rows.truncate(most);
        Self {
            group,
            rows,
            left_out,
        }
    }
}

/// The answer to one question: a group for each kind that answered, in the order a screen lists them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FindAnswer {
    pub groups: Vec<FindGroup>,
}

impl FindAnswer {
    /// The group `group`, where it answered.
    pub fn group(&self, group: Group) -> Option<&FindGroup> {
        self.groups.iter().find(|held| held.group == group)
    }

    /// Every row, in the order a screen lists them, each with its group.
    pub fn rows(&self) -> impl Iterator<Item = (Group, &FindRow)> {
        (self.groups.iter()).flat_map(|held| held.rows.iter().map(move |row| (held.group, row)))
    }

    /// Add `group` where it holds a row or left one out.
    pub fn push(&mut self, group: FindGroup) {
        if !group.rows.is_empty() || group.left_out > 0 {
            self.groups.push(group);
        }
    }
}

/// The row of the place `place`, looked at where it states a height or `ground` gives one.
pub fn place_row(place: &PastedPlace, ground: Option<f32>) -> FindRow {
    let look = place.z.or(ground).map(|z| Look {
        at: Vec3::new(place.x, place.y, z),
        back: PLACE_BACK,
    });
    FindRow {
        found: Found::Place(*place),
        look: look.filter(Look::sound),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str) -> FindRow {
        FindRow {
            found: Found::Own {
                name: name.to_owned(),
                detail: String::new(),
            },
            look: None,
        }
    }

    #[test]
    fn a_group_is_cut_at_its_count_and_counts_what_it_left_out() {
        let rows = vec![row("a"), row("b"), row("c")];
        let cut = FindGroup::cut(Group::Own(1), rows.clone(), 2);
        assert_eq!((cut.rows.as_slice(), cut.left_out), (&rows[..2], 1));
        let whole = FindGroup::cut(Group::Own(1), rows.clone(), 3);
        assert_eq!((whole.rows.len(), whole.left_out), (3, 0));
        let mut answer = FindAnswer::default();
        answer.push(FindGroup::cut(Group::Maps, Vec::new(), 5));
        answer.push(FindGroup::cut(Group::Own(1), rows, 0));
        let groups: Vec<Group> = answer.groups.iter().map(|group| group.group).collect();
        assert_eq!(groups, [Group::Own(1)], "a group with no row is not listed");
        assert_eq!(answer.group(Group::Own(1)).map(|g| g.left_out), Some(3));
    }

    #[test]
    fn a_place_is_looked_at_where_it_has_a_height_and_a_camera_stands_back_along_its_view() {
        let flat = PastedPlace {
            x: 10.0,
            y: 20.0,
            z: None,
            heading: None,
        };
        assert_eq!(place_row(&flat, None).look, None);
        let grounded = place_row(&flat, Some(7.0))
            .look
            .expect("the ground's height");
        assert_eq!(grounded.at, Vec3::new(10.0, 20.0, 7.0));
        let typed = PastedPlace {
            z: Some(3.0),
            ..flat
        };
        let look = place_row(&typed, Some(7.0)).look.expect("the height typed");
        assert_eq!(look.at.z, 3.0, "the height typed, not the ground's");
        assert_eq!(look.eye(Vec3::Y), Vec3::new(10.0, 20.0 - PLACE_BACK, 3.0));
        assert_eq!(seen_from(10.0), 22.0);
        assert_eq!(seen_from(0.1), 6.0);
        assert_eq!(seen_from(f32::NAN), 6.0);
    }
}

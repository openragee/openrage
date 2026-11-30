//! The layers of what a world holds and a frame does not draw: a title states the layers it has,
//! and answers what there is of the layers asked within a radius of a place, as shapes a screen
//! draws and a pointer picks, each with the category it is coloured by and the address it is
//! named by.
//!
//! ⚠ An answer is cut a layer at a count, nearest first, and says how many it left out: a screen
//! that draws an answer never draws a layer whole without saying so.

use std::collections::HashMap;

use glam::{Quat, Vec3};

use crate::sentence::Sentence;

/// A layer by the title's number of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerId(pub u32);

/// The kind of shape the items of a layer are: most of them, where a layer holds more kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Figure {
    Point,
    Segment,
    Box,
    Polygon,
    Sphere,
}

/// One layer a title states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerKind {
    pub id: LayerId,
    /// What a command line and a kept choice name it by, which never changes.
    pub word: &'static str,
    pub label: Sentence,
    pub figure: Figure,
    /// The radius it is asked at where a person chose none, in metres.
    pub radius: u32,
    /// The most items one answer holds of it.
    pub most: usize,
}

/// A set of layers a title names after a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerPreset {
    pub id: u32,
    pub label: Sentence,
    pub layers: Vec<LayerId>,
}

/// One item of a layer, in the world.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// A place, and the unit vector it faces where it faces one.
    Point {
        at: Vec3,
        facing: Option<Vec3>,
    },
    Segment {
        from: Vec3,
        to: Vec3,
    },
    /// A box by its centre, its half sizes along its own axes, and its turn.
    Box {
        centre: Vec3,
        half: Vec3,
        turn: Quat,
    },
    /// A flat convex polygon by its corners in order, three at the least.
    Polygon(Vec<Vec3>),
    Sphere {
        centre: Vec3,
        radius: f32,
    },
}

fn closest_on_segment(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let along = b - a;
    let length = along.length_squared();
    if length <= f32::EPSILON {
        return a;
    }
    a + along * ((p - a).dot(along) / length).clamp(0.0, 1.0)
}

/// How far `p` is from the triangle `a`, `b`, `c`.
fn triangle_distance(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f32 {
    let normal = (b - a).cross(c - a);
    let edges = [(a, b), (b, c), (c, a)];
    // Inside the prism over the triangle the nearest point is on its plane, and else on an edge.
    let inside = normal.length_squared() > f32::EPSILON
        && (edges.iter()).all(|(from, to)| (*to - *from).cross(p - *from).dot(normal) >= 0.0);
    if inside {
        return ((p - a).dot(normal) / normal.length()).abs();
    }
    let edge = |(from, to): &(Vec3, Vec3)| (closest_on_segment(p, *from, *to) - p).length();
    edges.iter().map(edge).fold(f32::MAX, f32::min)
}

impl Shape {
    /// The kind of shape it is.
    pub fn figure(&self) -> Figure {
        match self {
            Self::Point { .. } => Figure::Point,
            Self::Segment { .. } => Figure::Segment,
            Self::Box { .. } => Figure::Box,
            Self::Polygon(_) => Figure::Polygon,
            Self::Sphere { .. } => Figure::Sphere,
        }
    }

    /// Whether every number of it is one, a size is not below nought, a polygon has three corners and a facing is a unit vector.
    pub fn sound(&self) -> bool {
        match self {
            Self::Point { at, facing } => {
                at.is_finite()
                    && facing.is_none_or(|f| f.is_finite() && (f.length() - 1.0).abs() <= 1e-3)
            }
            Self::Segment { from, to } => from.is_finite() && to.is_finite(),
            Self::Box { centre, half, turn } => {
                centre.is_finite()
                    && half.is_finite()
                    && half.cmpge(Vec3::ZERO).all()
                    && turn.is_finite()
                    && (turn.length() - 1.0).abs() <= 1e-3
            }
            Self::Polygon(corners) => {
                corners.len() >= 3 && corners.iter().all(|corner| corner.is_finite())
            }
            Self::Sphere { centre, radius } => {
                centre.is_finite() && radius.is_finite() && *radius >= 0.0
            }
        }
    }

    /// How far `p` is from the nearest of it, in metres; 0 inside a box or a sphere.
    pub fn distance(&self, p: Vec3) -> f32 {
        match self {
            Self::Point { at, .. } => (*at - p).length(),
            Self::Segment { from, to } => (closest_on_segment(p, *from, *to) - p).length(),
            Self::Box { centre, half, turn } => {
                let own = turn.inverse() * (p - *centre);
                (own.abs() - *half).max(Vec3::ZERO).length()
            }
            Self::Polygon(corners) => {
                let Some((first, rest)) = corners.split_first() else {
                    return f32::MAX;
                };
                let fan = rest.windows(2);
                fan.map(|pair| triangle_distance(p, *first, pair[0], pair[1]))
                    .fold(f32::MAX, f32::min)
            }
            Self::Sphere { centre, radius } => ((*centre - p).length() - radius).max(0.0),
        }
    }

    /// Where a label and a marker of it stand: a point's place, a segment's middle, the centre of the rest.
    pub fn anchor(&self) -> Vec3 {
        match self {
            Self::Point { at, .. } => *at,
            Self::Segment { from, to } => (*from + *to) * 0.5,
            Self::Box { centre, .. } | Self::Sphere { centre, .. } => *centre,
            Self::Polygon(corners) => {
                corners.iter().copied().sum::<Vec3>() / corners.len().max(1) as f32
            }
        }
    }

    /// The lines that draw it, pushed to `out`: a segment itself, the edges of a box and of a polygon, three rings of a sphere, and nothing for a point, which a screen marks at its place.
    pub fn lines(&self, out: &mut Vec<[Vec3; 2]>) {
        match self {
            Self::Point { .. } => {}
            Self::Segment { from, to } => out.push([*from, *to]),
            Self::Box { centre, half, turn } => {
                let corner = |i: usize| {
                    let sign = |bit: usize| if i >> bit & 1 == 1 { 1.0 } else { -1.0 };
                    *centre + *turn * (*half * Vec3::new(sign(0), sign(1), sign(2)))
                };
                for i in 0..8usize {
                    for bit in 0..3 {
                        if i >> bit & 1 == 0 {
                            out.push([corner(i), corner(i | 1 << bit)]);
                        }
                    }
                }
            }
            Self::Polygon(corners) => {
                for (at, corner) in corners.iter().enumerate() {
                    out.push([*corner, corners[(at + 1) % corners.len()]]);
                }
            }
            Self::Sphere { centre, radius } => {
                const STEPS: usize = 16;
                for (u, v) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
                    let at = |step: usize| {
                        let turn = step as f32 / STEPS as f32 * std::f32::consts::TAU;
                        *centre + (u * turn.cos() + v * turn.sin()) * *radius
                    };
                    out.extend((0..STEPS).map(|step| [at(step), at(step + 1)]));
                }
            }
        }
    }
}

/// One layer asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerAsk {
    pub layer: LayerId,
    /// Metres.
    pub radius: f32,
    /// Fewer items than the layer's own count, where a caller wants fewer.
    pub most: Option<usize>,
}

/// One item of an answer.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerItem {
    pub shape: Shape,
    /// What a screen colours it by, as a place in [`LayersAnswer::categories`].
    pub category: u32,
    /// The file that states it, as a place in [`LayersAnswer::files`].
    pub file: u32,
    /// Its place among what that file states of the layer.
    pub place: u32,
    /// Which piece of that place it is, where a place holds several.
    pub part: Option<u32>,
    /// Metres from the place asked to the nearest of it.
    pub distance: f32,
}

/// What there is of one layer within its radius.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerAnswer {
    pub layer: LayerId,
    pub radius: f32,
    /// The count the answer was cut at.
    pub most: usize,
    /// Nearest first.
    pub items: Vec<LayerItem>,
    /// How many more lie within the radius, none nearer than the last item given.
    pub left_out: usize,
    /// How many the files state within reach that came to no sound shape, and were given as none.
    pub unsound: usize,
}

/// The answer to one question.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LayersAnswer {
    /// One answer a layer asked, in the order asked.
    pub layers: Vec<LayerAnswer>,
    /// The categories the items name, in the title's own words.
    pub categories: Vec<String>,
    /// The files the items name, by the title's own name of each.
    pub files: Vec<String>,
    /// Each file opened to answer, in the order opened.
    pub opened: Vec<String>,
    /// How many files the answer took from what an earlier answer read.
    pub reused: usize,
    /// Each file that did not read, with why.
    pub unread: Vec<(String, String)>,
}

impl LayersAnswer {
    /// The address of `item` of the layer whose word is `word`: the layer, the file and the place, as one line.
    pub fn address(&self, word: &str, item: &LayerItem) -> String {
        let file = self
            .files
            .get(item.file as usize)
            .map_or("", String::as_str);
        match item.part {
            Some(part) => format!("{word}@{file}#{}.{part}", item.place),
            None => format!("{word}@{file}#{}", item.place),
        }
    }

    /// The category of `item`, in the title's own words.
    pub fn category(&self, item: &LayerItem) -> &str {
        (self.categories.get(item.category as usize)).map_or("", String::as_str)
    }
}

/// Words given a number each, the same word the same number: the categories and the files of an answer.
#[derive(Debug, Default)]
pub struct Words {
    list: Vec<String>,
    places: HashMap<String, u32>,
}

impl Words {
    /// The number of `word`, given now where it had none.
    pub fn of(&mut self, word: &str) -> u32 {
        if let Some(place) = self.places.get(word) {
            return *place;
        }
        let place = self.list.len() as u32;
        self.list.push(word.to_owned());
        self.places.insert(word.to_owned(), place);
        place
    }

    /// The words, each at its number.
    pub fn into_list(self) -> Vec<String> {
        self.list
    }
}

/// The items found of one layer about a place, before the answer is cut.
#[derive(Debug)]
pub struct Gathered {
    at: Vec3,
    radius: f32,
    found: Vec<LayerItem>,
    unsound: usize,
}

impl Gathered {
    /// Nothing found yet within `radius` metres of `at`.
    pub fn about(at: Vec3, radius: f32) -> Self {
        Self {
            at,
            radius,
            found: Vec::new(),
            unsound: 0,
        }
    }

    /// Whether anything can be near: a place or a radius that is no number is near nothing.
    pub fn asks(&self) -> bool {
        self.at.is_finite() && self.radius.is_finite() && self.radius >= 0.0
    }

    pub fn at(&self) -> Vec3 {
        self.at
    }

    pub fn radius(&self) -> f32 {
        self.radius
    }

    /// Whether `point` is no further than the radius: asked before a shape is made of it.
    pub fn reaches(&self, point: Vec3) -> bool {
        point.distance_squared(self.at) <= self.radius * self.radius
    }

    /// Whether the box from `min` to `max` comes within the radius: asked before a file is opened.
    pub fn reaches_box(&self, min: Vec3, max: Vec3) -> bool {
        self.asks()
            && (min - self.at)
                .max(self.at - max)
                .max(Vec3::ZERO)
                .length_squared()
                <= self.radius * self.radius
    }

    /// Keep `shape` where it is sound and comes within the radius.
    pub fn take(&mut self, shape: Shape, category: u32, file: u32, place: u32, part: Option<u32>) {
        if !shape.sound() {
            self.unsound += 1;
            return;
        }
        let distance = shape.distance(self.at);
        if distance <= self.radius {
            self.found.push(LayerItem {
                shape,
                category,
                file,
                place,
                part,
                distance,
            });
        }
    }

    /// Count an item within reach that could be given no shape, such as a link whose far end is in a file not read.
    pub fn lose(&mut self) {
        self.unsound += 1;
    }

    /// The answer for `layer`, nearest first and cut at `most`.
    pub fn cut(mut self, layer: LayerId, most: usize) -> LayerAnswer {
        // Stable: two items as far stay in the order their files state them.
        (self.found).sort_by(|a, b| a.distance.total_cmp(&b.distance));
        let left_out = self.found.len().saturating_sub(most);
        self.found.truncate(most);
        LayerAnswer {
            layer,
            radius: self.radius,
            most,
            items: self.found,
            left_out,
            unsound: self.unsound,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32) -> Shape {
        Shape::Point {
            at: Vec3::new(x, 0.0, 0.0),
            facing: None,
        }
    }

    #[test]
    fn an_answer_is_cut_nearest_first_and_counts_what_it_left_out() {
        let mut gathered = Gathered::about(Vec3::ZERO, 10.0);
        for (place, x) in [7.0, 2.0, 11.0, 5.0, f32::NAN, 9.0].into_iter().enumerate() {
            gathered.take(point(x), 0, 0, place as u32, None);
        }
        let answer = gathered.cut(LayerId(3), 2);
        let places: Vec<u32> = answer.items.iter().map(|item| item.place).collect();
        assert_eq!(places, [1, 3], "the two nearest, the nearer first");
        assert_eq!(answer.left_out, 2, "7 m and 9 m are within and left out");
        assert_eq!(answer.unsound, 1, "the place that is no number");
        assert_eq!((answer.layer, answer.most), (LayerId(3), 2));
    }

    #[test]
    fn a_place_or_a_radius_that_is_no_number_is_near_nothing() {
        for (at, radius) in [(Vec3::NAN, 5.0), (Vec3::ZERO, f32::NAN), (Vec3::ZERO, -1.0)] {
            let mut gathered = Gathered::about(at, radius);
            assert!(!gathered.asks());
            assert!(!gathered.reaches_box(Vec3::splat(-1.0), Vec3::splat(1.0)));
            gathered.take(point(0.0), 0, 0, 0, None);
            assert!(gathered.cut(LayerId(0), 9).items.is_empty());
        }
    }

    #[test]
    fn each_shape_is_as_far_as_its_nearest_point() {
        let p = Vec3::new(0.0, 0.0, 3.0);
        let segment = Shape::Segment {
            from: Vec3::new(-1.0, 4.0, 3.0),
            to: Vec3::new(1.0, 4.0, 3.0),
        };
        assert!((segment.distance(p) - 4.0).abs() < 1e-5);
        // A box of half 1, 2, 3 turned a quarter about the upright: its long side runs along -X and X.
        let turned = Shape::Box {
            centre: Vec3::ZERO,
            half: Vec3::new(1.0, 2.0, 3.0),
            turn: Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        };
        assert!((turned.distance(Vec3::new(5.0, 0.0, 0.0)) - 3.0).abs() < 1e-4);
        assert!((turned.distance(Vec3::new(0.0, 5.0, 0.0)) - 4.0).abs() < 1e-4);
        assert_eq!(turned.distance(Vec3::new(1.5, 0.5, 2.0)), 0.0);
        let square = Shape::Polygon(vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ]);
        assert!((square.distance(Vec3::new(1.5, 0.5, 3.0)) - 3.0).abs() < 1e-5);
        assert!((square.distance(Vec3::new(5.0, 1.0, 0.0)) - 3.0).abs() < 1e-5);
        let ball = Shape::Sphere {
            centre: Vec3::ZERO,
            radius: 1.0,
        };
        assert!((ball.distance(p) - 2.0).abs() < 1e-5);
        assert_eq!(ball.distance(Vec3::splat(0.1)), 0.0);
    }

    #[test]
    fn a_turned_box_is_measured_and_drawn_the_way_it_is_turned_and_not_the_other() {
        // A third of a quarter turn: a turn the other way is another box, which a quarter turn of a box does not tell.
        let turn = Quat::from_rotation_z(std::f32::consts::FRAC_PI_6);
        let (centre, half) = (Vec3::new(10.0, 20.0, 30.0), Vec3::new(1.0, 2.0, 3.0));
        let turned = Shape::Box { centre, half, turn };
        // 6 m along the box's own y is 4 m past its face, and its own corner is on it.
        assert!((turned.distance(centre + turn * Vec3::new(0.0, 6.0, 0.0)) - 4.0).abs() < 1e-4);
        assert!(turned.distance(centre + turn * half) < 1e-4);
        let mut edges = Vec::new();
        turned.lines(&mut edges);
        let corner = centre + turn * half;
        let ends = || edges.iter().flatten();
        assert!(
            ends().any(|end| end.distance(corner) < 1e-4),
            "an edge ends at the box's own corner"
        );
        assert!(ends().all(|end| turned.distance(*end) < 1e-4));
    }

    #[test]
    fn a_shape_draws_as_its_edges_and_an_unsound_one_is_told() {
        let lines = |shape: &Shape| {
            let mut out = Vec::new();
            shape.lines(&mut out);
            out
        };
        let unit = Shape::Box {
            centre: Vec3::ZERO,
            half: Vec3::ONE,
            turn: Quat::IDENTITY,
        };
        let edges = lines(&unit);
        assert_eq!(edges.len(), 12);
        assert!(edges
            .iter()
            .all(|[a, b]| (a.distance(*b) - 2.0).abs() < 1e-6));
        let triangle = Shape::Polygon(vec![Vec3::ZERO, Vec3::X, Vec3::Y]);
        assert_eq!(
            lines(&triangle),
            [
                [Vec3::ZERO, Vec3::X],
                [Vec3::X, Vec3::Y],
                [Vec3::Y, Vec3::ZERO]
            ],
            "each corner to the next, and the last to the first"
        );
        let (centre, radius) = (Vec3::new(1.0, 2.0, 3.0), 2.5);
        let rings = lines(&Shape::Sphere { centre, radius });
        assert_eq!(rings.len(), 48, "three rings of sixteen");
        let on_it = |end: &Vec3| (end.distance(centre) - radius).abs() < 1e-4;
        assert!(rings.iter().flatten().all(on_it));
        // A ring closes: each line begins where the one before it ended.
        assert!(rings[..16]
            .windows(2)
            .all(|pair| pair[0][1].distance(pair[1][0]) < 1e-4));
        assert!(rings[15][1].distance(rings[0][0]) < 1e-4);
        assert!(lines(&point(1.0)).is_empty());
        assert!(triangle.sound() && unit.sound());
        assert!(!Shape::Polygon(vec![Vec3::ZERO, Vec3::X]).sound());
        let half_facing = Shape::Point {
            at: Vec3::ZERO,
            facing: Some(Vec3::X * 0.5),
        };
        assert!(!half_facing.sound());
        let inside_out = Shape::Box {
            centre: Vec3::ZERO,
            half: Vec3::new(1.0, -1.0, 1.0),
            turn: Quat::IDENTITY,
        };
        assert!(!inside_out.sound());
    }

    #[test]
    fn an_item_is_named_by_its_layer_its_file_and_its_place() {
        let mut files = Words::default();
        assert_eq!((files.of("a"), files.of("b"), files.of("a")), (0, 1, 0));
        let answer = LayersAnswer {
            files: files.into_list(),
            categories: vec!["road".into()],
            ..LayersAnswer::default()
        };
        let mut item = LayerItem {
            shape: point(0.0),
            category: 0,
            file: 1,
            place: 7,
            part: None,
            distance: 0.0,
        };
        assert_eq!(answer.address("posts", &item), "posts@b#7");
        item.part = Some(2);
        assert_eq!(answer.address("posts", &item), "posts@b#7.2");
        assert_eq!(answer.category(&item), "road");
    }
}

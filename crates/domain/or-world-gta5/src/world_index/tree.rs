//! A tree over boxes that answers which of them hold a point, testing the boxes near the point and
//! not every one.

use glam::Vec3;

/// The most boxes a leaf holds before it is split.
const LEAF: usize = 8;

#[derive(Debug, Clone, Copy)]
struct Item {
    min: Vec3,
    max: Vec3,
    id: u32,
}

#[derive(Debug, Clone, Copy)]
struct Node {
    min: Vec3,
    max: Vec3,
    /// The items of a leaf, as a range of `items`; empty for a node with children.
    items: (u32, u32),
    /// The two children, as places in `nodes`; `None` for a leaf.
    children: Option<(u32, u32)>,
}

/// Boxes, each with the caller's number, split by where their centres lie.
#[derive(Debug, Clone, Default)]
pub(crate) struct BoxTree {
    nodes: Vec<Node>,
    items: Vec<Item>,
}

/// Whether a tree takes the box: every corner a finite number, and no minimum past its maximum.
pub(crate) fn is_a_box(min: Vec3, max: Vec3) -> bool {
    min.is_finite() && max.is_finite() && min.cmple(max).all()
}

impl BoxTree {
    /// A tree over `boxes`, each `(min, max, id)`.
    ///
    /// ⚠ A box that [`is_a_box`] refuses is left out and answers no point: one infinite corner
    /// would grow every node above it.
    pub fn build(boxes: impl IntoIterator<Item = (Vec3, Vec3, u32)>) -> Self {
        let items: Vec<Item> = boxes
            .into_iter()
            .filter(|(min, max, _)| is_a_box(*min, *max))
            .map(|(min, max, id)| Item { min, max, id })
            .collect();
        let mut tree = Self {
            nodes: Vec::new(),
            items,
        };
        if !tree.items.is_empty() {
            let end = tree.items.len();
            tree.split(0, end);
        }
        tree
    }

    /// Make the node over `items[start..end]` and those below it; its place in `nodes`.
    fn split(&mut self, start: usize, end: usize) -> u32 {
        let slice = &self.items[start..end];
        let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for item in slice {
            min = min.min(item.min);
            max = max.max(item.max);
            let centre = (item.min + item.max) * 0.5;
            low = low.min(centre);
            high = high.max(centre);
        }
        let at = self.nodes.len();
        self.nodes.push(Node {
            min,
            max,
            items: (start as u32, end as u32),
            children: None,
        });
        if end - start <= LEAF {
            return at as u32;
        }
        let spread = high - low;
        let axis = if spread.x >= spread.y && spread.x >= spread.z {
            0
        } else if spread.y >= spread.z {
            1
        } else {
            2
        };
        // The median by count, so boxes that share a centre still part and the depth stays bounded.
        let middle = (end - start) / 2;
        self.items[start..end].select_nth_unstable_by(middle, |a, b| {
            let (a, b) = ((a.min + a.max)[axis], (b.min + b.max)[axis]);
            a.total_cmp(&b)
        });
        let left = self.split(start, start + middle);
        let right = self.split(start + middle, end);
        let node = &mut self.nodes[at];
        node.items = (0, 0);
        node.children = Some((left, right));
        at as u32
    }

    /// The numbers of the boxes that hold `at`, lowest first.
    pub fn holding(&self, at: Vec3) -> Vec<u32> {
        self.holding_counted(at).0
    }

    /// [`Self::holding`], and how many boxes were tested to answer it.
    pub fn holding_counted(&self, at: Vec3) -> (Vec<u32>, usize) {
        self.walk(|min, max| at.cmpge(min).all() && at.cmple(max).all())
    }

    /// The numbers of the boxes that come within `radius` metres of the upright line through `x` and `y`, at any height, lowest first.
    pub fn in_column(&self, x: f32, y: f32, radius: f32) -> Vec<u32> {
        self.in_column_counted(x, y, radius).0
    }

    /// [`Self::in_column`], and how many boxes were tested to answer it.
    pub fn in_column_counted(&self, x: f32, y: f32, radius: f32) -> (Vec<u32>, usize) {
        // ⚠ `max` passes over a NaN, which would put a line that is nowhere inside every box.
        if x.is_nan() || y.is_nan() || radius.is_nan() || radius < 0.0 {
            return (Vec::new(), 0);
        }
        self.walk(|min, max| {
            let out_x = (min.x - x).max(x - max.x).max(0.0);
            let out_y = (min.y - y).max(y - max.y).max(0.0);
            out_x * out_x + out_y * out_y <= radius * radius
        })
    }

    /// The numbers of the boxes `holds` takes, lowest first, and how many boxes were tested.
    ///
    /// ⚠ `holds` must take a node's box wherever it takes a box inside it.
    fn walk(&self, holds: impl Fn(Vec3, Vec3) -> bool) -> (Vec<u32>, usize) {
        let mut found = Vec::new();
        let mut tested = 0;
        let mut pending: Vec<u32> = Vec::new();
        if !self.nodes.is_empty() {
            pending.push(0);
        }
        while let Some(index) = pending.pop() {
            let node = &self.nodes[index as usize];
            if !holds(node.min, node.max) {
                continue;
            }
            match node.children {
                Some((left, right)) => pending.extend([left, right]),
                None => {
                    for item in &self.items[node.items.0 as usize..node.items.1 as usize] {
                        tested += 1;
                        if holds(item.min, item.max) {
                            found.push(item.id);
                        }
                    }
                }
            }
        }
        found.sort_unstable();
        (found, tested)
    }
}

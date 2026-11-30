//! A tree over boxes, split at the median of the longest axis, built once and walked by a ray or a box.

use glam::Vec3;

use crate::aabb::Aabb;

/// The most items a leaf holds.
const LEAF_ITEMS: usize = 4;

#[derive(Debug, Clone, Copy)]
struct Node {
    aabb: Aabb,
    /// A leaf's first slot of `order`.
    first: u32,
    /// A leaf's items; 0 for a node with two children, the first of which is the next node.
    count: u32,
    right: u32,
}

/// A tree over the boxes of a list of items.
#[derive(Debug, Clone, Default)]
pub(crate) struct Bvh {
    nodes: Vec<Node>,
    /// The items in leaf order.
    order: Vec<u32>,
}

impl Bvh {
    /// A tree over `boxes`, which a caller keeps to `u32::MAX` items.
    pub fn build(boxes: &[Aabb]) -> Self {
        let mut order: Vec<u32> = (0..boxes.len() as u32).collect();
        let mut nodes = Vec::new();
        if !boxes.is_empty() {
            split(boxes, &mut order, 0, boxes.len(), &mut nodes);
        }
        Self { nodes, order }
    }

    /// The bytes the tree's nodes and order hold.
    pub fn size_in_bytes(&self) -> usize {
        std::mem::size_of_val(self.nodes.as_slice()) + std::mem::size_of_val(self.order.as_slice())
    }

    /// The box of every item; empty for a tree over none.
    pub fn bounds(&self) -> Aabb {
        self.nodes.first().map_or_else(Aabb::default, |n| n.aabb)
    }

    /// Visits the items whose box, grown by `pad`, a ray reaches; `visit` returns how far along it is still of interest.
    pub fn ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        max: f32,
        pad: f32,
        mut visit: impl FnMut(u32) -> f32,
    ) {
        if self.nodes.is_empty() {
            return;
        }
        let mut limit = max;
        let mut stack = vec![0u32];
        while let Some(index) = stack.pop() {
            let node = &self.nodes[index as usize];
            if !reaches(&node.aabb, origin, direction, limit, pad) {
                continue;
            }
            if node.count == 0 {
                stack.push(node.right);
                stack.push(index + 1);
                continue;
            }
            for &item in &self.order[node.first as usize..][..node.count as usize] {
                limit = visit(item);
            }
        }
    }

    /// Visits the items whose box touches `region`.
    pub fn overlap(&self, region: &Aabb, mut visit: impl FnMut(u32)) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![0u32];
        while let Some(index) = stack.pop() {
            let node = &self.nodes[index as usize];
            if !boxes_touch(&node.aabb, region) {
                continue;
            }
            if node.count == 0 {
                stack.push(node.right);
                stack.push(index + 1);
                continue;
            }
            for &item in &self.order[node.first as usize..][..node.count as usize] {
                visit(item);
            }
        }
    }
}

fn split(
    boxes: &[Aabb],
    order: &mut [u32],
    first: usize,
    count: usize,
    nodes: &mut Vec<Node>,
) -> u32 {
    let mut aabb = Aabb::default();
    for &item in &order[first..first + count] {
        aabb.union(&boxes[item as usize]);
    }
    let index = nodes.len();
    nodes.push(Node {
        aabb,
        first: first as u32,
        count: count as u32,
        right: 0,
    });
    if count <= LEAF_ITEMS {
        return index as u32;
    }
    let extent = aabb.max - aabb.min;
    let axis = if extent.x >= extent.y && extent.x >= extent.z {
        0
    } else if extent.y >= extent.z {
        1
    } else {
        2
    };
    let middle = |item: u32| {
        let b = &boxes[item as usize];
        b.min[axis] + b.max[axis]
    };
    let half = count / 2;
    order[first..first + count]
        .select_nth_unstable_by(half, |a, b| middle(*a).total_cmp(&middle(*b)));
    nodes[index].count = 0;
    split(boxes, order, first, half, nodes);
    let right = split(boxes, order, first + half, count - half, nodes);
    nodes[index].right = right;
    index as u32
}

/// Whether two boxes share a point, their faces included.
pub(crate) fn boxes_touch(a: &Aabb, b: &Aabb) -> bool {
    a.min.cmple(b.max).all() && b.min.cmple(a.max).all()
}

/// Whether a ray comes within `limit` of a box grown by `pad`.
pub(crate) fn reaches(aabb: &Aabb, origin: Vec3, direction: Vec3, limit: f32, pad: f32) -> bool {
    let (mut enter, mut exit) = (0.0f32, limit);
    for axis in 0..3 {
        let (min, max, from) = (aabb.min[axis], aabb.max[axis], origin[axis]);
        // A few units in the last place outward: the shape under a node is tested with other
        // arithmetic than its box.
        let grown = pad + 4.0 * f32::EPSILON * min.abs().max(max.abs()).max(from.abs());
        let (low, high) = (min - grown - from, max + grown - from);
        let rate = direction[axis];
        // ⚠ An axis the ray does not move along is a range test, never a division: an origin on
        // the box's face would make `0 / 0` of it, and the node with all under it would be missed.
        if rate == 0.0 {
            if low > 0.0 || high < 0.0 {
                return false;
            }
            continue;
        }
        let (near, far) = if rate > 0.0 {
            (low / rate, high / rate)
        } else {
            (high / rate, low / rate)
        };
        enter = enter.max(near);
        exit = exit.min(far);
        if enter > exit {
            return false;
        }
    }
    true
}

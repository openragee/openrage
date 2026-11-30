//! Which rows of the build the per-kind table takes: a table kind named by its constant, rows
//! spread over their sizes, and the archives holding most rows of a kind.

use std::borrow::Cow;
use std::collections::VecDeque;

use or_io::container::rpf::gta6_kinds::kind_label;

/// A kind a table row states: a 24-byte row's class byte, or a 20-byte row's type code.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Row {
    Class(u8),
    Type(u32),
}

impl Row {
    /// The label the archive gives a row of this kind, which the walk files its rows under.
    pub(super) fn label(self) -> Cow<'static, str> {
        match self {
            Row::Class(class) => kind_label(Some(class), None),
            Row::Type(code) => kind_label(None, Some(code)),
        }
    }
}

/// `want` indices of `n` rows sorted by size: the smallest, the largest, then the middle of each
/// gap in turn, so any first few of them are spread over the sizes.
pub(super) fn spread(n: usize, want: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if n == 0 {
        return out;
    }
    out.push(0);
    if n > 1 {
        out.push(n - 1);
    }
    let mut gaps = VecDeque::from([(0, n - 1)]);
    while out.len() < want.min(n) {
        let Some((lo, hi)) = gaps.pop_front() else {
            break;
        };
        if hi - lo < 2 {
            continue;
        }
        let mid = lo + (hi - lo) / 2;
        out.push(mid);
        gaps.push_back((lo, mid));
        gaps.push_back((mid, hi));
    }
    out.truncate(want);
    out
}

/// The indices of at most `most` of `counts` that are not zero, the largest first; a tie keeps
/// the earlier index first.
pub(super) fn ranked(counts: &[usize], most: usize) -> Vec<usize> {
    let mut held: Vec<usize> = (0..counts.len()).filter(|&i| counts[i] > 0).collect();
    held.sort_by_key(|&i| std::cmp::Reverse(counts[i]));
    held.truncate(most);
    held
}

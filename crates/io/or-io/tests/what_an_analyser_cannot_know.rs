//! An analyser must never report a stride from one instance.
//!
//! A census counts `.ynv` at 10,567 files, `.awc` at 7,742 and `.yvr` at 7,533,
//! all detected and unread, so a wrong stride would repeat at that scale.
//!
//! One instance says what a block contains and nothing about where it ends: a
//! single-element allocation is padded to whatever the allocator rounded to, so
//! its span is an upper bound on the element size. A pane declared at 0x70
//! measured 0x40, and only a four-pane carrier showed it. So
//! [`Extent::Stride`] exists only where a count of two or more divided the span,
//! and [`Extent::StrideUnknown`] carries which of three reasons it could not.
//!
//! Every fixture here is bytes built in the test. No corpus, no pack.

use or_io::desc::analyse::{layout_of, Extent, NoStride};
use or_io::desc::Image;

/// `0x50000000`, the virtual base every RAGE pointer is rebased against.
const VIRTUAL_BASE: u64 = 0x5000_0000;

/// A heap under construction.
struct Heap(Vec<u8>);

impl Heap {
    fn of(len: usize) -> Self {
        Heap(vec![0u8; len])
    }

    /// A rebased pointer at `at`, aimed at `target`.
    fn ptr(&mut self, at: usize, target: usize) -> &mut Self {
        let addr = VIRTUAL_BASE | target as u64;
        self.0[at..at + 8].copy_from_slice(&addr.to_le_bytes());
        self
    }

    fn u16(&mut self, at: usize, v: u16) -> &mut Self {
        self.0[at..at + 2].copy_from_slice(&v.to_le_bytes());
        self
    }

    fn image(&self) -> Image<'_> {
        // Everything virtual, which is what a system-page-only resource is.
        Image::new(&self.0, self.0.len())
    }
}

/// ⚠ One pane in an allocation the allocator rounded to 0x70. The true element
/// size is 0x40 and **this file cannot say so**, so the analyser must refuse.
#[test]
fn a_single_element_allocation_refuses_to_name_a_stride() {
    let mut heap = Heap::of(0x100);
    // A root pointing at one element, with a count of 1 beside the pointer.
    heap.ptr(0x00, 0x20).u16(0x08, 1);
    // A second allocation at 0x90, so the first one's span is 0x70.
    heap.ptr(0x10, 0x90).u16(0x18, 1);

    let layout = layout_of(heap.image());
    let first = layout
        .blocks
        .iter()
        .find(|b| b.at == 0x20)
        .expect("the first allocation");

    assert_eq!(first.span, 0x70, "the span is what the file measures");
    assert_eq!(
        first.extent,
        Extent::StrideUnknown {
            because: NoStride::SingleElement
        },
        "⚠ and the stride must be refused. Reporting 0x70 here is precisely the \
         error R11 had refuted by a four-pane carrier: one instance says what a \
         block contains and nothing about where it ends. If this ever names a \
         stride, the analyser has started publishing padding as element size, at \
         10,567 files a time."
    );

    let because = first.extent.clone();
    if let Extent::StrideUnknown { because } = because {
        assert!(
            because.to_string().contains("one element"),
            "the refusal must say why, got {because}"
        );
    }
}

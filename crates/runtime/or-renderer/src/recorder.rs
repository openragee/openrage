//! A record of the passes a frame begins and the draws made in each, taken as the frame is recorded, for a test or a shots script to read.
//!
//! ⚠ Off unless a caller wraps the frame in [`recording`], and then only on the thread that records the frame. A draw is noted under the last pass begun through [`Noted`], so a pass begun any other way hands its draws to the pass before it.

use std::cell::RefCell;

use serde::Serialize;

/// The passes one frame began, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FrameRecord {
    pub passes: Vec<PassRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PassKind {
    Render,
    Compute,
}

/// One pass, by the label it was begun with, and the draws made in it that name a game program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PassRecord {
    pub label: String,
    pub kind: PassKind,
    pub draws: Vec<DrawRecord>,
}

/// One draw by a pass of a technique of an effect of the pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DrawRecord {
    pub effect: String,
    pub technique: String,
    pub instances: u32,
}

impl FrameRecord {
    /// The pass begun with `label`, the first of them.
    pub fn pass(&self, label: &str) -> Option<&PassRecord> {
        self.passes.iter().find(|p| p.label == label)
    }

    /// Every draw of the frame, in order, with the label of its pass.
    pub fn draws(&self) -> impl Iterator<Item = (&str, &DrawRecord)> {
        (self.passes.iter()).flat_map(|p| p.draws.iter().map(|d| (p.label.as_str(), d)))
    }
}

thread_local! {
    static RECORD: RefCell<Option<FrameRecord>> = const { RefCell::new(None) };
}

/// Run `frame` with the recorder on, and give what it began and drew beside what it returns.
pub fn recording<T>(frame: impl FnOnce() -> T) -> (T, FrameRecord) {
    let before = RECORD.with(|record| record.borrow_mut().replace(FrameRecord::default()));
    let made = frame();
    let record = RECORD.with(|record| std::mem::replace(&mut *record.borrow_mut(), before));
    (made, record.unwrap_or_default())
}

fn begun(label: Option<&str>, kind: PassKind) {
    RECORD.with(|record| {
        if let Some(record) = record.borrow_mut().as_mut() {
            record.passes.push(PassRecord {
                label: label.unwrap_or("").to_string(),
                kind,
                draws: Vec::new(),
            });
        }
    });
}

/// A command encoder whose passes are noted as they are begun.
pub trait Noted {
    /// Begin a render pass, noted by the label of `descriptor`.
    fn noted_render_pass<'e>(
        &'e mut self,
        descriptor: &wgpu::RenderPassDescriptor<'_>,
    ) -> wgpu::RenderPass<'e>;

    /// Begin a compute pass, noted by the label of `descriptor`.
    fn noted_compute_pass<'e>(
        &'e mut self,
        descriptor: &wgpu::ComputePassDescriptor<'_>,
    ) -> wgpu::ComputePass<'e>;
}

impl Noted for wgpu::CommandEncoder {
    fn noted_render_pass<'e>(
        &'e mut self,
        descriptor: &wgpu::RenderPassDescriptor<'_>,
    ) -> wgpu::RenderPass<'e> {
        begun(descriptor.label, PassKind::Render);
        wgpu::CommandEncoder::begin_render_pass(self, descriptor)
    }

    fn noted_compute_pass<'e>(
        &'e mut self,
        descriptor: &wgpu::ComputePassDescriptor<'_>,
    ) -> wgpu::ComputePass<'e> {
        begun(descriptor.label, PassKind::Compute);
        wgpu::CommandEncoder::begin_compute_pass(self, descriptor)
    }
}

/// Whether a frame is being recorded on this thread, for a caller that works a draw's names out only to note them.
pub fn on() -> bool {
    RECORD.with(|record| record.borrow().is_some())
}

/// Note a draw of `instances` instances by the technique `technique` of `effect`, in the pass last begun.
pub fn draw(effect: &str, technique: &str, instances: u32) {
    RECORD.with(|record| {
        let mut record = record.borrow_mut();
        let Some(record) = record.as_mut() else {
            return;
        };
        if record.passes.is_empty() {
            record.passes.push(PassRecord {
                label: String::new(),
                kind: PassKind::Render,
                draws: Vec::new(),
            });
        }
        if let Some(pass) = record.passes.last_mut() {
            pass.draws.push(DrawRecord {
                effect: effect.to_string(),
                technique: technique.to_string(),
                instances,
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_noted_outside_a_recording_and_a_recording_ends_with_its_frame() {
        draw("ignored", "draw", 1);
        let (made, record) = recording(|| {
            draw("first", "draw", 2);
            7
        });
        assert_eq!(made, 7);
        // A draw before any pass is begun is kept, under a pass with no label
        assert_eq!(
            record.draws().collect::<Vec<_>>(),
            [(
                "",
                &DrawRecord {
                    effect: "first".into(),
                    technique: "draw".into(),
                    instances: 2
                }
            )]
        );
        draw("ignored", "draw", 1);
        let (_, empty) = recording(|| ());
        assert_eq!(empty, FrameRecord::default());
    }

    #[test]
    fn a_recording_inside_another_keeps_its_own_and_gives_the_outer_back() {
        let (inner, outer) = recording(|| {
            draw("outer", "a", 1);
            let ((), inner) = recording(|| draw("inner", "b", 1));
            draw("outer", "c", 1);
            inner
        });
        let names = |record: &FrameRecord| -> Vec<String> {
            record.draws().map(|(_, d)| d.technique.clone()).collect()
        };
        assert_eq!(names(&inner), ["b"]);
        assert_eq!(names(&outer), ["a", "c"]);
    }
}

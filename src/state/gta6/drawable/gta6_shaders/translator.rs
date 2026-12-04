//! What reads a GTA VI effect's programs as shading passes: the translator, or a test's stand-in.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use or_gta6_shaders::shading_pass::Gta6ShadingPass;
use or_io::gta5::shaders::sgd5::Sgd5Table;

/// The stages of the session's passes by what they hold: two effects whose passes come to the
/// same two modules hold the same two, and the device builds one pass for both.
pub(super) type Stages = Arc<Mutex<HashMap<[u64; 2], Arc<wgpu::naga::Module>>>>;

/// Put the session's stage that holds what `module` holds in its place, or keep `module` as that
/// stage; whether the session held one.
pub(super) fn share(stages: &Stages, module: &mut Arc<wgpu::naga::Module>) -> bool {
    let held = digest(module);
    let mut stages = stages.lock().unwrap_or_else(|p| p.into_inner());
    let known = stages.contains_key(&held);
    *module = Arc::clone(stages.entry(held).or_insert_with(|| Arc::clone(module)));
    known
}

/// Two hashes of `module` as it prints, which is all it holds: a stage the binder or one of its
/// options changed prints otherwise.
fn digest(module: &wgpu::naga::Module) -> [u64; 2] {
    use std::hash::Hasher;
    struct Both([std::collections::hash_map::DefaultHasher; 2]);
    impl std::fmt::Write for Both {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            self.0
                .iter_mut()
                .for_each(|hash| hash.write(text.as_bytes()));
            Ok(())
        }
    }
    let mut both = Both(Default::default());
    // The second starts from another state, so that the two do not meet together by chance.
    both.0[1].write_u8(1);
    let _ = std::fmt::Write::write_fmt(&mut both, format_args!("{module:?}"));
    both.0.map(|hash| hash.finish())
}

/// What reads an effect's programs as shading passes: the translator, or a test's stand-in.
pub(super) trait Translate: Sync {
    /// A pixel stage, which several passes of an effect share.
    type Pixel;
    /// Whether the two inflated containers are the pass that shades a model.
    fn shades(&self, mesh: &[u8], pixel: &[u8]) -> bool;
    /// Whether they are a forward pass, laid over the lit frame: one a model is drawn by only
    /// where its effect has no pass that shades it.
    fn forward(&self, _mesh: &[u8], _pixel: &[u8]) -> bool {
        false
    }
    /// The streams the mesh program reads.
    fn streams(
        &self,
        mesh: &[u8],
        table: &Sgd5Table,
        effect: &Sgd5Table,
    ) -> Result<BTreeSet<u32>, String>;
    fn pixel(
        &self,
        pixel: &[u8],
        table: &Sgd5Table,
        effect: &Sgd5Table,
    ) -> Result<Self::Pixel, String>;
    fn mesh(
        &self,
        mesh: &[u8],
        table: &Sgd5Table,
        effect: &Sgd5Table,
        pixel: &Self::Pixel,
    ) -> Result<Gta6ShadingPass, String>;
}

pub(super) struct Translator {
    pub(super) hardware: bool,
}

/// A job's stop, and the workers it spares beyond the one each effect is read on.
pub(super) struct Workers<'c> {
    pub(super) cancel: &'c or_job::Cancel,
    pub(super) spare: AtomicUsize,
}

impl Workers<'_> {
    /// Up to `wanted` of the spare workers, until [`Workers::give`] gives them back.
    pub(super) fn take(&self, wanted: usize) -> usize {
        let spare = (self.spare).try_update(Ordering::SeqCst, Ordering::SeqCst, |spare| {
            Some(spare - spare.min(wanted))
        });
        spare.unwrap_or(0).min(wanted)
    }

    pub(super) fn give(&self, workers: usize) {
        self.spare.fetch_add(workers, Ordering::SeqCst);
    }
}

impl Translate for Translator {
    type Pixel = or_gta6_shaders::shading_pass::Gta6PixelStage;

    fn shades(&self, mesh: &[u8], pixel: &[u8]) -> bool {
        or_gta6_shaders::shading_pass::is_gta6_shading_pass(mesh, pixel)
    }

    fn forward(&self, mesh: &[u8], pixel: &[u8]) -> bool {
        or_gta6_shaders::shading_pass::is_gta6_forward_pass(mesh, pixel)
    }

    fn streams(
        &self,
        mesh: &[u8],
        table: &Sgd5Table,
        effect: &Sgd5Table,
    ) -> Result<BTreeSet<u32>, String> {
        or_gta6_shaders::shading_pass::mesh_streams(mesh, table, effect, self.hardware)
    }

    fn pixel(
        &self,
        pixel: &[u8],
        table: &Sgd5Table,
        effect: &Sgd5Table,
    ) -> Result<Self::Pixel, String> {
        or_gta6_shaders::shading_pass::translate_gta6_pixel_stage(
            pixel,
            table,
            effect,
            self.hardware,
        )
    }

    fn mesh(
        &self,
        mesh: &[u8],
        table: &Sgd5Table,
        effect: &Sgd5Table,
        pixel: &Self::Pixel,
    ) -> Result<Gta6ShadingPass, String> {
        or_gta6_shaders::shading_pass::translate_gta6_mesh_stage(
            mesh,
            table,
            effect,
            pixel,
            self.hardware,
        )
    }
}

//! A `.ydr`, `.ydd` or `.yft` by its name and bytes, out to a scene and a scene's geometry back in: what `mesh export` and `mesh import` and the app's glTF export and import compute.

use std::path::Path;

use or_io::decl::{Gen8, Gen9};
use or_io::gta5::drawable::DrawableTarget;
use or_io::gta5::formats::target_of_path;
use or_io::gta5::{File, GtaDrawable, GtaFragType, PgDictionary, RmcDrawable};
use or_io::Generation;

use crate::extract::Extracted;
use crate::{Destination, ExtractOptions, ImportOptions, SceneBuilder};

/// A drawable file as `mesh export` exports it.
pub struct Exported {
    pub scene: crate::Scene,
    /// The `--entry` number of each of the scene's objects, in order.
    pub entries: Vec<usize>,
}

/// `bytes`, a `.ydr`, `.ydd` or `.yft` called `name`, as `mesh export` exports the drawable `only` selects, the scene named `stem`; `Err` says why it is refused.
///
/// ⚠ The app's Export to glTF… calls this too, so its report and this command's are one computation.
pub fn export_scene(
    name: &str,
    bytes: &[u8],
    stem: &str,
    only: Option<usize>,
    options: &ExtractOptions,
) -> Result<Exported, String> {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mut builder = SceneBuilder::new(stem);
    // ⚠ Each target is read as itself: converting a Gen9 file first
    // would put Gen8 vertex declarations on its data.
    let entries = match target_of_path(Path::new(name), bytes) {
        Generation::Gen9 => push_drawables::<Gen9>(&mut builder, &ext, bytes, only, stem, options),
        _ => push_drawables::<Gen8>(&mut builder, &ext, bytes, only, stem, options),
    }
    .map_err(|e| format!("cannot read {name}: {e}"))?;
    let scene = builder.finish();
    if scene.objects.iter().all(|o| o.meshes.is_empty()) {
        return Err(format!("{name} holds no geometry to export"));
    }
    Ok(Exported { scene, entries })
}

/// Every drawable of a file that `only` selects, into `builder`, and the `--entry` number of each.
fn push_drawables<T: Extracted>(
    builder: &mut SceneBuilder,
    ext: &str,
    bytes: &[u8],
    only: Option<usize>,
    stem: &str,
    options: &ExtractOptions,
) -> Result<Vec<usize>, or_io::error::Error>
where
    GtaDrawable<T>: File,
    PgDictionary<GtaDrawable<T>>: File,
    GtaFragType<T>: File,
{
    let mut pushed = Vec::new();
    match ext {
        "ydr" => {
            let d = GtaDrawable::<T>::from_bytes(bytes)?;
            builder.push(&name_of(&d, stem), &d.base, options);
            pushed.push(0);
        }
        // ⚠ `--entry` is what makes export and import symmetric. A whole
        // dictionary's meshes cannot be imported back into one entry, so
        // editing entry 3 means exporting entry 3.
        "ydd" => {
            let dict = PgDictionary::<GtaDrawable<T>>::from_bytes(bytes)?;
            for (index, entry) in dict.entries.iter().enumerate() {
                let Some(entry) = entry.as_deref() else {
                    continue;
                };
                if only.is_some_and(|wanted| wanted != index) {
                    continue;
                }
                let hash = dict.codes.get(index).copied().unwrap_or(0);
                let fallback = format!("entry_{hash:08X}");
                builder.push(&name_of(entry, &fallback), &entry.base, options);
                pushed.push(index);
            }
        }
        _ => {
            let frag = GtaFragType::<T>::from_bytes(bytes)?;
            // ⚠ An extra drawable has no shader group and indexes the common drawable's
            let common_base = builder.material_count();
            let shares = frag.common_drawable.is_some();
            for (index, drawable) in fragment_drawables(&frag).into_iter().enumerate() {
                if only.is_some_and(|wanted| wanted != index) {
                    continue;
                }
                let fallback = format!("part_{index}");
                let name = name_of(drawable, &fallback);
                if shares && index > 0 && drawable.shader_group.is_none() {
                    builder.push_sharing(&name, drawable, common_base, options);
                } else {
                    builder.push(&name, drawable, options);
                }
                pushed.push(index);
            }
        }
    }
    Ok(pushed)
}

/// `bytes`, a `.ydr`, `.ydd` or `.yft` called `name`, with drawable `entry`'s geometry replaced from `scene`, as `mesh import` writes it, and what changed; `Err` says why the import is refused.
///
/// ⚠ The app's Import glTF… calls this too, so its report and this command's are one computation.
pub fn replace_mesh(
    name: &str,
    bytes: &[u8],
    entry: usize,
    scene: &crate::Scene,
    options: &ImportOptions,
) -> Result<(Vec<u8>, crate::ImportReport), String> {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let destination = match ext.as_str() {
        "ydr" => Destination::Ydr,
        "ydd" => Destination::Ydd(entry),
        _ => Destination::Yft(entry),
    };
    let replaced = match target_of_path(Path::new(name), bytes) {
        Generation::Gen9 => crate::replace_in_file::<Gen9>(bytes, destination, scene, options),
        _ => crate::replace_in_file::<Gen8>(bytes, destination, scene, options),
    };
    replaced.map_err(|e| e.to_string())
}

fn name_of<T: DrawableTarget>(drawable: &RmcDrawable<T>, fallback: &str) -> String {
    if drawable.name.is_empty() {
        fallback.to_string()
    } else {
        drawable.name.clone()
    }
}

/// A fragment's common drawable, then its extra drawables, as `--entry` numbers them.
pub fn fragment_drawables<T: DrawableTarget>(fragment: &GtaFragType<T>) -> Vec<&RmcDrawable<T>> {
    fragment
        .common_drawable
        .iter()
        .chain(fragment.extra_drawables.iter())
        .map(|d| &d.base)
        .collect()
}

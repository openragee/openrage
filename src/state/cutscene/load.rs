//! The worker that reads a cutscene's files: each section's clip dictionary, beside the `.cut` on
//! disk or in the active install, and the model of each cast member from the install.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use or_anim::cutscene::{CutObject, Cutscene, ObjectKind};
use or_io::container::rpf::crypto::RpfCryptoProvider;
use or_io::gta5::{CrClipDictionary, CrSkeletonData};
use or_io::Asset;
use or_title::vfs::{build_mounted_game_with, DlcCutoff, MountedGame};
use or_title::GtaInstall;

use super::{CastModel, CastPart};
use crate::render::dressed::{Diffuse, Geometry};
use crate::state::textures::{self, Texture};
use crate::state::{DocPayload, SelectionKey};

/// What the worker hands over, in the order it reads.
pub(crate) enum Loaded {
    Busy(String),
    Note(String),
    Section(usize, CrClipDictionary),
    Member(i32, Result<CastModel, String>),
    Done,
}

pub(super) struct Job {
    pub name: String,
    pub cut: Arc<Cutscene>,
    /// The folder the `.cut` was opened from on disk, where its clips may stand beside it.
    pub beside: Option<PathBuf>,
    pub root: Option<PathBuf>,
    pub crypto: Arc<dyn RpfCryptoProvider>,
    pub mount: or_title::MountOptions,
}

/// The longest side a cast member's texture is decoded at, in pixels.
const LONGEST: u32 = 512;

/// The component slots of a ped, by the number a variation event gives them.
const SLOTS: [&str; 12] = [
    "head", "berd", "hair", "uppr", "lowr", "hand", "feet", "teef", "accs", "task", "decl", "jbib",
];

pub(super) fn run(job: Job, sender: &Sender<Loaded>) {
    let send = |loaded| {
        let _ = sender.send(loaded);
    };
    let count = job.cut.sections().len();
    let mut found = vec![false; count];
    if let Some(dir) = &job.beside {
        for (at, done) in found.iter_mut().enumerate() {
            let path = dir.join(format!("{}-{at}.ycd", job.name));
            if !path.is_file() {
                continue;
            }
            match or_io::open(&path) {
                Ok(Asset::Clips(dictionary)) => {
                    send(Loaded::Section(at, dictionary));
                    *done = true;
                }
                Ok(_) => send(Loaded::Note(
                    tr!("{file} is not a clip dictionary", file = path.display()).to_string(),
                )),
                Err(e) => send(Loaded::Note(
                    tr!("{file} does not read: {e}", file = path.display(), e = e).to_string(),
                )),
            }
        }
    }
    let Some(root) = job.root else {
        send(Loaded::Note(
            tr!("No game install is chosen, so the cast's models are not read").to_string(),
        ));
        send(Loaded::Done);
        return;
    };
    send(Loaded::Busy(tr!("Mounting the install…").to_string()));
    let game = match build_mounted_game_with(
        &GtaInstall { root },
        Arc::clone(&job.crypto),
        DlcCutoff::All,
        job.mount,
    ) {
        Ok(game) => game,
        Err(e) => {
            send(Loaded::Note(
                tr!("the install could not be mounted: {e}", e = e).to_string(),
            ));
            send(Loaded::Done);
            return;
        }
    };

    send(Loaded::Busy(
        tr!("Finding the cutscene's files…").to_string(),
    ));
    let wanted: HashSet<u32> = job.cut.cast().filter_map(|o| o.model).collect();
    let ycd_prefix = format!("{}-", job.name);
    let cut_leaf = format!("{}.cut", job.name);
    let mut sections: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut cut_dirs: Vec<String> = Vec::new();
    let mut models: HashMap<(u32, String), String> = HashMap::new();
    game.for_each_file(|logical, _container, leaf| {
        let lower = leaf.to_ascii_lowercase();
        if lower == cut_leaf {
            if let Some((dir, _)) = logical.rsplit_once('/') {
                cut_dirs.push(dir.to_ascii_lowercase());
            }
            return;
        }
        let Some((stem, ext)) = lower.rsplit_once('.') else {
            return;
        };
        if ext == "ycd" {
            let section = stem
                .strip_prefix(ycd_prefix.as_str())
                .and_then(|n| n.parse::<usize>().ok());
            if let Some(section) = section {
                sections
                    .entry(section)
                    .or_default()
                    .push(logical.to_string());
            }
        } else if matches!(ext, "yft" | "ydr" | "ydd" | "ytd") {
            let hash = or_io::string_hash(stem.as_bytes());
            if wanted.contains(&hash) {
                models.insert((hash, ext.to_string()), logical.to_string());
            }
        }
    });

    for (at, done) in found.iter().enumerate() {
        if *done {
            continue;
        }
        let file = format!("{}-{at}.ycd", job.name);
        // The one in the folder the `.cut` is in, else the last the mount lists.
        let chosen = sections.get(&at).and_then(|paths| {
            paths
                .iter()
                .find(|p| {
                    p.rsplit_once('/')
                        .is_some_and(|(dir, _)| cut_dirs.contains(&dir.to_ascii_lowercase()))
                })
                .or_else(|| paths.last())
        });
        let Some(logical) = chosen else {
            send(Loaded::Note(
                tr!("{file} is not in the install", file = file).to_string(),
            ));
            continue;
        };
        let read = game
            .vfs
            .open(logical)
            .ok_or_else(|| tr!("{file} does not read", file = file).to_string())
            .and_then(|bytes| {
                or_io::from_bytes_as(&bytes, "ycd")
                    .map_err(|e| tr!("{file} does not read: {e}", file = file, e = e).to_string())
            });
        match read {
            Ok(Asset::Clips(dictionary)) => send(Loaded::Section(at, dictionary)),
            Ok(_) => send(Loaded::Note(
                tr!("{file} is not a clip dictionary", file = file).to_string(),
            )),
            Err(why) => send(Loaded::Note(why)),
        }
    }

    for object in job.cut.cast() {
        send(Loaded::Busy(
            tr!("Reading {name}…", name = object.display_name()).to_string(),
        ));
        send(Loaded::Member(
            object.id,
            cast_model(&game, &job.cut, object, &models),
        ));
    }
    send(Loaded::Done);
}

/// The model of cast member `object`: a ped's skeleton and the components it wears, a vehicle's fragment, a prop's drawable.
fn cast_model(
    game: &MountedGame,
    cut: &Cutscene,
    object: &CutObject,
    files: &HashMap<(u32, String), String>,
) -> Result<CastModel, String> {
    let model = object
        .model
        .ok_or_else(|| tr!("it names no model").to_string())?;
    let read = |ext: &str| -> Option<Result<(String, Asset), String>> {
        let logical = files.get(&(model, ext.to_string()))?;
        let leaf = logical.rsplit('/').next().unwrap_or(logical).to_string();
        let asset = game
            .vfs
            .open(logical)
            .ok_or_else(|| tr!("{file} does not read", file = leaf).to_string())
            .and_then(|bytes| {
                or_io::from_bytes_as(&bytes, ext)
                    .map_err(|e| tr!("{file} does not read: {e}", file = leaf, e = e).to_string())
            });
        Some(asset.map(|asset| (leaf, asset)))
    };
    let mut fragment = read("yft").transpose()?;
    let mut drawable = read("ydr").transpose()?;
    let mut dictionary = read("ydd").transpose()?;
    let textures = read("ytd").and_then(Result::ok).map(|(_, asset)| asset);

    let skeleton = [&fragment, &drawable, &dictionary]
        .iter()
        .find_map(|read| read.as_ref().and_then(|(_, asset)| skeleton_data(asset)))
        .map(or_anim::Skeleton::build);
    // A ped's fragment holds its skeleton and a plane, and its dictionary the components it wears.
    let order: [&mut Option<(String, Asset)>; 3] = match object.kind {
        ObjectKind::Ped => [&mut dictionary, &mut fragment, &mut drawable],
        ObjectKind::Vehicle => [&mut fragment, &mut drawable, &mut dictionary],
        _ => [&mut drawable, &mut fragment, &mut dictionary],
    };
    let (file, asset) = order
        .into_iter()
        .find_map(Option::take)
        .ok_or_else(|| tr!("no model file of it is in the install").to_string())?;

    let payload = DocPayload::Resource(asset);
    let DocPayload::Resource(asset) = &payload else {
        return Err(tr!("no model file of it is in the install").to_string());
    };
    let variation = cut.variation(object.id);
    let ped = object.kind == ObjectKind::Ped;
    let keys: Vec<u32> = match asset {
        Asset::DrawableDict(d) => entries_worn(&d.codes, &variation, ped),
        Asset::DrawableDictGen9(d) => entries_worn(&d.codes, &variation, ped),
        _ => vec![0],
    };
    let mut uploads = Vec::new();
    for key in keys {
        let job = crate::render::meshes::tile_job(&payload, SelectionKey::dict_entry(key), 0, None);
        if let Some(job) = job {
            uploads.extend(job());
        }
    }

    let mut sources: Vec<&Asset> = textures.iter().collect();
    sources.push(asset);
    sources.extend(
        [&fragment, &drawable, &dictionary]
            .into_iter()
            .filter_map(|read| read.as_ref().map(|(_, asset)| asset)),
    );
    let mut decoded: HashMap<String, Option<Arc<Diffuse>>> = HashMap::new();
    let parts = uploads
        .into_iter()
        .filter(|u| !u.vertices.is_empty() && !u.indices.is_empty())
        .map(|mut upload| {
            if let Some(skeleton) = &skeleton {
                let _ = upload.retarget_onto(skeleton);
            }
            let diffuse = (upload.texture_name.as_deref())
                .filter(|_| !upload.bump)
                .and_then(|name| {
                    decoded
                        .entry(name.to_ascii_lowercase())
                        .or_insert_with(|| {
                            texture_in(&sources, name)
                                .and_then(|t| diffuse_of(&t))
                                .map(Arc::new)
                        })
                        .clone()
                });
            CastPart {
                geometry: Arc::new(vec![Geometry {
                    vertices: upload.vertices,
                    indices: upload.indices,
                }]),
                skin: upload.skinning.map(Arc::new),
                diffuse,
            }
        })
        .collect::<Vec<_>>();
    if parts.is_empty() {
        return Err(tr!("{file} holds no mesh", file = file).to_string());
    }
    Ok(CastModel {
        skeleton,
        parts,
        file,
    })
}

/// The entries of a drawable dictionary `codes` keys that are drawn: of a ped, the drawable of each
/// component its variation names, else the first; of anything else, or a ped none of whose
/// components is found, every entry.
fn entries_worn(codes: &[u32], variation: &BTreeMap<i32, (i32, i32)>, ped: bool) -> Vec<u32> {
    if !ped {
        return codes.to_vec();
    }
    let mut chosen = Vec::new();
    for (slot, name) in SLOTS.iter().enumerate() {
        let wanted = variation.get(&(slot as i32)).map_or(0, |(d, _)| *d).max(0);
        let found = [wanted, 0].iter().find_map(|drawable| {
            ["u", "r"]
                .iter()
                .map(|race| or_io::string_hash(format!("{name}_{drawable:03}_{race}").as_bytes()))
                .find(|hash| codes.contains(hash))
        });
        chosen.extend(found);
    }
    if chosen.is_empty() {
        codes.to_vec()
    } else {
        chosen
    }
}

/// The skeleton a model file holds, of its first drawable that has one.
fn skeleton_data(asset: &Asset) -> Option<&CrSkeletonData> {
    match asset {
        Asset::Drawable(d) => d.base.skeleton.as_deref(),
        Asset::DrawableGen9(d) => d.base.skeleton.as_deref(),
        Asset::DrawableDict(d) => {
            (d.entries.iter().flatten()).find_map(|e| e.base.skeleton.as_deref())
        }
        Asset::DrawableDictGen9(d) => {
            (d.entries.iter().flatten()).find_map(|e| e.base.skeleton.as_deref())
        }
        Asset::Fragment(f) => f.common_drawable.as_deref()?.base.skeleton.as_deref(),
        Asset::FragmentGen9(f) => f.common_drawable.as_deref()?.base.skeleton.as_deref(),
        _ => None,
    }
}

/// The texture `name` in the first of `sources` that holds it: a dictionary, or a model's embedded one.
fn texture_in<'a>(sources: &[&'a Asset], name: &str) -> Option<Texture<'a>> {
    let lower = name.to_ascii_lowercase();
    let legacy = |t: &'a or_io::gta5::gen8::GrcTexture| Texture::Owned(Cow::Borrowed(t));
    let enhanced = |t: &'a or_io::gta5::gen9::GrcTextureG9| Texture::Enhanced(Cow::Borrowed(t));
    let g9 = |dict: Option<&'a or_io::gta5::PgDictionary<or_io::gta5::gen9::GrcTextureG9>>| {
        textures::find_in_dictionary_g9(dict, name).filter(|t| textures::decodes_g9(t))
    };
    sources
        .iter()
        .copied()
        .find_map(|asset: &'a Asset| match asset {
            Asset::TextureDict(d) => textures::find_in_dictionary(Some(d), &lower).map(legacy),
            Asset::TextureDictGen9(d) => g9(Some(d)).map(enhanced),
            Asset::Drawable(d) => {
                textures::find_in_dictionary(textures::drawable_textures(&d.base), &lower)
                    .map(legacy)
            }
            Asset::DrawableGen9(d) => g9(textures::drawable_textures(&d.base)).map(enhanced),
            Asset::DrawableDict(d) => (d.entries.iter().flatten())
                .find_map(|e| {
                    textures::find_in_dictionary(textures::drawable_textures(&e.base), &lower)
                })
                .map(legacy),
            Asset::DrawableDictGen9(d) => (d.entries.iter().flatten())
                .find_map(|e| g9(textures::drawable_textures(&e.base)))
                .map(enhanced),
            Asset::Fragment(f) => (f.common_drawable.as_deref())
                .and_then(|c| {
                    textures::find_in_dictionary(textures::drawable_textures(&c.base), &lower)
                })
                .map(legacy),
            Asset::FragmentGen9(f) => (f.common_drawable.as_deref())
                .and_then(|c| g9(textures::drawable_textures(&c.base)))
                .map(enhanced),
            _ => None,
        })
}

/// `texture` decoded at its smallest stored level still [`LONGEST`] pixels on its longer side.
fn diffuse_of(texture: &Texture<'_>) -> Option<Diffuse> {
    use or_io::codec::texture::{decode_level, ChannelView, GrcTextureFormat};
    static IDS: AtomicU64 = AtomicU64::new(1 << 48);
    if !texture.has_pixel_data() {
        return None;
    }
    let side = u32::from(texture.width().max(texture.height()));
    let level = (1..u32::from(texture.mip_count()))
        .take_while(|l| side.checked_shr(*l).unwrap_or(0) >= LONGEST)
        .last()
        .unwrap_or(0);
    let image = decode_level(texture, level)
        .or_else(|_| decode_level(texture, 0))
        .ok()?
        .with_channel_view(ChannelView::preview_default(texture.format()));
    Some(Diffuse {
        id: IDS.fetch_add(1, Ordering::Relaxed),
        width: image.width,
        height: image.height,
        srgb: !matches!(
            texture.format(),
            GrcTextureFormat::A8 | GrcTextureFormat::L8
        ),
        rgba: image.data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ped_wears_the_drawable_its_variation_names_and_the_first_of_every_other_slot() {
        let hash = |name: &str| or_io::string_hash(name.as_bytes());
        let codes = [
            hash("head_000_r"),
            hash("uppr_000_u"),
            hash("uppr_001_u"),
            hash("lowr_000_r"),
            hash("lowr_001_r"),
        ];
        let variation = BTreeMap::from([(3, (1, 0)), (4, (7, 0))]);
        let worn = entries_worn(&codes, &variation, true);
        // The upper body wears its variation; the legs fall back to their first drawable, which is there.
        assert_eq!(
            worn,
            vec![hash("head_000_r"), hash("uppr_001_u"), hash("lowr_000_r")]
        );
        assert_eq!(entries_worn(&codes, &variation, false), codes.to_vec());
    }
}

//! What a scanned GTA VI drawable's physical section holds beside its geometries, read when it
//! opened: the object the section starts with, its tint palettes, and the texture its shader group
//! embeds, which a shader slot binding that texture's key draws before any pack.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use or_io::gta6::headerless::{read_drawable_head, BufferKind, DrawableHead, Resource};

use crate::state::document::DocPayload;
use crate::state::gta6_resource::{drawable_of, texture_name};
use crate::state::textures::Texture;

type Head = Arc<Result<DrawableHead, String>>;

/// The most heads kept of bodies no open document shows: each may hold the untiled pixels of its
/// embedded textures.
const MOST_HEADS: usize = 64;

/// A head, the path of its body and where that body's resource lies in memory.
// ⚠ An address and not a `Weak`: any `Weak` to the resource keeps `Arc::get_mut`, which every
// edit of the document uses, from ever succeeding.
struct Kept {
    resource: usize,
    path: PathBuf,
    head: Head,
}

/// The head of each scanned drawable or fragment opened last, read on the load's worker, oldest
/// first.
#[derive(Clone, Default)]
pub(super) struct HeadsCache(Arc<Mutex<Vec<Kept>>>);

fn heads(drawable: &super::DrawableSession) -> MutexGuard<'_, Vec<Kept>> {
    (drawable.heads.0.lock()).unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Read the head of the drawable, or of the fragment's drawable where `fragment`, that the scanned
/// body at `path` holds, and keep it for `resource`, the body read.
pub(in crate::state) fn keep(
    drawable: &super::DrawableSession,
    path: &Path,
    resource: &Arc<Resource>,
    virtual_section: &[u8],
    physical: &[u8],
    fragment: bool,
) {
    let head = read_drawable_head(virtual_section, Some(physical), fragment).map_err(|e| {
        tr!(
            "GTA VI's reader of the physical section's objects does not read this body: {e}",
            e = e
        )
    });
    hold(drawable, path, resource, head);
}

fn hold(
    drawable: &super::DrawableSession,
    path: &Path,
    resource: &Arc<Resource>,
    head: Result<DrawableHead, String>,
) {
    let at = Arc::as_ptr(resource) as usize;
    let mut heads = heads(drawable);
    // A body read again replaces its head, and a resource where a gone one lay replaces that one's.
    heads.retain(|k| k.path != path && k.resource != at);
    heads.push(Kept {
        resource: at,
        path: path.to_path_buf(),
        head: Arc::new(head),
    });
}

/// Drop the oldest heads past [`MOST_HEADS`] of the bodies none of `documents` shows.
pub(in crate::state) fn trim(
    drawable: &super::DrawableSession,
    documents: &[crate::state::Document],
) {
    let open = |path: &Path| documents.iter().any(|d| d.path.as_deref() == Some(path));
    trim_kept(&mut heads(drawable), open);
}

fn trim_kept(heads: &mut Vec<Kept>, open: impl Fn(&Path) -> bool) {
    let closed = heads.iter().filter(|k| !open(&k.path)).count();
    let mut past = closed.saturating_sub(MOST_HEADS);
    heads.retain(|k| {
        let gone = past > 0 && !open(&k.path);
        past -= usize::from(gone);
        !gone
    });
}

/// The head the scanned body at `path` was last read with; `None` for any other document.
pub(crate) fn head_of(drawable: &super::DrawableSession, path: &Path) -> Option<Head> {
    let heads = heads(drawable);
    let found = heads.iter().rev().find(|k| k.path == path);
    found.map(|k| Arc::clone(&k.head))
}

/// The texture `name` that the drawable `selection` shows binds by the key of a texture its own
/// shader group embeds.
pub(in crate::state) fn texture_named<'p>(
    gta6: &crate::state::gta6::session::Gta6Session,
    payload: &'p DocPayload,
    selection: Option<crate::state::SelectionKey>,
    name: &str,
) -> Option<Texture<'p>> {
    let DocPayload::Gta6Drawable(resource) = payload else {
        return None;
    };
    let drawable = drawable_of(resource, selection)?;
    let key = (drawable.shaders.iter())
        .flat_map(|s| s.texture_keys.iter().flatten())
        .copied()
        .find(|key| texture_name(gta6, *key).eq_ignore_ascii_case(name))?;
    let heads = heads(&gta6.drawable);
    // Only the head read with this very body: another of the same name may embed other pixels.
    let (path, head) = (heads.iter())
        .filter(|k| k.resource == Arc::as_ptr(resource) as usize)
        .filter_map(|k| Some((&k.path, (*k.head).as_ref().ok()?)))
        .find(|(_, head)| head.name == drawable.name)?;
    // What the document holds, a texture in any shape or none, is drawn in place of the body's.
    use crate::state::gta6_embedded_edit::Held;
    let pixels = match crate::state::gta6_embedded_edit::edited(&gta6.textures, path, key) {
        Some(Held::Texture(texture)) => texture,
        Some(Held::Removed) => return None,
        None => {
            if let Some(found) = head.textures.iter().flatten().find(|t| t.key == key) {
                found.texture.texture.as_ref().ok()?.clone()
            } else {
                let palette = head
                    .palettes
                    .iter()
                    .flatten()
                    .find(|p| p.key == Some(key) && !p.colours.is_empty())?;
                let dxgi = if palette.srgb { 29 } else { 28 };
                or_io::gta6::Texture {
                    width: u32::try_from(palette.colours.len()).ok()?,
                    height: 1,
                    format: or_io::gta6::Format::of_dxgi(dxgi)?,
                    levels: 1,
                    faces: 1,
                    pixels: palette.colours.iter().flat_map(|c| *c).collect(),
                }
            }
        }
    };
    let texture = crate::state::ttpf_document::grc(name.to_string(), pixels).ok()?;
    Some(Texture::Owned(Cow::Owned(texture)))
}

/// What the inspector says of a head: the object the physical section starts with, each texture
/// the shader group embeds, each tint palette, and the vertex buffers no model lists.
pub(crate) fn head_lines(
    gta6: &crate::state::gta6::session::Gta6Session,
    head: &Result<DrawableHead, String>,
) -> Vec<String> {
    let head = match head {
        Ok(head) => head,
        Err(e) => return vec![e.clone()],
    };
    let mut lines = Vec::new();
    let palette_leads = head.palettes.iter().flatten().any(|p| p.at == 0);
    let what = match head.lead {
        Some(BufferKind::Vertex) => Some(tr!("a vertex buffer")),
        Some(BufferKind::Raw) => Some(tr!("a raw buffer")),
        Some(BufferKind::Structured) => Some(tr!("a structured buffer")),
        Some(BufferKind::Texture) => Some(tr!("a texture")),
        Some(BufferKind::CpuTexture) if palette_leads => Some(tr!("a tint palette")),
        Some(BufferKind::CpuTexture) => Some(tr!("a texture the CPU reads")),
        None => None,
    };
    lines.extend(what.map(|what| {
        tr!(
            "The physical section starts with {what}, the largest object of its first block; each geometry's vertex data is found through its own vertex buffer.",
            what = what
        )
    }));
    for texture in &head.textures {
        let t = match texture {
            Ok(t) => t,
            Err(e) => {
                lines.push(tr!(
                    "A texture its shader group embeds is not read: {e}",
                    e = e
                ));
                continue;
            }
        };
        let d = &t.texture;
        lines.push(tr!(
            "Its shader group embeds the texture {name} (hash_{hash} in its dictionary), {what}, of {mips} mips at p+{at}: a shader slot that binds its key draws it before any pack.",
            name = texture_name(gta6, t.key),
            hash = format!("{:08X}", t.hash),
            what = format!("{}\u{00d7}{}, DXGI {}", d.width, d.height, d.format),
            mips = d.mip_levels,
            at = format!("{:#X}", d.pixels_at),
        ));
        if let Err(e) = &d.texture {
            lines.push(tr!("Its pixels do not read: {e}", e = e));
        }
    }
    for palette in &head.palettes {
        lines.push(match palette {
            Ok(p) => tr_n!(
                "A tint palette of {count} colour at p+{at}, which row 0 of its shader group's table reaches.",
                "A tint palette of {count} colours at p+{at}, which row 0 of its shader group's table reaches.",
                p.colours.len(),
                at = format!("{:#X}", p.at)
            ),
            Err(e) => tr!(
                "A tint palette of its shader group's table is not read: {e}",
                e = e
            ),
        });
    }
    if head.unlisted_vertex_buffers > 0 {
        lines.push(tr_n!(
            "{count} vertex buffer of the body belongs to no geometry the drawable's models list, so it is not drawn: where the body points at its geometry is not established.",
            "{count} vertex buffers of the body belong to no geometry the drawable's models list, so they are not drawn: where the body points at their geometries is not established.",
            head.unlisted_vertex_buffers
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_io::gta6::headerless::{
        DictionaryTexture, Drawable, EmbeddedTexture, Resource, Shader, TintPalette,
    };

    const KEY: u64 = 0x1357_9BDF_2468_ACE0;

    fn drawable(name: &str) -> DocPayload {
        let drawable = Drawable {
            name: name.to_string(),
            box_min: [0.0; 3],
            box_max: [1.0; 3],
            shaders: vec![Shader {
                name_hash: 0x0BAD_CAFE,
                texture_keys: vec![None, Some(KEY)],
                parameters: Vec::new(),
            }],
            levels: [None, None, None, None],
            lod_distances: [9998.0; 4],
            bound: None,
            embedded: None,
            extra_skeletons: Vec::new(),
        };
        DocPayload::Gta6Drawable(Arc::new(Resource::Drawable(drawable)))
    }

    /// A head named `name` embedding a 4×4 RGBA8 texture under [`KEY`] and a palette of 3 colours.
    fn head(name: &str) -> DrawableHead {
        let pixels = (0..64).map(|i| i as u8 ^ 0x5A).collect();
        let format = or_io::gta6::Format::of_dxgi(28).expect("RGBA8 is measured");
        DrawableHead {
            name: name.to_string(),
            lead: Some(BufferKind::CpuTexture),
            textures: vec![Ok(EmbeddedTexture {
                key: KEY,
                hash: 0x2468_1357,
                texture: DictionaryTexture {
                    name: format!("hash_{KEY:016X}"),
                    width: 4,
                    height: 4,
                    depth: 1,
                    dimension: 1,
                    format: 28,
                    mip_levels: 1,
                    pixels_at: 0x100,
                    pixels_len: 64,
                    texture: Ok(or_io::gta6::Texture {
                        width: 4,
                        height: 4,
                        format,
                        levels: 1,
                        faces: 1,
                        pixels,
                    }),
                },
            })],
            palettes: vec![Ok(TintPalette {
                at: 0,
                key: None,
                srgb: true,
                colours: vec![[0x33, 0x22, 0x11, 0xFF]; 3],
            })],
            unlisted_vertex_buffers: 2,
        }
    }

    fn resource(payload: &DocPayload) -> &Arc<Resource> {
        let DocPayload::Gta6Drawable(r) = payload else {
            unreachable!("a GTA VI drawable")
        };
        r
    }

    #[test]
    fn a_kept_head_leaves_its_body_editable_and_a_body_read_again_replaces_it() {
        let session = super::super::DrawableSession::default();
        let path = Path::new("gta6_head_test_again");
        let mut opened = drawable("gta6_head_test_again.#dr");
        hold(&session, path, resource(&opened), Ok(head("first")));
        let DocPayload::Gta6Drawable(r) = &mut opened else {
            unreachable!("a GTA VI drawable")
        };
        assert!(
            Arc::get_mut(r).is_some(),
            "an edit takes the body as its own"
        );
        let again = drawable("gta6_head_test_again.#dr");
        hold(&session, path, resource(&again), Ok(head("second")));
        let kept = heads(&session).iter().filter(|k| k.path == path).count();
        assert_eq!(kept, 1);
        let name =
            head_of(&session, path).and_then(|h| h.as_ref().as_ref().ok().map(|h| h.name.clone()));
        assert_eq!(name.as_deref(), Some("second"));
    }

    #[test]
    fn texture_named_resolves_an_embedded_tint_palette_by_key() {
        const PAL_KEY: u64 = 0x2468_ACE0_1357_9BDF;
        let path = Path::new("gta6_head_test_palette");
        let opened = DocPayload::Gta6Drawable(Arc::new(Resource::Drawable(Drawable {
            name: "gta6_head_test_palette.#dr".to_string(),
            box_min: [0.0; 3],
            box_max: [1.0; 3],
            shaders: vec![Shader {
                name_hash: 0x0BAD_CAFE,
                texture_keys: vec![Some(PAL_KEY)],
                parameters: Vec::new(),
            }],
            levels: [None, None, None, None],
            lod_distances: [9998.0; 4],
            bound: None,
            embedded: None,
            extra_skeletons: Vec::new(),
        })));
        let colours = vec![[0x10, 0x80, 0x30, 0xFF], [0xF0, 0x40, 0x20, 0xFF]];
        let gta6 = crate::state::gta6::session::Gta6Session::default();
        hold(
            &gta6.drawable,
            path,
            resource(&opened),
            Ok(DrawableHead {
                name: "gta6_head_test_palette.#dr".to_string(),
                lead: Some(BufferKind::CpuTexture),
                textures: Vec::new(),
                palettes: vec![Ok(TintPalette {
                    at: 0,
                    key: Some(PAL_KEY),
                    srgb: true,
                    colours: colours.clone(),
                })],
                unlisted_vertex_buffers: 0,
            }),
        );
        let found = texture_named(&gta6, &opened, None, &texture_name(&gta6, PAL_KEY))
            .expect("palette key resolves to a 1D RGBA8 texture");
        let Texture::Owned(grc) = found else {
            panic!("expected an owned GrcTexture");
        };
        assert_eq!((grc.width, grc.height), (2, 1));
        assert_eq!(
            grc.backing_store,
            colours.into_iter().flatten().collect::<Vec<u8>>()
        );
    }
}

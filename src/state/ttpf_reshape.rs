//! A pack's texture given another size, format or mip count, which moves every texture after it,
//! and undone by putting the whole pack back.

use or_io::authoring::{FormatChoice, TextureBuildOptions};
use or_io::codec::texture::{resize_rgba, MipFilter, RgbaImage};
use or_io::gta6::{Entry, Format, TtpfError};

use super::{edited, Replaced, TtpfDocument};
use crate::state::document::DocPayload;
use crate::state::edit_history::Change;
use crate::state::texture_edit::TextureEdit;

/// Texture `name` of the pack `payload` is, from `image`: replaced in its own shape when the image has its size and `choice` its format, or is resampled to the size of a texture stored through the BCPack coder, else given the image's size, that format and `options`' mips; `None` for any other document.
pub(in crate::state) fn import(
    payload: &mut DocPayload,
    name: &str,
    image: &RgbaImage,
    choice: FormatChoice,
    options: &TextureBuildOptions,
) -> Option<Result<Replaced, String>> {
    let DocPayload::Ttpf(ttpf) = &*payload else {
        return None;
    };
    let Some((index, entry)) = texture_of(ttpf, name) else {
        return Some(Err(tr!("{name} is not in this pack", name = name)));
    };
    let target = match target(&entry, index, choice, image) {
        Ok(target) => target,
        Err(why) => return Some(Err(why)),
    };
    let levels = ttpf.texture(index).ok().map(|t| u32::from(t.mip_count));
    let same_mips = |mips: u32| levels.is_none_or(|held| held == mips);
    let own = entry.format() == Some(target) && options.mip_levels.is_none_or(same_mips);
    let coded = or_io::gta6::ttpf_author::bcpack_kind(&ttpf.pack, index).is_some();
    let size = (entry.width, entry.height);
    if own && (image.width, image.height) == size {
        return super::replace(payload, name, image, options);
    }
    if !(own && coded) {
        return reshape(payload, name, Some(image), choice, options);
    }
    // A coded texture keeps its size and mips, so its rows are coded again near the size the file
    // gives them and can still go into a patched copy: the picture is resampled to it.
    let from = (image.width, image.height);
    let data = resize_rgba(&image.data, from, size, MipFilter::Lanczos3, options.srgb);
    let image = match data {
        Ok(data) => RgbaImage {
            width: size.0,
            height: size.1,
            data,
            is_srgb: image.is_srgb,
        },
        Err(e) => return Some(Err(e.to_string())),
    };
    // The line says the picture was resampled and coded again, which its own size does not show.
    let replaced = super::replace(payload, name, &image, options)?;
    Some(replaced.map(|(step, edit)| match edit {
        TextureEdit::Imported { name, mips, .. } => {
            let to = size;
            (
                step,
                TextureEdit::Recoded {
                    name,
                    from,
                    to,
                    mips,
                },
            )
        }
        edit => (step, edit),
    }))
}

/// Texture `name` of the pack `payload` is, encoded from `image`, or from its own top mip when there is none, into `choice`'s format with `options`' mips; `None` for any other document.
pub(in crate::state) fn reshape(
    payload: &mut DocPayload,
    name: &str,
    image: Option<&RgbaImage>,
    choice: FormatChoice,
    options: &TextureBuildOptions,
) -> Option<Result<Replaced, String>> {
    // The shown slice takes `image`; an edit forgets which it is.
    let shown = match &*payload {
        DocPayload::Ttpf(ttpf) => ttpf.index_of(name).map(|index| ttpf.shown_slice(index)),
        _ => None,
    };
    let ttpf = edited(payload)?;
    let Some((index, entry)) = texture_of(ttpf, name) else {
        return Some(Err(tr!("{name} is not in this pack", name = name)));
    };
    // A coded 2D texture's new rows are zlib streams of a rebuilt pack; a coded cube's, array's or
    // volume's other slices would be kept from a read that is not exact.
    if let Some(refused) = or_io::gta6::ttpf_author::coded_refusal(&ttpf.pack, index) {
        return Some(Err(refused.to_string()));
    }
    let image = (image, shown.unwrap_or(0));
    Some(reshaped(ttpf, index, &entry, name, image, choice, options))
}

fn reshaped(
    ttpf: &mut TtpfDocument,
    index: usize,
    entry: &Entry,
    name: &str,
    (image, shown): (Option<&RgbaImage>, u32),
    choice: FormatChoice,
    options: &TextureBuildOptions,
) -> Result<Replaced, String> {
    // A cube's, an array's or a volume's every slice takes the new shape: the shown one from
    // `image`, each other from its own top mip resampled to the image's size.
    let sources = (ttpf.pack.slice_sources(index, image, shown, options.filter))
        .map_err(|e| e.to_string())?;
    let source = match image {
        Some(image) => image,
        None => (sources.first()).ok_or_else(|| tr!("{name} is not in this pack", name = name))?,
    };
    let format = target(entry, index, choice, source)?;
    let before = ttpf.pack.clone();
    let mips = ttpf.pack.reshape_slices(index, &sources, format, options);
    let mips = mips.map_err(|e| e.to_string())?;
    // ⚠ Its own key: a replacement's step, which puts back only the replaced rows, must not take this one in.
    let change = Change::part(format!("texture {name} shape"), before, |payload| {
        Some(&mut edited(payload)?.pack)
    });
    let (name, format) = (name.to_string(), format.format());
    let edit = match image {
        Some(_) => TextureEdit::Imported {
            name: name.clone(),
            format,
            mips,
            replaced: true,
        },
        None => TextureEdit::Reencoded {
            name: name.clone(),
            format,
            mips,
        },
    };
    Ok(((tr!("Replace {name}", name = name), change), edit))
}

/// The texture `name` names in `ttpf`, and its entry.
fn texture_of(ttpf: &TtpfDocument, name: &str) -> Option<(usize, Entry)> {
    let index = ttpf.index_of(name)?;
    Some((index, *ttpf.pack.entries.get(index)?))
}

/// The pack format `choice` makes of `image`, sRGB where the texture is; an automatic choice, or the format the texture reads as, keeps its own.
fn target(
    entry: &Entry,
    index: usize,
    choice: FormatChoice,
    image: &RgbaImage,
) -> Result<Format, String> {
    let own = entry.format();
    let kept = match choice {
        FormatChoice::Automatic => own,
        FormatChoice::Fixed(format) => own.filter(|own| own.format() == format),
    };
    if let Some(own) = kept {
        return Ok(own);
    }
    let srgb = own.is_some_and(|f| f.is_srgb());
    let format = choice.resolve(image);
    Format::of_grc(format, srgb).ok_or_else(|| {
        let format = format!("{format:?}");
        TtpfError::ReshapeFormat { index, format }.to_string()
    })
}

#[cfg(test)]
mod tests {
    use or_io::authoring::{FormatChoice, TextureBuildOptions};
    use or_io::codec::texture::{decode_level, GrcTextureFormat, RgbaImage};

    use crate::state::opening_a_ttpf::{cube, open, pack, save_as, written, SIDE};
    use crate::state::texture_edit::TextureEdit;
    use crate::state::textures::{self, TextureSource};
    use crate::state::{AppState, DocPayload, DocumentId};

    fn pack_of(state: &AppState, doc: DocumentId) -> or_io::gta6::TexturePack {
        let Some(DocPayload::Ttpf(ttpf)) = state.document(doc).map(|d| &d.payload) else {
            panic!("a .ttpf payload");
        };
        ttpf.pack.clone()
    }

    #[test]
    fn a_pack_texture_re_encoded_and_resized_moves_the_one_after_it_undoes_and_says_so_at_save() {
        const BLUE: [u8; 4] = [0, 0, 0xFF, 0xFF];
        let dir = tempfile::tempdir().expect("a scratch directory");
        let source = written(dir.path(), &pack(0xF800));
        let mut state = AppState::new();
        let doc = open(&mut state, source.clone());
        let opened = pack_of(&state, doc);
        let start = state.document(doc).expect("open").history.at();
        let Some(DocPayload::Ttpf(ttpf)) = state.document(doc).map(|d| &d.payload) else {
            panic!("a .ttpf payload");
        };
        let name = ttpf.name(0);
        let one = TextureBuildOptions {
            mip_levels: Some(1),
            ..TextureBuildOptions::default()
        };
        let at = TextureSource::Document;

        let dxt5 = FormatChoice::Fixed(GrcTextureFormat::DXT5);
        let edit = (state.reencode_texture_in_place(doc, at, &name, dxt5, &one))
            .expect("a pack's texture takes another format");
        assert!(
            matches!(edit, TextureEdit::Reencoded { mips: 1, .. }),
            "{edit:?}"
        );
        let moved = pack_of(&state, doc);
        assert!(moved.is_relaid());
        assert_eq!(moved.entries[0].format(), or_io::gta6::Format::of_dxgi(77));
        let end = moved.rows[moved.rows_of(0).expect("rows").end].virtual_address;
        assert_eq!(
            u64::from(moved.entries[1].page) << 12,
            end,
            "the next texture follows it"
        );
        assert!(moved.entries[1].page > opened.entries[1].page);

        let wide = RgbaImage {
            width: 2 * SIDE.0,
            height: SIDE.1,
            data: BLUE.repeat((2 * SIDE.0 * SIDE.1) as usize),
            is_srgb: false,
        };
        let dxt1 = FormatChoice::Fixed(GrcTextureFormat::DXT1);
        (state.import_texture_over(doc, at, &name, &wide, dxt1, &one))
            .expect("an image of another size is taken");
        let payload = &state.document(doc).expect("open").payload;
        let shown = textures::texture_at(payload, at, &name).expect("shown");
        let decoded = decode_level(&shown, 0).expect("decodes");
        assert_eq!((decoded.width, decoded.height), (wide.width, wide.height));
        assert!(decoded.data.chunks(4).all(|pixel| pixel == BLUE));
        let DocPayload::Ttpf(ttpf) = payload else {
            panic!("a .ttpf payload");
        };
        assert!(
            ttpf.refusal(1).is_some(),
            "the texture after it still says why it does not read"
        );

        let edited = pack_of(&state, doc);
        let done = state.document(doc).expect("open").history.at();
        state.go_to_step(doc, start);
        assert_eq!(pack_of(&state, doc).entries, opened.entries, "undone whole");
        assert!(!pack_of(&state, doc).is_relaid());
        state.go_to_step(doc, done);
        assert_eq!(pack_of(&state, doc).entries, edited.entries, "redone");

        let saved = dir.path().join("saved.ttpf");
        assert!(
            save_as(&mut state, doc, &saved),
            "{}",
            state.error_dialog_message
        );
        assert!(
            (state.toasts.iter()).any(|t| t.message.contains("no game has been seen to load")),
            "the save says the game has not loaded such a pack"
        );
        let reopened = or_io::gta6::TexturePack::open(&saved).expect("the saved pack opens");
        assert_eq!(reopened.entries, edited.entries);
        let texture = reopened
            .texture(0)
            .expect("the new texture reads from the new file");
        let decoded = decode_level(&texture, 0).expect("decodes");
        assert_eq!((decoded.width, decoded.height), (wide.width, wide.height));
        assert!(decoded.data.chunks(4).all(|pixel| pixel == BLUE));
        assert!(
            std::fs::read(&source).expect("read") == pack(0xF800),
            "the source is untouched"
        );
    }

    #[test]
    fn a_picture_of_another_size_on_a_coded_texture_is_resampled_to_it_and_written_coded() {
        use crate::state::opening_a_ttpf::{pack_of as pack_bytes, BODY};
        const BLUE: [u8; 4] = [0, 0, 0xFF, 0xFF];
        let red = [0x00, 0xF8, 0x00, 0xF8, 0, 0, 0, 0].repeat(BODY / 8);
        let coded = or_io::gta6::bcpack::encode::encode(1, &red, None);
        let mut coded = coded.expect("BC1 encodes");
        // A row starts at a 256-byte boundary, and a coded stream may end in zeros.
        coded.resize(coded.len().next_multiple_of(0x100), 0);
        let dir = tempfile::tempdir().expect("a scratch directory");
        let source = written(dir.path(), &pack_bytes(&[(0x238, 1, coded)]));
        let mut state = AppState::new();
        let doc = open(&mut state, source);
        let Some(DocPayload::Ttpf(ttpf)) = state.document(doc).map(|d| &d.payload) else {
            panic!("a .ttpf payload");
        };
        let name = ttpf.name(0);
        let wide = RgbaImage {
            width: 3 * SIDE.0,
            height: SIDE.1 / 2,
            data: BLUE.repeat((3 * SIDE.0 * SIDE.1 / 2) as usize),
            is_srgb: false,
        };
        let (at, auto) = (TextureSource::Document, FormatChoice::Automatic);
        let said = (state.import_texture_over(
            doc,
            at,
            &name,
            &wide,
            auto,
            &TextureBuildOptions::default(),
        ))
        .expect("the picture is resampled to the coded texture's size")
        .describe();
        assert!(said.contains("resampled from"), "{said}");
        assert!(said.contains("BCPack coder"), "{said}");
        let edited = pack_of(&state, doc);
        assert!(
            !edited.is_relaid(),
            "the texture keeps its size, format and mips"
        );
        assert_eq!(edited.recoded(0), Some(Ok(1)), "coded through BC1 again");

        let saved = dir.path().join("saved.ttpf");
        assert!(
            save_as(&mut state, doc, &saved),
            "{}",
            state.error_dialog_message
        );
        let reopened = or_io::gta6::TexturePack::open(&saved).expect("the saved pack opens");
        let rows = reopened.rows_of(0).expect("its rows");
        assert!(
            reopened.rows[rows].iter().all(|row| row.kind == 1),
            "BC1 rows"
        );
        let texture = reopened
            .texture(0)
            .expect("reads through BC1's built-in tables");
        let decoded = decode_level(&texture, 0).expect("decodes");
        assert_eq!((decoded.width, decoded.height), SIDE);
        let blue = |p: &[u8]| p[2] > 0xF0 && p[0] < 0x10 && p[1] < 0x10;
        assert!(decoded.data.chunks(4).all(blue), "the picture's pixels");
    }

    #[test]
    fn a_pack_cube_re_encoded_takes_the_format_in_every_face_and_undoes_whole() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let mut state = AppState::new();
        let doc = open(&mut state, written(dir.path(), &cube()));
        let opened = pack_of(&state, doc);
        let start = state.document(doc).expect("open").history.at();
        let Some(DocPayload::Ttpf(ttpf)) = state.document(doc).map(|d| &d.payload) else {
            panic!("a .ttpf payload");
        };
        let name = ttpf.name(0);
        let one = TextureBuildOptions {
            mip_levels: Some(1),
            ..TextureBuildOptions::default()
        };
        let at = TextureSource::Document;
        let dxt1 = FormatChoice::Fixed(GrcTextureFormat::DXT1);
        let edit = (state.reencode_texture_in_place(doc, at, &name, dxt1, &one))
            .expect("a cube takes another format");
        assert!(
            matches!(edit, TextureEdit::Reencoded { mips: 1, .. }),
            "{edit:?}"
        );
        let moved = pack_of(&state, doc);
        assert!(moved.is_relaid());
        assert_eq!(moved.entries[0].format(), or_io::gta6::Format::of_dxgi(71));
        let read = moved.texture(0).expect("the cube reads");
        assert_eq!((read.faces, read.levels), (6, 1));

        // One face's image of another size: the other five take their own top mips at its size.
        let wide = RgbaImage {
            width: 32,
            height: 32,
            data: [0, 0, 0xFF, 0xFF].repeat(32 * 32),
            is_srgb: false,
        };
        (state.import_texture_over(doc, at, &name, &wide, dxt1, &one))
            .expect("the cube takes the image's size");
        let read = pack_of(&state, doc).texture(0).expect("the cube reads");
        assert_eq!((read.width, read.height, read.faces), (32, 32, 6));
        let shown = decode_level(&read.face(0).expect("face 0"), 0).expect("decodes");
        assert!(shown
            .data
            .chunks(4)
            .all(|pixel| pixel == [0, 0, 0xFF, 0xFF]));
        state.go_to_step(doc, start);
        assert_eq!(pack_of(&state, doc).entries, opened.entries, "undone whole");
    }
}

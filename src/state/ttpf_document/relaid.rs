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

//! The maps the game's sky and its water draw from, read out of the install's `skydome.ytd` and `graphics.ytd`: the stars, the face of the moon, and the noise the clouds are cut from; the ripples and the foam.

use std::path::Path;
use std::sync::Arc;

use or_io::container::RpfCryptoProvider;
use or_renderer::game_shaders::dome::SkyTextures;
use or_renderer::game_shaders::drawable::first_level;
use or_renderer::game_shaders::mesh::Image;
use or_renderer::game_shaders::water::WaterTextures;

use super::textures::Texture;
use super::{DocPayload, DocumentKind};

/// The name of each map in the sky's dictionary.
const STARS: &str = "starfield";
const MOON: &str = "moon-new";
const NOISE: &str = "baseperlinnoise3channel";
const DETAIL: &str = "noise16_p";
const DITHER: &str = "dither";

/// The name of each map in the water's dictionary.
const BUMP: &str = "waterbump";
const BUMP2: &str = "waterbump2";
const FOAM: &str = "waterfoam";
const FOG: &str = "waterfog";
const WATER_NOISE: &str = "waternoise";

/// The first level of each of `names` in `bytes`, a dictionary as the install holds it, in the order asked; a map it lacks or one that will not decode is `None`.
fn first_levels(
    file: &str,
    bytes: &[u8],
    crypto: Arc<dyn RpfCryptoProvider>,
    names: &[&str],
) -> Vec<Option<Image>> {
    let payload =
        super::document_io::parse_payload(Path::new(file), DocumentKind::Ytd, bytes, crypto);
    tracing::info!(file, ok = payload.is_ok(), len = bytes.len());
    let Ok(DocPayload::Resource(asset)) = payload else {
        return vec![None; names.len()];
    };
    let textures: Vec<Texture> = match &asset {
        or_io::Asset::TextureDict(dict) => (dict.entries.iter().flatten())
            .map(|t| Texture::Owned(std::borrow::Cow::Borrowed(&**t)))
            .collect(),
        or_io::Asset::TextureDictGen9(dict) => (dict.entries.iter().flatten())
            .map(|t| Texture::Enhanced(std::borrow::Cow::Borrowed(&**t)))
            .collect(),
        _ => Vec::new(),
    };
    names
        .iter()
        .map(|name| {
            textures
                .iter()
                .find(|t| t.name().eq_ignore_ascii_case(name))
                .and_then(|t| first_level(t))
        })
        .collect()
}

/// The stars and the moon of `bytes`, the dictionary as the install holds it; a map it lacks or one that will not decode is left out.
pub(super) fn decode(bytes: &[u8], crypto: Arc<dyn RpfCryptoProvider>) -> SkyTextures {
    let [stars, moon, noise, detail, dither] = first_levels(
        "skydome.ytd",
        bytes,
        crypto,
        &[STARS, MOON, NOISE, DETAIL, DITHER],
    )
    .try_into()
    .expect("a map for each name");
    SkyTextures {
        stars,
        moon,
        noise,
        detail,
        dither,
    }
}

/// The ripples, the foam, the fog and the noise of the water in `bytes`, the dictionary of the shader library as the install holds it.
pub(super) fn decode_water(bytes: &[u8], crypto: Arc<dyn RpfCryptoProvider>) -> WaterTextures {
    let names = [BUMP, BUMP2, FOAM, FOG, WATER_NOISE];
    let [bump, bump2, foam, fog, noise] = first_levels("graphics.ytd", bytes, crypto, &names)
        .try_into()
        .expect("a map for each name");
    WaterTextures {
        bump,
        bump2,
        foam,
        fog,
        noise,
    }
}

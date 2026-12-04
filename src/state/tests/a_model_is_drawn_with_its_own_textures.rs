//! A model opened from a folder is drawn with the dictionary that belongs to it: the one of its
//! own name, or for a ped garment the variant chosen among the files that dress it; never the
//! one a model opened before it left open.
//!
//! ⚠ Each case opens real files in a real folder, because what is under test is which rows of a
//! folder's tree a model looks beside.

use or_io::codec::texture::GrcTextureFormat;
use or_io::gta5::gen8::GrcTexture;
use or_io::gta5::PgDictionary;
use or_io::Asset;

use crate::state::document::DocumentId;
use crate::state::tests::support::resources::{finish_load, node_at};
use crate::state::texture_resolution::{resolve, ResolutionRule};
use crate::state::{AppState, DocumentKind, Prefs};

/// A `.ytd` holding one 8×8 texture called `texture`.
fn ytd(texture: &str) -> Vec<u8> {
    let mut dict = PgDictionary::<GrcTexture>::default();
    let mut image = GrcTexture {
        name: texture.to_string(),
        width: 8,
        height: 8,
        depth: 1,
        mip_stride: 16,
        format: GrcTextureFormat::DXT1.to_raw_format(),
        mip_count: 1,
        backing_store: vec![0; 32],
        ..Default::default()
    };
    image.set_template_type(1 << 28);
    dict.insert(image);
    Asset::TextureDict(dict).to_bytes().expect("a dictionary")
}

struct Folder {
    _dir: tempfile::TempDir,
    state: AppState,
    folder: DocumentId,
}

impl Folder {
    fn of(files: &[(&str, Vec<u8>)]) -> Self {
        let dir = tempfile::tempdir().expect("a scratch folder");
        for (name, bytes) in files {
            std::fs::write(dir.path().join(name), bytes).expect("a file");
        }
        let mut state = AppState::from_prefs(Prefs::default());
        state.prefs.explorer = Default::default();
        state.open_folder(dir.path().to_path_buf());
        let folder = state.active_document.expect("the folder opens");
        Self {
            _dir: dir,
            state,
            folder,
        }
    }

    /// Open `name` as a click in Files does, and the document it leaves active.
    fn open(&mut self, name: &str) -> DocumentId {
        let node = node_at(&mut self.state, self.folder, name);
        self.state.clear_error();
        self.state.open_rpf_entry(self.folder, node);
        finish_load(&mut self.state).unwrap_or_else(|why| panic!("{name}: {why}"))
    }

    /// What the active model's first texture is drawn as, and by which rule.
    fn drawn_with(&self, asked: &str) -> Option<(String, ResolutionRule)> {
        let found = resolve(&self.state, None, None, asked)?;
        Some((found.texture.name().to_string(), found.origin.rule))
    }

    fn dictionaries(&self) -> usize {
        (self.state.documents.iter())
            .filter(|d| d.kind() == DocumentKind::Ytd)
            .count()
    }
}

/// A `.yft` holding no fragment.
fn yft() -> Vec<u8> {
    Asset::Fragment(or_io::gta5::GtaFragType::default())
        .to_bytes()
        .expect("a fragment")
}

#[test]
fn a_vehicle_opens_the_dictionaries_every_vehicle_shares_only_while_a_name_is_still_missing() {
    use crate::state::texture_resolution::report;
    let mut f = Folder::of(&[
        ("car.yft", yft()),
        ("car.ytd", ytd("own")),
        ("vehshare.ytd", ytd("generic")),
        ("vehshare_worn.ytd", ytd("worn")),
    ]);
    f.open("car.yft");
    assert!(f.state.try_auto_open_texture_sibling(), "car.ytd opens");
    assert!(
        !f.state.try_auto_open_shared_dictionary(),
        "no name is missing, so no shared dictionary is asked for"
    );
    let wanted = |names: &[&str]| {
        names
            .iter()
            .map(|n| (None, (*n).to_string()))
            .collect::<Vec<_>>()
    };
    f.state.textures.report = report(&f.state, None, wanted(&["generic", "worn"]), 1);
    assert_eq!(f.drawn_with("generic"), None);

    assert!(
        f.state.try_auto_open_shared_dictionary(),
        "vehshare.ytd opens"
    );
    assert!(
        f.drawn_with("generic").is_some(),
        "and answers for the name it holds"
    );
    assert_eq!(f.dictionaries(), 2);

    // `worn` is still missing, so the next one is asked for, once
    f.state.textures.report = report(&f.state, None, wanted(&["worn"]), 2);
    assert!(
        f.state.try_auto_open_shared_dictionary(),
        "vehshare_worn.ytd opens"
    );
    assert!(f.drawn_with("worn").is_some());
    f.state.textures.report = report(&f.state, None, wanted(&["nothing"]), 3);
    assert!(
        !f.state.try_auto_open_shared_dictionary(),
        "no one is asked twice, and the rest are not in the folder"
    );
}

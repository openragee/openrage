//! A recook of a source reads again every tab open on the file it wrote, in place, and what a model is drawn from.
//!
//! ⚠ Built with `AppState::from_prefs` and a project in a scratch folder: no install and no keys. Each
//! case cooks a textures source whose one image is dark red, opens the cooked `.ytd` as a tab, and
//! saves another image beside the DDS the way an image editor would.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use or_io::authoring::{FormatChoice, TextureBuildOptions};
use or_io::codec::texture::{decode_level, GrcTextureFormat, RgbaImage};
use or_io::gta5::{GtaDrawable, PgDictionary};
use or_io::Asset;

use crate::state::document::{Document, DocumentId};
use crate::state::tests::support::projects::{opened, png, row, until};
use crate::state::tests::support::resources::finish_load;
use crate::state::textures::{self, TextureListing};
use crate::state::workbench::AssetState;
use crate::state::{AppState, Prefs, TextureSource};

/// A project with a textures source cooked once, and its cooked file open as a tab.
struct Cooked {
    state: AppState,
    source: PathBuf,
    output: PathBuf,
    tab: DocumentId,
    /// Last, so the workers and the watchers are gone before their folder is.
    _dir: tempfile::TempDir,
}

fn a_cooked_tab() -> Cooked {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _) = opened(dir.path());
    until(&mut state, "the scan", |s| s.workbench.is_scanned());
    let source = row(&state, "logo").path.clone();
    let output = row(&state, "logo").output.clone().expect("an output");
    let mut cooked = Cooked {
        state,
        source,
        output,
        tab: crate::state::DocumentId(0),
        _dir: dir,
    };
    cooked.save("textures/logo.png");
    let (output, tab_of) = (
        cooked.output.clone(),
        row(&cooked.state, "logo").key.clone(),
    );
    until(&mut cooked.state, "the first cook", |s| {
        output.is_file() && s.workbench.state_of(row(s, "logo")) == AssetState::Cooked
    });
    cooked.state.open_asset(&tab_of, None);
    cooked.tab = finish_load(&mut cooked.state).expect("the cooked file opens as a tab");
    cooked
}

impl Cooked {
    /// What the watcher reports when `file` in the source is saved.
    fn save(&mut self, file: &str) {
        let long_ago = Instant::now() - Duration::from_secs(1);
        let path = self.source.join(file);
        self.state.workbench.file_saved(path, long_ago);
    }

    /// The image editor saves another image beside the DDS.
    fn save_an_image(&mut self, shade: u8) {
        png(&self.source.join("textures/logo.png"), shade);
        self.save("textures/logo.png");
    }

    fn tab(&self) -> &Document {
        self.state.document(self.tab).expect("the tab is open")
    }

    fn first_texture(&self) -> (String, TextureSource) {
        let TextureListing::Textures { textures, source } =
            textures::textures_in(&self.tab().payload, None)
        else {
            panic!("the tab holds no textures");
        };
        (textures[0].name.clone(), source)
    }

    /// A step the person made in the tab: another image over the texture.
    fn replace_the_texture(&mut self) {
        let (name, source) = self.first_texture();
        let image = RgbaImage::new(8, 8);
        let dxt5 = FormatChoice::Fixed(GrcTextureFormat::DXT5);
        let options = TextureBuildOptions::default();
        let tab = self.tab;
        let done = self
            .state
            .import_texture_over(tab, source, &name, &image, dxt5, &options);
        done.expect("the tab's dictionary takes another image");
    }
}

fn red_of(state: &AppState, tab: DocumentId) -> u8 {
    let payload = &state.document(tab).expect("the tab is open").payload;
    let TextureListing::Textures { textures, source } = textures::textures_in(payload, None) else {
        panic!("the tab holds no textures");
    };
    let texture = textures::texture_at(payload, source, &textures[0].name).expect("the texture");
    decode_level(&texture, 0).expect("it decodes").data[0]
}

#[test]
fn a_tab_with_unsaved_edits_waits_for_an_answer_and_is_then_read_again() {
    let mut c = a_cooked_tab();
    c.replace_the_texture();
    let (tab, epoch) = (c.tab, c.tab().payload_epoch());
    assert!(c.tab().dirty);

    c.save_an_image(200);
    until(&mut c.state, "the question", |s| {
        !s.prompts.reload_conflicts.is_empty()
    });
    assert_eq!(c.state.prompts.reload_conflicts, [c.output.clone()]);
    assert_eq!(
        c.tab().payload_epoch(),
        epoch,
        "the edits were replaced before the answer"
    );
    assert!(c.tab().dirty);

    c.state.answer_reload_conflicts(true);
    assert!(red_of(&c.state, tab) > 150, "the answer was to reload");
    assert!(!c.tab().dirty);
}

/// A `.ydd` holding `entries` empty drawables.
fn ydd(entries: u32) -> Vec<u8> {
    let mut dict = PgDictionary::<GtaDrawable>::default();
    for code in 0..entries {
        dict.codes.push(code);
        dict.entries.push(Some(Box::default()));
    }
    Asset::DrawableDict(dict)
        .to_bytes()
        .expect("a drawable dictionary")
}

#[test]
fn a_plugin_is_served_the_file_a_reload_left_and_not_the_one_before() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("model.ydd");
    std::fs::write(&path, ydd(1)).unwrap();
    let mut state = AppState::from_prefs(Prefs::default());
    state.load_file(path.clone());
    let tab = finish_load(&mut state).expect("the model opens");
    let before = state.served_file(tab).expect("the file it would save");

    std::fs::write(&path, ydd(3)).unwrap();
    assert_eq!(state.reload_open_file(&path, false), Ok(1));

    let after = state.served_file(tab).expect("the file it would save");
    assert!(
        !Arc::ptr_eq(&before, &after) && before != after,
        "the plugin is still served the bytes of the file before the reload"
    );
}

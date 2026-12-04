//! A shell on a clothing project, and the rows and typing of its list.

use crate::ui::commands::{self, Action};
use crate::ui::tests::support::shell::{a_clothing_shell, names, Shell};
use or_io::codec::texture::GrcTextureFormat;
use or_io::decl::File;
use or_io::gta5::gen8::GrcTexture;
use or_io::gta5::PgDictionary;
use or_wardrobe::{Component, Ped, Slot};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(crate) const C: &str = "mp_m_freemode_01_mp_m_demo";

pub(crate) const JBIB: Slot = Slot::Component(Component::Jbib);

/// A texture dictionary of one `side` by `side` block-compressed texture, whose pixels `shade` decides.
pub(crate) fn ytd(side: u16, shade: u8) -> Vec<u8> {
    let format = GrcTextureFormat::DXT1;
    let wide = u32::from(side);
    let texture = GrcTexture {
        name: "tex".into(),
        width: side,
        height: side,
        depth: 1,
        mip_count: 1,
        mip_stride: u16::try_from(format.gen8_mip_stride(wide)).unwrap(),
        format: format.to_raw_format(),
        backing_store: vec![shade; format.total_size(wide, wide, 1) as usize],
        ..Default::default()
    };
    PgDictionary {
        codes: vec![or_io::string_hash(b"tex")],
        entries: vec![Some(Box::new(texture))],
        ..Default::default()
    }
    .to_bytes()
    .unwrap()
}

/// Whether every edit has been taken in: a rescan can show a change before the worker's answer, and the answer is what puts its step on the Undo stack.
pub(crate) fn idle(shell: &Shell) -> bool {
    shell.state.workbench.wardrobe.is_idle()
}

/// A clothing shell holding `n` jackets, jbib 000 on, each with a real 16 by 16 texture; none is selected.
pub(crate) fn with_jackets(dir: &Path, n: u32) -> Shell {
    let mut shell = a_clothing_shell(dir);
    until(&mut shell, "the pack", |s| {
        s.state.wardrobe_pack().is_some()
    });
    let panel = crate::ui::panels::wardrobe::drop_rect(&shell.state).expect("the panel is drawn");
    let mut list: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..n {
        list.push((
            format!("{C}^jbib_{i:03}_u.ydd"),
            format!("jacket {i}").into_bytes(),
        ));
        list.push((
            format!("{C}^jbib_diff_{i:03}_a_uni.ytd"),
            ytd(16, 10 + i as u8),
        ));
    }
    let refs: Vec<(&str, &[u8])> = list
        .iter()
        .map(|(name, body)| (name.as_str(), body.as_slice()))
        .collect();
    shell.drop_files(panel.center(), put(dir, &refs));
    until(&mut shell, "the jackets", |s| {
        garments(s) == n as usize && idle(s)
    });
    // The drop left the pointer on the list, where resting would put a tooltip on screen.
    shell.draw(vec![egui::Event::PointerMoved(egui::pos2(1.0, 1.0))]);
    shell.settled();
    shell
}

/// The pack the Wardrobe shows, read.
pub(crate) fn read(shell: &Shell) -> &crate::state::workbench::PackRead {
    (shell.state.wardrobe_pack())
        .and_then(|p| p.read.as_ref().ok())
        .expect("the pack reads")
}

/// The id of the garment at place `place` of the jackets.
pub(crate) fn id_at(shell: &Shell, place: u32) -> String {
    let read = read(shell);
    let placed = (read.allocation.in_slot(Ped::Male, JBIB))
        .find(|p| p.position == place)
        .unwrap_or_else(|| panic!("no jacket at {place}"));
    read.wardrobe.garments[placed.garment].id.clone()
}

/// How many rows the list draws: its buttons, not a tooltip's label that says a row's name again.
pub(crate) fn rows(shell: &Shell) -> usize {
    (shell.described.iter())
        .filter(|w| w.role == egui::accesskit::Role::Button)
        .filter(|w| w.name.as_deref().is_some_and(|n| n.contains(", place 0")))
        .count()
}

/// The text typed into the field named `field`, which a click focuses.
pub(crate) fn type_into(shell: &mut Shell, field: &str, text: &str) {
    // ⚠ The field, and not a label of the same name beside it: a label is a widget too, and which of the two a frame lists first is no order a test may lean on.
    let at = (shell.described.iter())
        .find(|w| w.name.as_deref() == Some(field) && w.role != egui::accesskit::Role::Label)
        .unwrap_or_else(|| panic!("no field named `{field}`: {:?}", names(shell)))
        .bounds
        .center();
    shell.click(at);
    shell.draw(vec![egui::Event::Text(text.to_string())]);
    shell.settled();
}

pub(crate) fn run(shell: &mut Shell, action: Action) {
    let ctx = shell.ctx.clone();
    commands::run_action(&mut shell.state, &ctx, action);
    shell.settled();
}

pub(crate) fn until(shell: &mut Shell, what: &str, done: impl Fn(&Shell) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        shell.state.poll_workbench();
        shell.draw(Vec::new());
        if done(shell) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{what} never happened: {:?}",
            names(shell)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(crate) fn garments(shell: &Shell) -> usize {
    (shell.state.wardrobe_pack())
        .and_then(|p| p.read.as_ref().ok())
        .map_or(0, |read| read.wardrobe.garments.len())
}

pub(crate) fn put(dir: &Path, list: &[(&str, &[u8])]) -> Vec<PathBuf> {
    list.iter()
        .map(|(name, body)| {
            let path = dir.join("drop").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, or_source::sample::build_game_file(name, body)).unwrap();
            path
        })
        .collect()
}

pub(crate) fn click_on(shell: &mut Shell, name: &str) {
    // A button that carries an icon is named with it in front.
    let widget = (shell.described.iter())
        .find(|w| w.name.as_deref() == Some(name))
        .or_else(|| {
            (shell.described.iter()).find(|w| {
                w.role == egui::accesskit::Role::Button
                    && w.name.as_deref().is_some_and(|n| n.ends_with(name))
            })
        })
        .unwrap_or_else(|| panic!("nothing is named `{name}`: {:?}", names(shell)));
    let at = widget.bounds.center();
    shell.click(at);
    shell.settled();
}

/// A shell on a pack of two jackets, the first with two textures, and the first one selected.
pub(crate) fn a_shell_with_two_jackets(dir: &Path) -> (Shell, PathBuf) {
    let mut shell = a_clothing_shell(dir);
    until(&mut shell, "the pack", |s| {
        s.state.wardrobe_pack().is_some()
    });
    let panel = crate::ui::panels::wardrobe::drop_rect(&shell.state).expect("the panel is drawn");
    shell.drop_files(
        panel.center(),
        put(
            dir,
            &[
                (&format!("{C}^jbib_000_u.ydd"), b"jacket 0"),
                (&format!("{C}^jbib_diff_000_a_uni.ytd"), b"red"),
                (&format!("{C}^jbib_diff_000_b_uni.ytd"), b"blue"),
                (&format!("{C}^jbib_001_u.ydd"), b"jacket 1"),
                (&format!("{C}^jbib_diff_001_a_uni.ytd"), b"green"),
            ],
        ),
    );
    until(&mut shell, "the jackets", |s| garments(s) == 2);
    let module = shell.state.wardrobe_module_id().unwrap();
    let first = (shell.state.wardrobe_pack())
        .and_then(|p| p.read.as_ref().ok())
        .map(|read| read.wardrobe.garments[0].id.clone())
        .unwrap();
    shell.state.show_garment(&module, first);
    shell.settled();
    (shell, dir.join("demo").join("clothing"))
}

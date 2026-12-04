//! The Project workspace's panels as they are drawn: how they count, what the quick look shows and where it
//! sits, the filter, the rows of Problems, a missing member and an id two folders share, and what a narrow
//! window keeps, read through AccessKit from whole frames of the shell.

use crate::state::ThemeChoice;
use crate::ui::dock::Workspace;
use crate::ui::tests::support::project_screens::{a_project_shell, until, write};
use crate::ui::tests::support::shell::{shows, Shell};

/// Whether some widget says `text`, whatever breaks its layout put between the words.
fn says(shell: &Shell, text: &str) -> bool {
    let bare = |text: &str| text.split_whitespace().collect::<String>();
    let wanted = bare(text);
    crate::ui::tests::support::shell::names(shell)
        .iter()
        .any(|name| bare(name).contains(&wanted))
}

/// A textures source `name` in the project's `sources/` holding one 8 by 4 PNG called `logo.png`, and the folder.
fn a_source_of_one_png(project_folder: &std::path::Path, name: &str) -> std::path::PathBuf {
    use or_source::asset::{folder_name, AssetManifest, How, Origin, MANIFEST};
    let dir = project_folder
        .join("sources")
        .join(folder_name(name, or_source::textures::KIND));
    let origin = Origin {
        how: How::Authored,
        from_game: false,
        virtual_path: None,
        game_build: None,
        sha256: None,
        cooked_sha256: None,
        extra: Default::default(),
    };
    let manifest = AssetManifest::new(
        or_source::textures::KIND,
        name,
        or_io::Generation::Gen8,
        origin,
    )
    .expect("a manifest");
    write(&dir.join(MANIFEST), manifest.to_text().as_bytes());
    write(
        &dir.join(or_source::textures::RULES),
        br#"{"textures": []}"#,
    );
    let mut image = or_io::codec::texture::RgbaImage::new(8, 4);
    for y in 0..4 {
        for x in 0..8 {
            image.set_pixel(x, y, [(x * 32) as u8, (y * 64) as u8, 17, 255]);
        }
    }
    let png = or_io::codec::texture::encode_png(&image).expect("a PNG");
    write(&dir.join("textures/logo.png"), &png);
    dir
}

/// Frames of a window of `size` until `done`.
fn until_sized(shell: &mut Shell, size: (u32, u32), what: &str, done: impl Fn(&Shell) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        shell.state.poll_workbench();
        shell.draw_sized(size, Vec::new());
        if done(shell) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{what} never happened: {:?}",
            crate::ui::tests::support::shell::names(shell)
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Every control of Properties that acts on the selected asset.
const PROPERTIES_BUTTONS: [&str; 3] = ["Open in", "Reveal asset", "Compile again"];

#[test]
fn the_quick_look_draws_the_texture_and_says_what_the_asset_is_and_never_covers_its_buttons() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let mut shell = a_project_shell(dir.path(), ThemeChoice::Dark);
    let folder = or_project::project_folder(&shell.state.project_path.clone().expect("a project"));
    a_source_of_one_png(&folder, "logo");
    shell.state.workbench.want_scan();
    until(&mut shell, "the source's row", |s| {
        s.state
            .workbench
            .rows()
            .iter()
            .any(|row| row.name == "logo")
    });
    let key = (shell.state.workbench.rows().iter())
        .find(|row| row.name == "logo")
        .expect("the source's row")
        .key
        .clone();
    shell.state.active_workspace = Workspace::Project;
    shell.state.select_asset(Some(key));
    shell.state.workbench.quick_look = true;
    let size = (900, 700);
    until_sized(&mut shell, size, "the picture", |s| {
        shows(s, "Picture of logo.png")
    });

    // Properties states which files the texture compiles from, and the quick look says them too in a line of its own, so an asset can be known without Properties: what it is, and the textures it holds.
    let named = |shell: &Shell, name: &str| {
        (shell.described.iter())
            .filter(|w| w.name.as_deref() == Some(name))
            .count()
    };
    assert!(
        says(&shell, "logo.png (image)"),
        "{:?}",
        crate::ui::tests::support::shell::names(&shell)
    );
    assert_eq!(
        named(&shell, "Textures: logo.png"),
        1,
        "the quick look lists the textures of the source: {:?}",
        crate::ui::tests::support::shell::names(&shell)
    );
    assert!(
        says(&shell, "Textures source  ·  "),
        "the quick look says what the asset is: {:?}",
        crate::ui::tests::support::shell::names(&shell)
    );
    assert_eq!(
        named(&shell, "logo.png, 8 by 4"),
        1,
        "the quick look captions the picture with its file and size"
    );

    // ⚠ The quick look sits in the Assets table's panel: nothing of it is where a button of Properties is.
    let look: Vec<egui::Rect> = (shell.described.iter())
        .filter(|w| {
            w.name.as_deref().is_some_and(|n| {
                n.starts_with("Quick look")
                    || n.starts_with("Picture of")
                    || n == "Close quick look"
            })
        })
        .map(|w| w.bounds)
        .collect();
    assert!(
        look.len() >= 3,
        "the quick look draws its title, its picture and its close button: {look:?}"
    );
    for button in PROPERTIES_BUTTONS {
        let at = (shell.described.iter())
            .find(|w| w.name.as_deref().is_some_and(|n| n.starts_with(button)))
            .unwrap_or_else(|| panic!("Properties has no `{button}`"))
            .bounds;
        assert!(
            look.iter().all(|rect| !rect.intersects(at)),
            "the quick look covers `{button}` at {at:?}: {look:?}"
        );
    }
}

#[test]
fn the_ux_design_says_the_rows_and_the_quick_look_the_panels_draw() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("docs/direction/Workbench_UX_Design.md");
    let doc = std::fs::read_to_string(path).expect("the UX design");
    // A content reads `word · what it holds` whether it is linked or not, and an addon ped content counts its peds.
    for drawn in ["`Clothing · 1 garment`", "`Addon ped · 2 peds`"] {
        assert!(
            doc.contains(drawn),
            "the design does not say the row `{drawn}`"
        );
    }
    for stale in [
        "· link`",
        "ped(s)",
        "the textures a source or a garment holds",
    ] {
        assert!(!doc.contains(stale), "the design still says `{stale}`");
    }
}

#[test]
fn the_ux_design_says_one_way_that_open_in_offers_every_workspace_and_greys_none() {
    let doc = include_str!("../../../docs/direction/Workbench_UX_Design.md");
    assert!(
        doc.contains("none is greyed"),
        "the design no longer says that none is greyed"
    );
    let stale = "greys the ones that do not show the asset";
    assert!(!doc.contains(stale), "the design still says `{stale}`");
}

#[test]
fn a_project_with_nothing_in_it_offers_one_next_action_and_says_where_the_other_doors_are() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let mut draft = crate::state::front_door::NewProject::new(
        crate::state::front_door::Template::Files,
        dir.path().to_path_buf(),
    );
    draft.set_name("bare".into());
    let file = draft.create().expect("a project").file;
    let mut shell = Shell::new(ThemeChoice::Dark);
    shell.state.load_project_from(file);
    shell.state.active_workspace = Workspace::Project;
    until(&mut shell, "the landing", |s| {
        s.state.workbench.is_scanned() && shows(s, "holds no files yet")
    });

    // ⚠ One filled door and two quiet ones, each with a line under it that says what it takes, and no menu named: the doors are buttons.
    let mut landing_buttons: Vec<_> = (shell.described.iter())
        .filter(|w| w.role == egui::accesskit::Role::Button)
        .filter_map(|w| w.name.as_deref())
        .filter(|n| ["Add files…", "Add a clothing pack…", "Import game files…"].contains(n))
        .collect();
    landing_buttons.sort_unstable();
    assert_eq!(
        landing_buttons,
        ["Add a clothing pack…", "Add files…", "Import game files…"],
        "{:?}",
        crate::ui::tests::support::shell::names(&shell)
    );
    assert!(
        shows(&shell, "You can also drop files or folders here"),
        "{:?}",
        crate::ui::tests::support::shell::names(&shell)
    );
    assert!(
        !shows(&shell, "Project menu"),
        "no sentence sends a person to a menu for a door that is a button: {:?}",
        crate::ui::tests::support::shell::names(&shell)
    );
    assert!(!shell.state.has_clothing());
}

/// Clicks the button named `button` that is on the row of Problems whose link is named `link`.
fn click_on_the_row_of(shell: &mut Shell, link: &str, button: &str) {
    let row = shell
        .described
        .iter()
        .find(|w| w.role == egui::accesskit::Role::Link && w.name.as_deref() == Some(link))
        .unwrap_or_else(|| panic!("no row of Problems about `{link}`"))
        .bounds
        .center()
        .y;
    let at = (shell.described.iter())
        .find(|w| {
            w.role == egui::accesskit::Role::Button
                && w.name.as_deref() == Some(button)
                && (w.bounds.center().y - row).abs() < 4.0
        })
        .unwrap_or_else(|| panic!("no `{button}` on the row of `{link}`"))
        .bounds
        .center();
    shell.click(at);
    shell.settled();
}

/// Copies the folder `from` to `to`, as a file manager does.
fn copy_folder(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Whether some finding of the project offers a new id.
fn offers_a_new_id(shell: &Shell) -> bool {
    (shell.state.workbench.findings().iter()).any(|f| f.fixes.iter().any(|x| x.label() == "New id"))
}

#[test]
fn a_source_copied_by_hand_is_an_error_on_each_folder_and_new_id_on_the_copy_leaves_the_original_alone(
) {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let mut shell = a_project_shell(dir.path(), ThemeChoice::Dark);
    let folder = or_project::project_folder(&shell.state.project_path.clone().expect("a project"));
    let original = a_source_of_one_png(&folder, "logo");
    // ⚠ A file manager names a copy `logo - Copy`, and the table lists `logo copy` before `logo.`: the copy is the first row.
    let copy = folder.join("sources").join("logo copy.textures.src");
    copy_folder(&original, &copy);
    shell.state.workbench.want_scan();
    shell.state.active_workspace = Workspace::Project;
    until(&mut shell, "the rows of Problems", |s| {
        offers_a_new_id(s) && says(s, "logo copy.textures.src")
    });
    let id_of = |dir: &std::path::Path| {
        or_source::asset::Source::open(dir)
            .expect("a source")
            .manifest
            .id
    };
    let id = id_of(&original);
    assert_eq!(id, id_of(&copy), "a copy keeps the id");

    // Nothing in either folder says which is the copy, so each row can be given the new id and the message calls neither one.
    let buttons = (shell.described.iter())
        .filter(|w| w.role == egui::accesskit::Role::Button && w.name.as_deref() == Some("New id"))
        .count();
    assert_eq!(
        buttons,
        2,
        "{:?}",
        crate::ui::tests::support::shell::names(&shell)
    );
    assert!(
        says(
            &shell,
            "logo copy.textures.src and logo.textures.src come from the same file"
        ),
        "{:?}",
        crate::ui::tests::support::shell::names(&shell)
    );
    assert!(!says(&shell, "is a copy of"));

    click_on_the_row_of(&mut shell, "logo copy.textures.src", "New id");

    until(&mut shell, "the problem to go", |s| !offers_a_new_id(s));
    assert_eq!(id_of(&original), id, "the original keeps its id");
    assert_ne!(id_of(&copy), id, "the copy has an id of its own");
}

//! Nothing writes inside a game install without asking the edit gate.
//!
//! ⚠ A gate keyed on a hand-written list of ~100 famous basenames matched **27
//! of 172** `.rpf` files in a Legacy install and 27 of 169 in Enhanced, missing
//! **82 `dlc.rpf`** and **4 `dlc1.rpf`** under `update/x64/dlcpacks/`: 84% of
//! what it was for only looked protected. The gate classifies by install root.

use std::path::Path;

use crate::state::prefs::EditMode;

/// Every write path asks the gate.
///
/// ⚠ `WRITES` names each function that can put bytes on disk inside an install,
/// and each body is read from the source; a new write path must be added to it.
/// `save_active_document`'s loose-file branch and `save_active_document_as`
/// once went straight to `spawn_save` without asking, while a basename list
/// naming `commandline.txt` and `gta5.exe` made them look covered.
#[test]
fn the_gate_stands_in_front_of_every_write() {
    /// (file, function, why it is a write)
    const WRITES: &[(&str, &str, &str)] = &[
        (
            "file_io/mod.rs",
            "save_active_document",
            "Ctrl+S on a loose file, which reaches spawn_save",
        ),
        (
            "file_io/mod.rs",
            "save_active_document_as",
            "Save As to a path the picker offered",
        ),
        (
            "file_io/mod.rs",
            "save_dirty_archives",
            "rebuilding and replacing an archive on disk",
        ),
        (
            "os_drop.rs",
            "bring_paths_into_folder",
            "files and folders dropped from Explorer into an archive folder",
        ),
        (
            "extract_job.rs",
            "extract_rpf_nodes",
            "writing an archive's entries into a directory a picker chose, \
             which is the one write whose target the user aims freely",
        ),
        (
            "files_view/mod.rs",
            "export_rpf_node_as",
            "writing one archive entry to a file a Save dialog named",
        ),
        (
            "convert.rs",
            "write_conversion",
            "writing what a conversion made to the file or folder a dialog named",
        ),
        (
            "dlc_pack.rs",
            "create_dlc_pack",
            "building a DLC pack into the folder a dialog named",
        ),
        (
            "gltf.rs",
            "write_gltf",
            "writing a glTF export, and the .bin and textures beside it, where a dialog named",
        ),
        (
            "save_destination.rs",
            "save_entry_to",
            "saving a document opened from an archive into the archive, a \
             loose file or the overlay, whichever the user chose",
        ),
        (
            "overlay_copy.rs",
            "answer_overlay_copy",
            "copying a shipped archive into the mods overlay",
        ),
        (
            "mod_manager.rs",
            "answer_mod_move",
            "moving a mod's folder between the mods overlay and mods_",
        ),
        (
            "install_journal.rs",
            "undo_install_steps",
            "undoing steps of the install journal, which moves files back inside the install",
        ),
        (
            "asi_manager.rs",
            "apply_asi_action",
            "enabling, disabling, installing or removing an ASI plugin in the game folder",
        ),
        (
            "rpf/rpf_tree.rs",
            "rpf_add_folder",
            "a folder in an archive",
        ),
        (
            "rpf/rpf_tree.rs",
            "rpf_rename_node",
            "renaming an archive entry",
        ),
        (
            "rpf/rpf_tree.rs",
            "rpf_delete_node",
            "deleting an archive entry",
        ),
        (
            "delete_prompt.rs",
            "answer_delete",
            "the delete itself, once its question is answered",
        ),
        (
            "rpf/rpf_moves.rs",
            "rpf_move_nodes",
            "moving archive entries or files on disk, one row or several",
        ),
        (
            "rpf/rpf_tree.rs",
            "rpf_import_file_to_folder",
            "importing a file into an archive",
        ),
        ("mod.rs", "rpf_add_empty_file", "a new file in an archive"),
        (
            "clipboard/mod.rs",
            "paste_rows",
            "pasting copied rows into an archive or a folder, and taking a cut's away",
        ),
        (
            "undo.rs",
            "may_write",
            "an undo or redo of a paste's cut, writing the cut file back or sending it to the bin",
        ),
        (
            "defrag_job.rs",
            "defragment_archive",
            "rebuilding an archive in place without its slack",
        ),
        (
            "defrag_job.rs",
            "answer_defrag",
            "the defragment's write, asked again once the preview is answered",
        ),
        (
            "batch.rs",
            "batch_export",
            "writing what a batch makes of the rows into the folder a picker chose",
        ),
        (
            "overlay_refresh.rs",
            "refresh_overlay_copy",
            "rebuilding an overlay copy from the patched archive",
        ),
        (
            "gta6/bodies/gta6_resource_save/mod.rs",
            "save_edited_resource",
            "saving a GTA VI resource file's edited sections over it",
        ),
        (
            "rpf/rpf9_scan/mod.rs",
            "extract_scanned_bodies",
            "writing the bodies a scan found into the folder a picker chose",
        ),
        (
            "gta6/modding/batch_export.rs",
            "gta6_batch_export",
            "writing GTA VI files as people open them into the folder a picker chose",
        ),
        (
            "gta6/modding/text_search/mod.rs",
            "save_gta6_text_edits",
            "writing copies of GTA VI archives with edited texts into the folder a picker chose",
        ),
        (
            "gta6/modding/mod_package/mod.rs",
            "make_gta6_package_in",
            "writing a GTA VI mod package into the folder a picker chose",
        ),
        (
            "rpf/rpf9_scan/rpf9_table/gta6_archive_save/mod.rs",
            "write_copy_on_worker",
            "writing a copy of a GTA VI archive with edits to the path a picker chose",
        ),
        (
            "convert.rs",
            "export_awc_wav_to",
            "writing a decoded AWC WAV stream to a path a picker chose",
        ),
        (
            "convert.rs",
            "export_awc_ogg_to",
            "writing GTA VI AWC Ogg Opus streams into a folder a picker chose",
        ),
        (
            "media_playback.rs",
            "awc_opus_decode",
            "decoding an Opus stream to a WAV path a picker chose",
        ),
        (
            "scaleform.rs",
            "export_gfx_swf",
            "writing a Scaleform movie as an SWF to a path a picker chose",
        ),
        (
            "search_session.rs",
            "export_search_results",
            "writing search results TSV to a path a picker chose",
        ),
        (
            "gta6/textures/gta6_textures.rs",
            "export_texture_to",
            "writing a texture as PNG or DDS to a path a picker chose",
        ),
        (
            "gta6/textures/gta6_textures.rs",
            "export_bound_texture",
            "writing a bound GTA VI texture to a path a picker chose",
        ),
        (
            "workbench/problems_actions.rs",
            "export_problems",
            "writing the workbench Problems list to a path a picker chose",
        ),
        (
            "workbench/problems_actions.rs",
            "export_rules",
            "writing the Wardrobe rules list to a path a picker chose",
        ),
        (
            "workbench/wardrobe_operations.rs",
            "package_garment",
            "writing a garment package into a folder a picker chose",
        ),
        (
            "workbench/wardrobe_operations.rs",
            "export_files",
            "writing exported garment or variation files into a folder a picker chose",
        ),
        (
            "workbench/dressed/catalogue.rs",
            "begin_catalogue",
            "writing dressed garment catalogue or review pictures into a folder a picker chose",
        ),
        (
            "front_door/mod.rs",
            "save_project_as_template",
            "writing a project template JSON file to a path a picker chose",
        ),
        (
            "gta6/characters/mod.rs",
            "save_character_picture",
            "writing the character's picture as a PNG to a path a picker chose",
        ),
        (
            "gta6/characters/mod.rs",
            "export_character_gltf",
            "writing the character as a glTF binary to a path a picker chose",
        ),
        (
            "workbench/power.rs",
            "export_pack_package",
            "writing a clothing pack as one package file to a path a picker chose",
        ),
        (
            "project_io.rs",
            "save_project_to",
            "writing the project file, to a path a picker chose on Save project as",
        ),
        // ⚠ Not `answer_gta6_apply` in `gta6_modding/mod_package_install.rs`: installing a
        // package is the one write into GTA VI's install, which the gate refuses in every
        // mode, and it is asked by a question of its own.
    ];

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/state");
    for (file, function, why) in WRITES {
        let text =
            std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("read {file}: {e}"));
        let body = function_body(&text, function)
            .unwrap_or_else(|| panic!("{file} no longer has `{function}` — {why}"));

        // ⚠ Not `retail_guard_for(`: asking it only whether to prompt let a
        // refusal fall through to the write.
        let asks = body.contains("gate_permits(")
            || body.contains("gate_permits_unasked(")
            || body.contains("gate_tree_edit(");
        assert!(
            asks,
            "`{function}` in {file} writes ({why}) and does not consult the edit \
             gate. Call `self.gate_permits(Some(&path))` and route \
             `GateOutcome::Confirm` through `pending_retail_edit`.\n\n\
             Two functions were in exactly this state before R25, and the guard \
             beside them made them look covered."
        );
    }

    // The gate must also be the only thing that decides, so the raw predicate
    // stays out of the write paths.
    let file_io = std::fs::read_to_string(dir.join("file_io/mod.rs")).expect("file_io/mod.rs");
    let stray = file_io.matches("classify(").count();
    assert!(
        stray <= 1,
        "file_io.rs calls `classify` {stray} times. Deciding inline \
         reimplements the mode check — ask `gate_permits` so the answer comes \
         from one place and the refusal is reported one way."
    );
}

/// Every prompt the gate can raise has somewhere to be applied.
///
/// ⚠ A `PendingRetailEdit` variant with no arm in `apply_pending_retail_edit` is
/// a write that the user confirms and that then silently does not happen — worse
/// than an ungated write, because they believe it landed.
#[test]
fn every_confirmable_action_can_be_applied() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/state");
    let prompts =
        std::fs::read_to_string(dir.join("pending_prompts.rs")).expect("pending_prompts.rs");
    let tree = std::fs::read_to_string(dir.join("rpf/rpf_tree.rs")).expect("rpf/rpf_tree.rs");

    let declared = variants_of(&prompts, "pub enum PendingRetailEdit");
    assert!(
        declared.len() >= 8,
        "found only {} PendingRetailEdit variant(s), which is not this enum: {declared:?}",
        declared.len()
    );

    let applied = function_body(&tree, "apply_pending_retail_edit")
        .expect("rpf_tree.rs must still have apply_pending_retail_edit");
    for variant in &declared {
        assert!(
            applied.contains(&format!("PendingRetailEdit::{variant}")),
            "`{variant}` can be raised and has no arm in \
             `apply_pending_retail_edit`, so confirming it does nothing at all"
        );
    }
}

/// A refused write to a shipped archive offers the overlay copy instead.
///
/// ⚠ Only where the mode lets the overlay be written: offering a copy the gate
/// would then refuse is a dialog that ends in a second refusal.
#[test]
fn an_edit_outside_the_overlay_offers_the_copy() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let install = tmp.path().join("GTAV");
    std::fs::create_dir_all(install.join("update")).expect("install dirs");
    std::fs::write(install.join("gta5.exe"), b"an install marker").expect("marker");
    let shipped = install.join("update").join("update.rpf");
    std::fs::write(&shipped, b"shipped archive").expect("archive");

    let mut state = crate::state::AppState::new();
    state.prompts.retail_edit_session_allow = false;
    state.prefs.edit_mode = EditMode::Overlay;
    assert!(matches!(
        state.gate_permits(Some(&shipped)),
        crate::state::GateOutcome::Refused
    ));
    let offer = state
        .bg
        .overlay_copy
        .offer
        .clone()
        .expect("a refused write to a shipped archive must offer the overlay copy");
    assert_eq!(offer.source, shipped);
    assert_eq!(
        offer.dest,
        install.join("mods").join("update").join("update.rpf")
    );

    state.bg.overlay_copy.offer = None;
    state.prefs.edit_mode = EditMode::ReadOnly;
    assert!(matches!(
        state.gate_permits(Some(&shipped)),
        crate::state::GateOutcome::Refused
    ));
    assert_eq!(state.bg.overlay_copy.offer, None);
}

/// Saving or editing a shipped archive in the mounted install is refused and offers the copy.
///
/// ⚠ The tree's writes once asked the gate only whether to prompt, so a refusal
/// fell through and the save replaced the shipped archive.
#[test]
fn a_refused_archive_in_the_mounted_install_is_not_written() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let install = tmp.path().join("GTAV");
    std::fs::create_dir_all(install.join("update")).expect("install dirs");
    std::fs::write(install.join("gta5.exe"), b"an install marker").expect("marker");
    let shipped = install.join("update").join("update.rpf");
    let dest = install.join("mods").join("update").join("update.rpf");

    let mut state = crate::state::AppState::new();
    state.prompts.retail_edit_session_allow = false;
    state.prefs.edit_mode = EditMode::Overlay;
    let bytes = crate::state::document_io::serialize_archive_records(
        vec![("a.txt".to_string(), b"entry".to_vec(), false)],
        crate::state::RpfOutputMode::Open,
        state.keys.provider(),
    )
    .expect("archive bytes");
    std::fs::write(&shipped, &bytes).expect("archive");
    let archive =
        crate::state::rpf_archive_open::open_archive_from_disk(&shipped, state.keys.provider())
            .expect("open the archive");

    state.open_game_root(install.clone());
    let doc_id = state.documents[0].id;
    let entry = {
        let Some(crate::state::DocPayload::Rpf(rpf)) =
            state.document_mut(doc_id).map(|d| &mut d.payload)
        else {
            panic!("the install mounts as a GameRoot");
        };
        let root = rpf.session.root_id();
        let node = rpf
            .session
            .add_unopened_disk_archive(root, "update.rpf".to_string(), shipped.clone())
            .expect("the archive's node");
        let id = rpf
            .session
            .register_archive(archive.clone(), Some(shipped.clone()))
            .expect("an id for the archive");
        if let Some(crate::state::RpfNodeBacking::Archive { archive_id, .. }) =
            rpf.session.node_mut(node).map(|n| &mut n.backing)
        {
            *archive_id = Some(id);
        }
        let listing = crate::state::expander::list_archive(archive.clone()).expect("list");
        rpf.session
            .populate_archive_children(node, id, &listing)
            .expect("populate");
        let entry = *rpf.session.children_of(node).last().expect("the entry");
        rpf.session
            .set_bytes_for(entry, b"edited".to_vec())
            .expect("edit the entry");
        entry
    };

    state.active_document = Some(doc_id);
    state.save_active_document();
    assert!(
        std::fs::read(&shipped).expect("shipped") == bytes,
        "a save the gate refuses must leave the shipped archive alone"
    );
    let offered = state.bg.overlay_copy.offer.take().map(|o| o.dest);
    assert_eq!(offered.as_ref(), Some(&dest), "and offer the overlay copy");

    assert!(state.rpf_rename_node(doc_id, entry, "b.txt").is_err());
    let offered = state.bg.overlay_copy.offer.take().map(|o| o.dest);
    assert_eq!(
        offered.as_ref(),
        Some(&dest),
        "a refused tree edit offers it too"
    );
}

/// In `ReadOnly`, saving a dirty archive under the overlay is refused too.
///
/// ⚠ The save once asked the gate only about shipped archives among the dirty
/// ones, so a mounted install whose only dirty archive sat under `mods` asked
/// about nothing and was written.
#[test]
fn read_only_refuses_saving_an_archive_in_the_overlay() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let install = tmp.path().join("GTAV");
    std::fs::create_dir_all(install.join("mods").join("update")).expect("install dirs");
    std::fs::write(install.join("gta5.exe"), b"an install marker").expect("marker");
    let overlay = install.join("mods").join("update").join("update.rpf");

    let mut state = crate::state::AppState::new();
    state.prompts.retail_edit_session_allow = false;
    state.prefs.edit_mode = EditMode::ReadOnly;
    let bytes = crate::state::document_io::serialize_archive_records(
        vec![("a.txt".to_string(), b"entry".to_vec(), false)],
        crate::state::RpfOutputMode::Open,
        state.keys.provider(),
    )
    .expect("archive bytes");
    std::fs::write(&overlay, &bytes).expect("archive");
    let archive =
        crate::state::rpf_archive_open::open_archive_from_disk(&overlay, state.keys.provider())
            .expect("open the archive");

    state.open_game_root(install.clone());
    let doc_id = state.documents[0].id;
    {
        let Some(crate::state::DocPayload::Rpf(rpf)) =
            state.document_mut(doc_id).map(|d| &mut d.payload)
        else {
            panic!("the install mounts as a GameRoot");
        };
        let root = rpf.session.root_id();
        let node = rpf
            .session
            .add_unopened_disk_archive(root, "update.rpf".to_string(), overlay.clone())
            .expect("the archive's node");
        let id = rpf
            .session
            .register_archive(archive.clone(), Some(overlay.clone()))
            .expect("an id for the archive");
        if let Some(crate::state::RpfNodeBacking::Archive { archive_id, .. }) =
            rpf.session.node_mut(node).map(|n| &mut n.backing)
        {
            *archive_id = Some(id);
        }
        let listing = crate::state::expander::list_archive(archive.clone()).expect("list");
        rpf.session
            .populate_archive_children(node, id, &listing)
            .expect("populate");
        let entry = *rpf.session.children_of(node).last().expect("the entry");
        rpf.session
            .set_bytes_for(entry, b"edited".to_vec())
            .expect("edit the entry");
    }

    state.active_document = Some(doc_id);
    state.save_active_document();
    assert!(
        std::fs::read(&overlay).expect("overlay") == bytes,
        "`ReadOnly` writes nothing inside an install, the overlay included"
    );
}

/// A write with no question of its own, aimed at a GTA V install's shipped files in `Everything`, is refused in words that are not GTA VI's rule.
#[test]
fn a_write_that_does_not_ask_is_refused_without_gta_vi_s_rule() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let install = tmp.path().join("GTAV");
    std::fs::create_dir_all(install.join("update")).expect("install dirs");
    std::fs::write(install.join("gta5.exe"), b"an install marker").expect("marker");
    let target = install.join("update").join("results.tsv");

    let mut state = crate::state::AppState::new();
    state.prompts.retail_edit_session_allow = false;
    state.prefs.edit_mode = EditMode::Everything;
    state.export_search_results(&target);
    assert!(!target.exists(), "the write is refused");
    let said: Vec<&str> = state.toasts.iter().map(|t| t.message.as_str()).collect();
    assert!(
        said.iter().any(|m| m.contains("results.tsv")),
        "the refusal is said: {said:?}"
    );
    assert!(
        said.iter().all(|m| !m.contains("mod package")),
        "a GTA V install is not refused by GTA VI's rule: {said:?}"
    );
}

/// No mode writes into GTA VI's install, its root and `mods` folder included, and a refusal offers neither a mode nor an overlay copy.
#[test]
fn no_mode_writes_into_gta_vi_s_install() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let config = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Game configVersion=\"1\">\n  <TitleId>{}</TitleId>\n</Game>\n",
        or_title::Game::GtaVI.profile().gdk_title_id().expect("GTA VI's title id")
    );
    let marker = tmp.path().join(or_title::game::profile::GDK_CONFIG);
    std::fs::write(marker, config).expect("config");
    let shipped = tmp.path().join("common.rpf");
    std::fs::write(&shipped, b"shipped archive").expect("archive");
    let in_mods = tmp.path().join("mods").join("common.rpf");

    let mut state = crate::state::AppState::new();
    state.prompts.retail_edit_session_allow = true;
    for mode in EditMode::ALL {
        state.prefs.edit_mode = mode;
        for target in [tmp.path(), shipped.as_path(), in_mods.as_path()] {
            assert_eq!(
                state.gate_permits(Some(target)),
                crate::state::GateOutcome::Refused,
                "{mode:?} wrote into {target:?}"
            );
        }
    }
    assert_eq!(
        state.prompts.refused_write, None,
        "no mode permits it, so none is offered"
    );
    assert_eq!(
        state.bg.overlay_copy.offer, None,
        "nor a copy the gate would refuse"
    );
}

/// The body of `fn name`, by brace depth.
fn function_body(text: &str, name: &str) -> Option<String> {
    let at = text.find(&format!("fn {name}("))?;
    let rest = &text[at..];
    let open = rest.find('{')?;
    let mut depth = 0usize;
    for (i, c) in rest[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(rest[open..open + i].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

/// The variant names declared by an enum, by brace depth.
fn variants_of(text: &str, header: &str) -> Vec<String> {
    let Some(at) = text.find(header) else {
        return Vec::new();
    };
    let rest = &text[at..];
    let Some(open) = rest.find('{') else {
        return Vec::new();
    };
    let mut depth = 0usize;
    let mut out = Vec::new();
    for line in rest[open..].lines() {
        let trimmed = line.trim();
        let before = depth;
        depth += trimmed.matches('{').count();
        depth = depth.saturating_sub(trimmed.matches('}').count());
        // A variant sits at depth 1: inside the enum, not inside a variant's
        // own field block.
        if before == 1
            && !trimmed.starts_with("//")
            && !trimmed.starts_with('#')
            && trimmed
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_uppercase())
        {
            let name: String = trimmed
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                out.push(name);
            }
        }
        if depth == 0 && before > 0 {
            break;
        }
    }
    out
}

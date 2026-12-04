//! The dressed ped wears what a pack states beyond its components: a prop at the bone of its anchor, drawn at the level chosen and
//! moving with the bone, the alternate model chosen for a garment, and the data the views of vertex colours and tangents hold.
//!
//! ⚠ Built with `AppState::from_prefs` and a clothing project in a scratch folder, whose garments are real models and textures
//! from the corpus, as the dressed ped's other cases are (`the_dressed_ped`).

use crate::state::tests::support::dressed_ped::{
    fitted_dropping, staged_with_levels, until, Fitted,
};

/// The id of the head prop the fixture's pack holds.
fn the_hat(f: &Fitted) -> String {
    (f.state.wardrobe_pack())
        .and_then(|p| p.read.as_ref().ok())
        .and_then(|read| {
            (read.wardrobe.garments.iter())
                .find(|g| g.slot == Some(or_wardrobe::Slot::Prop(or_wardrobe::Prop::Head)))
                .map(|g| g.id.clone())
        })
        .expect("the hat is a head prop")
}

#[test]
fn a_hat_is_worn_at_the_bone_of_its_anchor_drawn_at_the_level_chosen_and_moves_with_the_bone() {
    use crate::state::workbench::head_skeleton;
    let Some(models) = staged_with_levels() else {
        return;
    };
    // The jacket takes the first model, and the shoes and the hat the second, which has a lighter medium level.
    let (many, other) = (models[0].clone(), models[1].clone());
    let Some(mut f) = fitted_dropping(vec![other, many.clone()], true) else {
        return;
    };
    let hat = the_hat(&f);
    f.select(&hat);
    // What the model holds where it is stored: the hat is carried from there to the head bone.
    let asset = or_io::open(&many).expect("a staged model opens");
    let stored = crate::render::meshes::meshes_of_asset_at(&asset, 0);
    let stored_z = stored[0].vertices[0].position[2];
    let at_the_head = 1.6;

    // Without the ped's skeleton there is no bone to carry it to, and the preview says so.
    f.state.poll_workbench();
    until(&mut f.state, "the note about the skeleton", |s| {
        s.workbench
            .wardrobe
            .dressed
            .notes
            .iter()
            .any(|n| n.contains("SKEL_Head bone"))
    });
    assert!(
        f.state
            .workbench
            .wardrobe
            .dressed
            .scene()
            .is_none_or(|s| s.parts.is_empty()),
        "a prop with no bone to sit at is not drawn at the origin"
    );

    let ped = f.state.dressed_ped();
    f.state
        .workbench
        .wardrobe
        .dressed
        .show_skeleton(ped, head_skeleton());
    f.shows(1);
    let scene = f.state.workbench.wardrobe.dressed.scene().unwrap();
    let drawn_z = scene.parts[0].geometry[0].vertices[0].position[2];
    assert!(
        (drawn_z - (stored_z + at_the_head)).abs() < 1e-3,
        "carried to the head bone: {drawn_z} against {stored_z} + {at_the_head}"
    );
    assert_eq!(scene.garments(), 1);
    assert!(
        !f.state
            .workbench
            .wardrobe
            .dressed
            .notes
            .iter()
            .any(|n| n.contains("SKEL_Head bone")),
        "{:?}",
        f.state.workbench.wardrobe.dressed.notes
    );

    // The Level tool draws the level asked for, still at the bone.
    let high = scene.drawn();
    f.state.workbench.wardrobe.dressed.lod = 1;
    until(&mut f.state, "the medium level", |s| {
        let d = &s.workbench.wardrobe.dressed;
        !d.is_reading() && d.scene().is_some_and(|scene| scene.drawn() != high)
    });
    let medium = f.state.workbench.wardrobe.dressed.scene().unwrap();
    assert!(medium.drawn().triangles < high.triangles);
    let medium_stored = crate::render::meshes::meshes_of_asset_at(&asset, 1);
    let want = medium_stored[0].vertices[0].position[2] + at_the_head;
    assert!(
        (medium.parts[0].geometry[0].vertices[0].position[2] - want).abs() < 1e-3,
        "the lighter level is carried to the bone too"
    );

    // A pose that lifts the bone a metre lifts the hat with it: it is skinned to that bone.
    assert!(medium.is_skinned_mesh(0, 0));
    let mut skin = vec![glam::Mat4::IDENTITY; 2];
    skin[1] = glam::Mat4::from_translation(glam::Vec3::Z);
    let posed = medium.posed(0, 0, &skin).expect("the hat is posed");
    assert!(
        (posed[0].position[2] - (want + 1.0)).abs() < 1e-3,
        "{} against {}",
        posed[0].position[2],
        want + 1.0
    );
}

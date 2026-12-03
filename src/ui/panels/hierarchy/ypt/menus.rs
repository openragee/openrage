use super::*;

pub(super) fn add_menu_for_root(ui: &mut egui::Ui, ops: &mut Vec<YptDeferredOp>) {
    ui.menu_button("Add", |ui| {
        if ui
            .button(icons::glyph_with_label(
                &icons::ypt_icon(YptItem::Effect),
                "Effect",
            ))
            .clicked()
        {
            ops.push(YptDeferredOp::AddEffect);
            ui.close_kind(egui::UiKind::Menu);
        }
        if ui
            .button(icons::glyph_with_label(
                &icons::ypt_icon(YptItem::Emitter),
                "Emitter Rule",
            ))
            .clicked()
        {
            ops.push(YptDeferredOp::AddEmitterRule);
            ui.close_kind(egui::UiKind::Menu);
        }
        if ui
            .button(icons::glyph_with_label(
                &icons::ypt_icon(YptItem::Particle),
                "Particle Rule",
            ))
            .clicked()
        {
            ops.push(YptDeferredOp::AddParticleRule);
            ui.close_kind(egui::UiKind::Menu);
        }
    });
}

pub(super) fn add_menu_for_effects_section(ui: &mut egui::Ui, ops: &mut Vec<YptDeferredOp>) {
    if ui
        .button(icons::glyph_with_label(
            &icons::ypt_icon(YptItem::Effect),
            "Add Effect",
        ))
        .clicked()
    {
        ops.push(YptDeferredOp::AddEffect);
        ui.close_kind(egui::UiKind::Menu);
    }
}

pub(super) fn add_menu_for_emitter_lib(ui: &mut egui::Ui, ops: &mut Vec<YptDeferredOp>) {
    if ui
        .button(icons::glyph_with_label(
            &icons::ypt_icon(YptItem::Emitter),
            "Add Emitter Rule",
        ))
        .clicked()
    {
        ops.push(YptDeferredOp::AddEmitterRule);
        ui.close_kind(egui::UiKind::Menu);
    }
}

pub(super) fn add_menu_for_particle_lib(ui: &mut egui::Ui, ops: &mut Vec<YptDeferredOp>) {
    if ui
        .button(icons::glyph_with_label(
            &icons::ypt_icon(YptItem::Particle),
            "Add Particle Rule",
        ))
        .clicked()
    {
        ops.push(YptDeferredOp::AddParticleRule);
        ui.close_kind(egui::UiKind::Menu);
    }
}

pub(super) fn add_menu_for_effect(
    ui: &mut egui::Ui,
    state: &AppState,
    doc_id: DocumentId,
    effect_idx: usize,
    ops: &mut Vec<YptDeferredOp>,
) {
    if ui.button(tr!("Duplicate")).clicked() {
        ops.push(YptDeferredOp::DuplicateEffect(effect_idx));
        ui.close_kind(egui::UiKind::Menu);
    }
    delete_item(ui, state, doc_id, SelectionKey::YptEffect(effect_idx), ops);
}

/// Whether the list `doc` holds saves in place, so no rule is made in it from nothing.
pub(super) fn in_place(state: &AppState, doc: DocumentId) -> bool {
    crate::state::gta6_particles::written_in_place(state, doc)
}

/// Edit's Delete, for the effect or rule `id` selects.
fn delete_item(
    ui: &mut egui::Ui,
    state: &AppState,
    doc: DocumentId,
    id: SelectionKey,
    ops: &mut Vec<YptDeferredOp>,
) {
    use crate::ui::commands::{self, Action, Target};
    let mut asked = None;
    commands::offer(
        ui,
        state,
        Action::Delete,
        &Target::Particle { doc, id },
        &mut asked,
    );
    ops.extend(asked.map(|command| YptDeferredOp::Run(Box::new(command))));
}

pub(super) fn add_menu_for_event_emitter<T: ParticleTarget>(
    ui: &mut egui::Ui,
    list: &or_io::gta5::PtxFxList<T>,
    effect_idx: usize,
    emitter_idx: usize,
    current_emitter_name: &str,
    current_particle_name: &str,
    ops: &mut Vec<YptDeferredOp>,
) {
    if ui.button(tr!("Duplicate")).clicked() {
        ops.push(YptDeferredOp::DuplicateEvent(effect_idx, emitter_idx));
        ui.close_kind(egui::UiKind::Menu);
    }
    ui.menu_button("Bind emitter rule…", |ui| {
        for rule in or_particle_model::list::emitter_rules(list) {
            let active = rule.name == current_emitter_name;
            let label = if active {
                format!("{}  \u{2022} current", rule.name)
            } else {
                rule.name.clone()
            };
            if ui.button(label).clicked() {
                ops.push(YptDeferredOp::BindEmitterRule {
                    effect_idx,
                    emitter_idx,
                    rule_name: rule.name.clone(),
                });
                ui.close_kind(egui::UiKind::Menu);
            }
        }
        if or_particle_model::list::emitter_rules(list)
            .next()
            .is_none()
        {
            ui.add(detail_label("(no emitter rules in library)"));
        }
    });
    ui.menu_button("Bind particle rule…", |ui| {
        for rule in or_particle_model::list::particle_rules(list) {
            let active = rule.name == current_particle_name;
            let label = if active {
                format!("{}  \u{2022} current", rule.name)
            } else {
                rule.name.clone()
            };
            if ui.button(label).clicked() {
                ops.push(YptDeferredOp::BindParticleRule {
                    effect_idx,
                    emitter_idx,
                    rule_name: rule.name.clone(),
                });
                ui.close_kind(egui::UiKind::Menu);
            }
        }
        if or_particle_model::list::particle_rules(list)
            .next()
            .is_none()
        {
            ui.add(detail_label("(no particle rules in library)"));
        }
    });
}

pub(super) fn add_menu_for_lib_emitter_rule(
    ui: &mut egui::Ui,
    state: &AppState,
    doc_id: DocumentId,
    idx: usize,
    name: &str,
    refs: usize,
    ops: &mut Vec<YptDeferredOp>,
) {
    if ui.button(tr!("Duplicate")).clicked() {
        ops.push(YptDeferredOp::DuplicateEmitterRule(idx));
        ui.close_kind(egui::UiKind::Menu);
    }
    if ui.button("Find usages").clicked() {
        ops.push(YptDeferredOp::ToastUsages(format!(
            "Emitter rule '{}' used by {} event emitter slot{}",
            name,
            refs,
            if refs == 1 { "" } else { "s" }
        )));
        ui.close_kind(egui::UiKind::Menu);
    }
    delete_item(ui, state, doc_id, SelectionKey::YptEmitterLib(idx), ops);
}

pub(super) fn add_menu_for_lib_particle_rule(
    ui: &mut egui::Ui,
    state: &AppState,
    doc_id: DocumentId,
    idx: usize,
    name: &str,
    refs: usize,
    ops: &mut Vec<YptDeferredOp>,
) {
    if ui.button(tr!("Duplicate")).clicked() {
        ops.push(YptDeferredOp::DuplicateParticleRule(idx));
        ui.close_kind(egui::UiKind::Menu);
    }
    if ui.button("Find usages").clicked() {
        ops.push(YptDeferredOp::ToastUsages(format!(
            "Particle rule '{}' used by {} event emitter slot{}",
            name,
            refs,
            if refs == 1 { "" } else { "s" }
        )));
        ui.close_kind(egui::UiKind::Menu);
    }
    delete_item(ui, state, doc_id, SelectionKey::YptParticleLib(idx), ops);
}

/// A behaviour row's menu: a copy of it given to a rule that lists none of its class.
// A draw behaviour follows its rule's draw type and every rule lists an age, so neither is offered.
pub(super) fn add_menu_for_behaviour<T: ParticleTarget>(
    ui: &mut egui::Ui,
    list: &or_io::gta5::PtxFxList<T>,
    rule_idx: usize,
    b_idx: usize,
    ops: &mut Vec<YptDeferredOp>,
) {
    use or_particle_model::Behaviour as B;
    let Some(rule) = or_particle_model::list::particle_rules(list).nth(rule_idx) else {
        return;
    };
    let Some(held) = or_particle_model::list::behaviours(rule)
        .into_iter()
        .nth(b_idx)
    else {
        return;
    };
    if matches!(
        held,
        B::DrawSprite(_) | B::DrawTrail(_) | B::DrawModel(_) | B::Age(_)
    ) {
        return;
    }
    let class = std::mem::discriminant(&held);
    ui.menu_button(tr!("Copy to rule…"), |ui| {
        let mut offered = false;
        for (into, other) in or_particle_model::list::particle_rules(list).enumerate() {
            let behaviours = or_particle_model::list::behaviours(other);
            if into == rule_idx
                || behaviours
                    .iter()
                    .any(|b| std::mem::discriminant(b) == class)
            {
                continue;
            }
            offered = true;
            if ui.button(other.name.as_str()).clicked() {
                ops.push(YptDeferredOp::CopyBehaviour(rule_idx, b_idx, into));
                ui.close_kind(egui::UiKind::Menu);
            }
        }
        if !offered {
            ui.add(detail_label(tr!(
                "(every other rule lists one of its class)"
            )));
        }
    });
}

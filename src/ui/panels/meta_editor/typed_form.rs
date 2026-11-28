//! The typed form of a GTA VI structure a description names: its members under plain headings,
//! drawn over the same instance, with the same widgets and the same edits, as the generic form.

use std::collections::HashMap;

use egui_phosphor::regular as ph;
use or_io::meta::{EnumDef, Field, FieldType, MetaInstance, Value};

use crate::state::gta6_modding::typed_forms::{self, Description, Found, Row};
use crate::state::presets::MetaStep;
use crate::ui::theme;

use super::ctx::EditorCtx;

const SELECTED: &str = "gta6_typed_form_selected";
const SEARCH: &str = "gta6_typed_form_search";

/// Draws the typed form when `gta_vi` and `root` holds a described structure; whether it drew it.
/// `at` is the document and the place in its history the structures were found at.
pub(super) fn draw(
    ui: &mut egui::Ui,
    ctx: &EditorCtx,
    gta_vi: bool,
    at: (u64, u64),
    root_fields: &[Field],
    root: &mut MetaInstance,
    dirty: &mut bool,
) -> bool {
    if !gta_vi {
        return false;
    }
    // The walk of the whole document is made once per edit, not once per frame.
    // ponytail: an edit the history does not record keeps the list it had until the next one does.
    let (doc, revision) = at;
    let cached = egui::Id::new(("gta6_typed_form_found", doc));
    let held = ui.data(|d| d.get_temp::<(u64, Vec<Found>)>(cached));
    let found = match held {
        Some((was, found)) if was == revision => found,
        _ => {
            let found = typed_forms::described_in(root);
            ui.data_mut(|d| d.insert_temp(cached, (revision, found.clone())));
            found
        }
    };
    if found.is_empty() {
        return false;
    }
    let every_id = egui::Id::new(typed_forms::EVERY_FIELD);
    let mut every = ui.data(|d| d.get_temp::<bool>(every_id)).unwrap_or(false);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut every, false, tr!("Typed form"));
        ui.selectable_value(&mut every, true, tr!("All fields"));
    });
    ui.data_mut(|d| d.insert_temp(every_id, every));
    ui.add_space(theme::SPACING_SNUG);
    if every {
        return false;
    }

    let entry = pick(ui, &found);
    let search = search_box(ui);
    let Some(inst) = typed_forms::instance_at_mut(root, &entry.path) else {
        ui.colored_label(
            theme::TEXT_SECONDARY,
            tr!("This structure is no longer in the document."),
        );
        return true;
    };
    let fields = match entry.path.is_empty() {
        true => root_fields.to_vec(),
        false => fields_of(ctx, inst),
    };
    let fields = with_the_rest(fields, inst);
    let ctx = EditorCtx {
        path: entry.path.clone(),
        references: ctx.references.within(inst),
        ..ctx.clone()
    };
    draw_instance(ui, &ctx, entry.description, &fields, inst, &search, dirty);
    true
}

/// The entry the form shows, chosen from every described structure when there is more than one.
fn pick<'f>(ui: &mut egui::Ui, found: &'f [Found]) -> &'f Found {
    let id = egui::Id::new(SELECTED);
    let wanted: Option<Vec<MetaStep>> = ui.data(|d| d.get_temp(id));
    let mut at = (wanted.and_then(|path| found.iter().position(|f| f.path == path))).unwrap_or(0);
    if found.len() > 1 {
        egui::ComboBox::from_id_salt(SELECTED)
            .selected_text(entry_text(&found[at]))
            .width(360.0)
            .show_ui(ui, |ui| {
                for (index, entry) in found.iter().enumerate() {
                    ui.selectable_value(&mut at, index, entry_text(entry));
                }
            });
    } else {
        ui.label(egui::RichText::new(entry_text(&found[at])).strong());
    }
    ui.data_mut(|d| d.insert_temp(id, found[at].path.clone()));
    &found[at]
}

fn entry_text(found: &Found) -> String {
    let kind = crate::i18n::tr(found.description.title);
    match &found.title {
        Some(name) => tr!("{kind}: {name}", kind = kind, name = name),
        None => kind.to_string(),
    }
}

/// What is typed in the search box over member names.
fn search_box(ui: &mut egui::Ui) -> String {
    let id = egui::Id::new(SEARCH);
    let mut search: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(ph::MAGNIFYING_GLASS);
        ui.add(
            egui::TextEdit::singleline(&mut search)
                .hint_text(tr!("Search members"))
                .desired_width(240.0),
        );
    });
    ui.data_mut(|d| d.insert_temp(id, search.clone()));
    search
}

/// The fields the generic form lists for a structure inside the document.
fn fields_of(ctx: &EditorCtx, inst: &MetaInstance) -> Vec<Field> {
    match ctx.library.resolve(&inst.type_name) {
        Some(resolved) => resolved.fields.iter().map(|f| (*f).clone()).collect(),
        None => super::derived::fields_of(inst),
    }
}

/// `fields`, then a field of every value `inst` holds that they do not list, typed by its value.
fn with_the_rest(mut fields: Vec<Field>, inst: &MetaInstance) -> Vec<Field> {
    let mut listed: HashMap<String, usize> = HashMap::new();
    for field in &fields {
        *listed.entry(field.name.clone()).or_default() += 1;
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for field in super::derived::fields_of(inst) {
        let nth = seen.entry(field.name.clone()).or_default();
        let beyond = *nth >= listed.get(&field.name).copied().unwrap_or(0);
        *nth += 1;
        if beyond {
            fields.push(field);
        }
    }
    fields
}

/// How many fields named as field `index` is come before it.
fn nth_of(fields: &[Field], index: usize) -> usize {
    let name = &fields[index].name;
    fields[..index].iter().filter(|f| &f.name == name).count()
}

/// Where in `inst` the value of field `index` is, if the document holds it.
fn held_at(fields: &[Field], index: usize, inst: &MetaInstance) -> Option<usize> {
    let name = &fields[index].name;
    let mut named = inst
        .fields
        .iter()
        .enumerate()
        .filter(|(_, (n, _))| n == name);
    named.nth(nth_of(fields, index)).map(|(at, _)| at)
}

fn label_of(row: &Row) -> String {
    let label = crate::i18n::tr(row.label);
    match row.base {
        true => tr!("{label}, base", label = label),
        false => label.to_string(),
    }
}

fn draw_instance(
    ui: &mut egui::Ui,
    ctx: &EditorCtx,
    description: &Description,
    fields: &[Field],
    inst: &mut MetaInstance,
    search: &str,
    dirty: &mut bool,
) {
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    let (groups, other) = typed_forms::grouped(description, &names);
    let held: Vec<Option<usize>> = (0..fields.len())
        .map(|i| held_at(fields, i, inst))
        .collect();
    let shown = |index: usize, label: &str| {
        held[index].is_some() && typed_forms::shown(search, label, &fields[index].name)
    };
    for &(heading, ref rows) in &groups {
        let rows: Vec<(usize, String)> = (rows.iter().map(|r| (r.field, label_of(r))))
            .filter(|(index, label)| shown(*index, label.as_str()))
            .collect();
        if rows.is_empty() {
            continue;
        }
        egui::CollapsingHeader::new(egui::RichText::new(crate::i18n::tr(heading)).strong())
            .id_salt(("gta6_typed_group", heading))
            .default_open(true)
            .show(ui, |ui| {
                grid(ui, ctx, heading, &rows, fields, &held, inst, dirty)
            });
    }
    let other: Vec<(usize, String)> = (other.into_iter())
        .filter(|&index| shown(index, fields[index].name.as_str()))
        .map(|index| (index, fields[index].name.clone()))
        .collect();
    if !other.is_empty() {
        let searching = !search.trim().is_empty();
        egui::CollapsingHeader::new(egui::RichText::new(tr!("Other")).strong())
            .id_salt("gta6_typed_other")
            .default_open(false)
            .open(searching.then_some(true))
            .show(ui, |ui| {
                grid(ui, ctx, "other", &other, fields, &held, inst, dirty)
            });
    }
    let unset = held.iter().filter(|h| h.is_none()).count();
    if unset > 0 {
        ui.label(
            egui::RichText::new(tr_n!(
                "{count} member this file does not set is listed under All fields.",
                "{count} members this file does not set are listed under All fields.",
                unset
            ))
            .small()
            .color(theme::TEXT_DIM),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn grid(
    ui: &mut egui::Ui,
    ctx: &EditorCtx,
    salt: &str,
    rows: &[(usize, String)],
    fields: &[Field],
    held: &[Option<usize>],
    inst: &mut MetaInstance,
    dirty: &mut bool,
) {
    egui::Grid::new(("gta6_typed_grid", salt))
        .num_columns(3)
        .spacing([12.0, 6.0])
        .striped(true)
        .show(ui, |ui| {
            for (index, label) in rows {
                let Some(at) = held[*index] else {
                    continue;
                };
                let (field, nth) = (&fields[*index], nth_of(fields, *index));
                let value = &mut inst.fields[at].1;
                row(ui, ctx, field, nth, label, value, &inst.type_name, dirty);
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut egui::Ui,
    ctx: &EditorCtx,
    field: &Field,
    nth: usize,
    label: &str,
    value: &mut Value,
    type_name: &str,
    dirty: &mut bool,
) {
    // Only GTA VI's own schema states a range here: GTA V's, which `field` may come from, is not this game's.
    let declared = (or_io::meta::names_library())
        .and_then(|library| typed_forms::declared(library, type_name, &field.name));
    let range = declared.as_ref().and_then(typed_forms::range_of);
    let hover = match range {
        Some((min, max)) => {
            let range = tr!("From {min} to {max}", min = min, max = max);
            format!("{}\n{range}", field.name)
        }
        None => field.name.clone(),
    };
    ui.label(label).on_hover_text(hover);
    let mut shown = field.clone();
    if let Some((min, max)) = range.filter(|_| field.ty.is_integer()) {
        if shown.min.is_none() || shown.max.is_none() {
            (shown.min, shown.max) = (Some(min), Some(max));
        }
    }
    let member = ctx.field(&field.name, nth);
    ui.push_id((field.name.as_str(), nth), |ui| {
        ui.horizontal(|ui| draw_member(ui, &member, &shown, value, dirty));
    });
    let unit = typed_forms::unit_stated_by(&field.name).map_or("", |u| u.symbol());
    ui.label(egui::RichText::new(unit).color(theme::TEXT_DIM));
    ui.end_row();
}

/// An enum as a choice list and a flags word as named checkboxes wherever a library states its
/// names; every other member through the generic form's own widget.
fn draw_member(
    ui: &mut egui::Ui,
    ctx: &EditorCtx,
    field: &Field,
    value: &mut Value,
    dirty: &mut bool,
) {
    let drawn = match &field.ty {
        FieldType::Enum(name) => {
            (enum_def(ctx, name)).map(|def| choice(ui, ctx, def, name, value, dirty))
        }
        FieldType::Bitset { values, .. } => {
            (enum_def(ctx, values)).map(|def| flags(ui, ctx, def, values, value, dirty))
        }
        _ => None,
    };
    if drawn.is_none() {
        super::widgets::draw_field(ui, ctx, field, value, dirty);
    }
}

/// The enum `name`, from GTA VI's library first and then the form's.
fn enum_def(ctx: &EditorCtx, name: &str) -> Option<&'static EnumDef> {
    (or_io::meta::names_library())
        .and_then(|library| library.enum_(name))
        .or_else(|| ctx.library.enum_(name))
}

fn choice(
    ui: &mut egui::Ui,
    ctx: &EditorCtx,
    def: &EnumDef,
    type_name: &str,
    value: &mut Value,
    dirty: &mut bool,
) {
    let current = match value {
        Value::Enum { variant, .. } => variant.clone(),
        _ => def
            .values
            .first()
            .map(|v| v.name.clone())
            .unwrap_or_default(),
    };
    let mut picked: Option<String> = None;
    egui::ComboBox::from_id_salt(("gta6_typed_enum", type_name))
        .selected_text(current.clone())
        .width(220.0)
        .show_ui(ui, |ui| {
            for v in &def.values {
                let response = ui.selectable_label(v.name == current, &v.name);
                if let Some(description) = &v.description {
                    response.clone().on_hover_text(description);
                }
                if response.clicked() {
                    picked = Some(v.name.clone());
                }
            }
        });
    if let Some(variant) = picked.filter(|p| *p != current) {
        let before = std::mem::replace(
            value,
            Value::Enum {
                type_name: type_name.to_string(),
                variant,
            },
        );
        ctx.changed(before);
        *dirty = true;
    }
}

/// The bit variant `index` of `def` stands for, as the generic form reads it.
fn bit(def: &EnumDef, index: usize) -> u128 {
    let value = def.variant_value(index);
    match (0..128).contains(&value) {
        true => 1u128 << value,
        false => 0,
    }
}

fn flags(
    ui: &mut egui::Ui,
    ctx: &EditorCtx,
    def: &EnumDef,
    type_name: &str,
    value: &mut Value,
    dirty: &mut bool,
) {
    let read = match value {
        Value::Bitset { bits, .. } => *bits,
        _ => 0,
    };
    let mut bits = read;
    let set = (0..def.values.len())
        .filter(|&i| read & bit(def, i) != 0)
        .count();
    egui::CollapsingHeader::new(tr_n!("{count} flag set", "{count} flags set", set))
        .id_salt(("gta6_typed_flags", type_name))
        .show(ui, |ui| {
            for (index, v) in def.values.iter().enumerate() {
                let flag = bit(def, index);
                let mut on = bits & flag != 0;
                if flag != 0 && ui.checkbox(&mut on, &v.name).changed() {
                    bits = match on {
                        true => bits | flag,
                        false => bits & !flag,
                    };
                }
            }
        });
    if bits != read {
        let before = std::mem::replace(
            value,
            Value::Bitset {
                type_name: type_name.to_string(),
                bits,
            },
        );
        ctx.changed(before);
        *dirty = true;
    }
}

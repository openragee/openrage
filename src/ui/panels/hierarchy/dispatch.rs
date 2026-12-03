//! The two tables [`crate::state::capabilities`] holds function pointers
//! into: which drawer paints a document's outline, and whether it has one
//! worth an expander.

use super::*;

pub(crate) mod outline {
    use super::*;

    /// Draws an outline with the payload moved out of its document for the frame, where a clone copied a whole clip dictionary every frame.
    ///
    /// ⚠ While lent the document holds an empty text: a drawer reads the payload it is given, never the document's.
    fn lent(
        ui: &mut egui::Ui,
        state: &mut AppState,
        doc_id: DocumentId,
        draw: fn(&mut egui::Ui, &mut AppState, DocumentId, &DocPayload),
    ) {
        let Some(doc) = state.document_mut(doc_id) else {
            return;
        };
        let empty = DocPayload::Text(crate::state::TextDocument::empty());
        let payload = std::mem::replace(&mut doc.payload, empty);
        draw(ui, state, doc_id, &payload);
        if let Some(doc) = state.document_mut(doc_id) {
            doc.payload = payload;
        }
    }

    pub(crate) fn ypt(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        draw_ypt(ui, state, doc_id);
    }

    pub(crate) fn ytd(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        match state.document(doc_id).map(|d| &d.payload) {
            Some(DocPayload::Resource(or_io::Asset::TextureDict(_))) => draw_ytd(ui, state, doc_id),
            Some(DocPayload::Resource(or_io::Asset::TextureDictGen9(_))) => {
                draw_ytd_gen9(ui, state, doc_id)
            }
            _ => {}
        }
    }

    pub(crate) fn ydr(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        match state.document(doc_id).map(|d| &d.payload) {
            Some(DocPayload::Resource(or_io::Asset::Drawable(_))) => {
                lent(ui, state, doc_id, draw_ydr)
            }
            Some(DocPayload::Resource(or_io::Asset::DrawableGen9(_))) => {
                lent(ui, state, doc_id, draw_ydr_gen9)
            }
            _ => {}
        }
    }

    pub(crate) fn ydd(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        match state.document(doc_id).map(|d| &d.payload) {
            Some(DocPayload::Resource(or_io::Asset::DrawableDict(_))) => {
                lent(ui, state, doc_id, draw_ydd)
            }
            Some(DocPayload::Resource(or_io::Asset::DrawableDictGen9(_))) => {
                lent(ui, state, doc_id, draw_ydd_gen9)
            }
            _ => {}
        }
    }

    pub(crate) fn yft(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        lent(ui, state, doc_id, draw_yft);
    }

    pub(crate) fn ybn(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        lent(ui, state, doc_id, draw_ybn);
    }

    pub(crate) fn yld(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        lent(ui, state, doc_id, draw_yld);
    }

    pub(crate) fn ycd(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        lent(ui, state, doc_id, draw_ycd);
    }

    pub(crate) fn yed(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        lent(ui, state, doc_id, yed::draw_yed);
    }

    pub(crate) fn yfd(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        lent(ui, state, doc_id, yfd::draw_yfd);
    }

    pub(crate) fn ynd(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        ynd::draw_ynd(ui, state, doc_id);
    }

    pub(crate) fn ynv(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        ynv::draw_ynv(ui, state, doc_id);
    }

    pub(crate) fn ypdb(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        lent(ui, state, doc_id, ypdb::draw_ypdb);
    }

    pub(crate) fn fxc(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        lent(ui, state, doc_id, draw_fxc);
    }

    pub(crate) fn rpf(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        draw_rpf(ui, state, doc_id);
    }

    pub(crate) fn ttpf(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        draw_ttpf(ui, state, doc_id);
    }

    pub(crate) fn gta6_drawable(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        use or_io::gta6::headerless::Resource;
        let bound = matches!(
            state.document(doc_id).map(|d| &d.payload),
            Some(DocPayload::Gta6Drawable(r)) if matches!(&**r, Resource::Bound(_))
        );
        match bound {
            true => super::super::gta6::bound::draw_gta6_bound(ui, state, doc_id),
            false => super::super::gta6::drawable::draw_gta6_drawable(ui, state, doc_id),
        }
    }

    pub(crate) fn gta6_anim(ui: &mut egui::Ui, state: &mut AppState, doc_id: DocumentId) {
        super::super::gta6::anim::draw_gta6_anim(ui, state, doc_id);
    }
}

pub(crate) mod children {
    use super::*;

    pub(crate) fn always(_: &DocPayload) -> bool {
        true
    }

    pub(crate) fn ttpf(payload: &DocPayload) -> bool {
        matches!(payload, DocPayload::Ttpf(ttpf) if !ttpf.pack.entries.is_empty())
    }

    /// A scanned GTA VI drawable, a dictionary of drawables or a bound, whose parts are rows.
    pub(crate) fn gta6_drawable(payload: &DocPayload) -> bool {
        use or_io::gta6::headerless::Resource;
        match payload {
            DocPayload::Gta6Drawable(r) => match &**r {
                Resource::Drawable(_) | Resource::DrawableWithBound(_) | Resource::Bound(_) => true,
                r => {
                    crate::state::gta6_resource::dictionary_drawables(r)
                        .next()
                        .is_some()
                        || super::super::gta6::filters::holds_filters(r)
                }
            },
            _ => false,
        }
    }

    pub(crate) fn gta6_anim(payload: &DocPayload) -> bool {
        matches!(payload, DocPayload::Gta6Anim(r) if crate::ui::panels::inspector::gta6_choice_count(r) > 0)
    }

    pub(crate) fn ypt(payload: &DocPayload) -> bool {
        use crate::state::particle_target::{on_particle_target, ParticleTarget};
        use or_particle_model::list;
        on_particle_target!(payload, T => T::list(payload).is_some_and(|asset| {
            list::effect_rules(asset).next().is_some()
                || list::emitter_rules(asset).next().is_some()
                || list::particle_rules(asset).next().is_some()
                || (asset.texture_dict.as_ref()).is_some_and(|d| !d.entries.is_empty())
                || list::models(asset).next().is_some()
        }), else false)
    }

    pub(crate) fn ytd(payload: &DocPayload) -> bool {
        match payload {
            DocPayload::Resource(or_io::Asset::TextureDict(td)) => {
                td.entries.iter().any(Option::is_some)
            }
            DocPayload::Resource(or_io::Asset::TextureDictGen9(td)) => {
                td.entries.iter().any(Option::is_some)
            }
            _ => false,
        }
    }

    pub(crate) fn ydd(payload: &DocPayload) -> bool {
        match payload {
            DocPayload::Resource(or_io::Asset::DrawableDict(dict)) => !dict.entries.is_empty(),
            DocPayload::Resource(or_io::Asset::DrawableDictGen9(dict)) => !dict.entries.is_empty(),
            _ => false,
        }
    }

    pub(crate) fn yld(payload: &DocPayload) -> bool {
        match payload {
            DocPayload::Resource(or_io::Asset::ClothDict(dict)) => !dict.entries.is_empty(),
            _ => false,
        }
    }

    pub(crate) fn yed(payload: &DocPayload) -> bool {
        match payload {
            DocPayload::Resource(or_io::Asset::ExpressionDict(dict)) => !dict.entries.is_empty(),
            _ => false,
        }
    }

    pub(crate) fn yfd(payload: &DocPayload) -> bool {
        match payload {
            DocPayload::Resource(or_io::Asset::FrameFilterDict(dict)) => !dict.entries.is_empty(),
            _ => false,
        }
    }

    pub(crate) fn ypdb(payload: &DocPayload) -> bool {
        match payload {
            DocPayload::Ypdb(db) => !db.samples.is_empty(),
            _ => false,
        }
    }

    pub(crate) fn fxc(payload: &DocPayload) -> bool {
        match payload {
            DocPayload::Fxc(d) => !d.effect.variables.is_empty(),
            _ => false,
        }
    }

    pub(crate) fn ycd(payload: &DocPayload) -> bool {
        match payload {
            DocPayload::Resource(or_io::Asset::Clips(dict)) => {
                or_anim::clip::clips(dict).next().is_some()
            }
            _ => false,
        }
    }

    pub(crate) fn rpf(payload: &DocPayload) -> bool {
        match payload {
            DocPayload::Rpf(rpf) => {
                let root_id = rpf.session.root_id();
                !rpf.session.children_of(root_id).is_empty()
            }
            _ => false,
        }
    }
}

//! The Wardrobe engine: a clothing pack for the freemode peds as a model, and everything a build of it needs, with no UI.
//!
//! [`model`] is the pack as a person edits it, [`resolve`] reads the names of files into it and [`edit`] is
//! every change a screen makes to it, with [`replace`], [`duplicate`] and [`variations`] making the changes that
//! put files in place and [`export`] writing them out, and [`fix`] and [`textures`] mending a whole pack at once, the first by the steps
//! of Fix all safe and the second by making its textures lighter, each as one change that can be taken back;
//! [`alloc`] gives each garment its place among the drawables of its slot; [`rules`] says what is
//! wrong, as data with codes, severities and waivers; [`metadata`] writes the `.ymt` and the shop
//! metadata the places imply; [`plan`] hands all of it to the plan of a build as a
//! [`or_project::Contribution`]; [`verify`] reads a build back; [`search`] says what a garment is found by; and
//! [`import`] makes a pack of an existing resource's files. `openrage-cli wardrobe` runs it without the editor.
//!
//! ⚠ **Nothing here says a pack loads in game.** A build says that every file it wrote reloads
//! through the readers, which is all that can be measured without running GTA V.

pub mod build;
pub mod intake;
pub mod model;
pub mod ops;
pub mod shop;

pub use build::{
    alloc, export, freeze, layout, metadata, options, outfit, plan, replace_mode, sizes, verify,
};
pub use intake::{
    adopt, cache, facts, follow, gctproject, import, measure, pack_package, package, reopen,
    resolve,
};
pub(crate) use intake::{images, source_facts};
pub use model::{
    alternate, audio, behaviour, dummies, firstperson, flags, hair, heels, mask, names, rules,
    settings, wind,
};
pub(crate) use ops::repair;
pub use ops::{
    backup, budget, bulk, duplicate, edit, fix, lock, maps, mesh, redo, replace, slots, textures,
    variations,
};
pub use shop::{changes, credits, dress, dump, query, review, search, shop_edit};

pub use adopt::Clothing;
pub use alloc::{allocate, places_of, Allocation, Placed, Refused, MAX_PARTS, MAX_POSITION};
pub use facts::{inspect, Depth, Fact, Facts};
pub use model::{
    Carried, Expression, Garment, Meta, Shop, ShopEntry, Stated, Variation, Waiver, Wardrobe, FILE,
};
pub use names::{Component, Ped, Prop, Skin, Slot};
pub use plan::{
    contribution, contribution_for, contributions, contributions_to, is_standard, module_folder,
    module_folder_to_edit, plan, plan_for, planned, planned_for, planned_with_model, plans,
    plans_from, plans_given, Build, Documents, Planned,
};
pub use redo::{purge_held, redo, Redo};
pub use resolve::{resolve, Resolved, Role, Unread};
pub use rules::{check, rule_of, Finding, Rule, Severity, RULES};
pub use settings::Replace;

//! The Wardrobe data model: garments, variations, ped/slot naming, behaviour fields, settings and rules.

mod wardrobe;

pub mod alternate;
pub mod audio;
pub mod behaviour;
pub mod dummies;
pub mod firstperson;
pub mod flags;
pub mod hair;
pub mod heels;
pub mod mask;
pub mod names;
pub mod rules;
pub mod settings;
pub mod wind;

pub use wardrobe::{
    new_id, schema, Carried, Error, Expression, Garment, Meta, Shop, ShopEntry, Stated, Variation,
    Waiver, Wardrobe, FILE, FORMAT, SCHEMA,
};

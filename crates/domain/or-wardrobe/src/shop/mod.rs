//! Shop metadata, server dumps, dressing, queries, diffs and credits for a Wardrobe pack.

mod apparel;

pub mod changes;
pub mod credits;
pub mod dress;
pub mod dump;
pub mod query;
pub mod review;
pub mod search;
pub mod shop_edit;

pub(crate) use apparel::compact;
pub use apparel::{
    apply, carried_path, clashes, discover, escape, id_of, ids_in, is_written, key_of, kind_of,
    looks_like_shop, parse, parse_tree, registered, slot_of, write_entry, written, Found, Key,
    Node, Offered, Place, Raw, Registered, ShopFile, ShopReport, Written, META_TYPE, ROOT,
};

//! What a natives list states of a native's parameters and result, read as kinds by the cells a GTA
//! VI script hands and takes for each type a list spells.

// ⚠ **A list states types for another title's build.** A signature is a claim the list makes, and
// a call holds it only where every argument fills the cells its parameter takes: the reader of a
// call checks that, never this module.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::Names;
use crate::gta5::script::natives::{NativeDb, NativeName};
use crate::gta6::script::ir::Kind;

/// A native's parameters and result as a natives list types them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeSignature {
    /// Each parameter in order; `None` where the list states none.
    pub params: Option<Vec<NativeParameter>>,
    /// The result; `None` where the list states none, and a type of no cells where it states `void`.
    pub result: Option<NativeType>,
}

/// A parameter of a native, as a list names and types it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeParameter {
    pub ty: NativeType,
    /// The list's name for the parameter, empty where it gives none.
    pub name: String,
}

/// A type a natives list spells, as a GTA VI script holds a value of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeType {
    /// The list's spelling: `Ped`, `Vector3`, `int`, `Any*`.
    pub ty: String,
    /// What a value of it is; `Unknown` for `Any` and `void`.
    pub kind: Kind,
    /// The cells a script hands or takes a value of it in.
    pub cells: u32,
    /// What a pointer points at, where the list says; `None` for a type that is no pointer, and for `Any*`.
    pub pointee: Option<Kind>,
}

impl NativeSignature {
    /// The signature a list's entry states, or `None` where it states no type at all.
    pub fn of(native: &NativeName) -> Option<NativeSignature> {
        if native.params.is_empty() && native.returns.is_none() {
            return None;
        }
        let params = (!native.params.is_empty()).then(|| {
            (native.params.iter())
                .map(|param| NativeParameter {
                    ty: NativeType::of(&param.ty),
                    name: param.name.clone(),
                })
                .collect()
        });
        let result = native.returns.as_deref().map(NativeType::of);
        Some(NativeSignature { params, result })
    }

    /// The cells the parameters take together, where the list states them.
    pub fn param_cells(&self) -> Option<u32> {
        let params = self.params.as_ref()?;
        Some(params.iter().map(|param| param.ty.cells).sum())
    }
}

impl NativeType {
    /// What the type a list spells is, and the cells it takes.
    pub fn of(ty: &str) -> NativeType {
        let ty = ty.trim();
        let (kind, pointee) = match ty.strip_suffix('*') {
            Some("const char") => (Kind::String, None),
            Some(under) => (Kind::Pointer, pointed(under.trim())),
            None => (value_kind(ty), None),
        };
        let cells = match ty {
            "void" => 0,
            _ if WIDE.contains(&ty) => 2,
            _ => 1,
        };
        NativeType {
            ty: ty.to_owned(),
            kind,
            cells,
            pointee,
        }
    }

    /// The name a list gives the engine's handle of this type, `Ped` or `Cam`; `None` for a type that is no handle.
    pub fn handle(&self) -> Option<&str> {
        let one = self.kind == Kind::I32 && HANDLES.contains(&self.ty.as_str());
        (self.kind == Kind::Handle || one).then_some(self.ty.as_str())
    }
}

/// The engine's handles of 16 bytes (two cells) a natives list may spell, and `Entity` holding any world handle.
pub(crate) const WIDE_HANDLES: [&str; 7] = [
    "Ped", "Vehicle", "Object", "Pickup", "PersChar", "PropSet", "Entity",
];

/// The types a script hands and takes in two cells: a vector, and the engine's handles of 16 bytes.
// ⚠ Measured on the GTA VI code: every other type a list spells, a pointer, a string, a player, a
// camera or a blip among them, is one cell.
const WIDE: [&str; 8] = [
    "Vector3",
    WIDE_HANDLES[6],
    WIDE_HANDLES[0],
    WIDE_HANDLES[1],
    WIDE_HANDLES[2],
    WIDE_HANDLES[3],
    WIDE_HANDLES[4],
    WIDE_HANDLES[5],
];

/// The types a list spells for the engine's handles that a script holds in one cell, as an `int`.
// ⚠ Measured on the GTA VI code: an `AnimScene` is held as a reference, a `Volume` is handed
// references as well as numbers, and a `FireId` and a `PopZone` are not called enough to say.
const HANDLES: [&str; 7] = [
    "Player",
    "Cam",
    "Blip",
    "Interior",
    "ScrHandle",
    "Prompt",
    "ItemSet",
];

/// What a value of a type a list spells, no pointer, is.
fn value_kind(ty: &str) -> Kind {
    match ty {
        "int" => Kind::I32,
        "float" => Kind::F32,
        "BOOL" => Kind::Bool,
        "Hash" => Kind::Hash,
        "Vector3" => Kind::Vector,
        _ if WIDE.contains(&ty) => Kind::Handle,
        _ if HANDLES.contains(&ty) => Kind::I32,
        _ => Kind::Unknown,
    }
}

/// What a pointer of a list's type points at: `None` for `Any*`.
fn pointed(under: &str) -> Option<Kind> {
    match value_kind(under) {
        Kind::Unknown => None,
        kind => Some(kind),
    }
}

/// The signatures of one natives list, read once from it.
#[derive(Clone, Debug, Default)]
pub struct Signatures(OnceLock<Read>);

/// The signatures of a list, with the label and length of the list they were read from.
#[derive(Clone, Debug)]
struct Read {
    label: String,
    len: usize,
    by: HashMap<u64, NativeSignature>,
}

impl Read {
    fn of(list: &NativeDb, hashes: impl Iterator<Item = u64>) -> Read {
        let by = hashes
            .filter_map(|hash| Some((hash, NativeSignature::of(list.name(hash)?)?)))
            .collect();
        Read {
            label: list.label().to_owned(),
            len: list.len(),
            by,
        }
    }

    fn of_list(&self, list: &NativeDb) -> bool {
        self.label == list.label() && self.len == list.len()
    }
}

impl Names {
    /// Whether the natives list states the type of a parameter or the result of any native.
    pub fn natives_typed(&self) -> bool {
        let list = self.natives.iter();
        list.flat_map(NativeDb::hashes)
            .any(|hash| self.native_signature(hash).is_some())
    }

    /// What the natives list states of the native `hash`'s parameters and result.
    // ⚠ Read from the list on the first call and held: a list set in place of another after
    // that states nothing here, which a list is checked for by its label and length.
    pub fn native_signature(&self, hash: u64) -> Option<&NativeSignature> {
        let list = self.natives.as_ref()?;
        let read = (self.native_signatures.0).get_or_init(|| Read::of(list, list.hashes()));
        read.of_list(list).then(|| read.by.get(&hash)).flatten()
    }
}

#[cfg(test)]
#[path = "names_natives_tests.rs"]
mod tests;

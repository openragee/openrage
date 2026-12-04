//! GTA VI's programs through the DXIL front end, and through the native one and its binder where
//! a program holds native code: the names and constant buffers an `SGD5` table gives a program,
//! and the key a pack stores it by.

use crate::dxil::container::{Container, ContainerError, PsvResourceKind};
use crate::dxil::plan::hash_name;
use crate::dxil::{translate, Naming, Refusal, Register, ResourceClass, Translated};
use crate::rdna_bind::{self, Unbound};
use or_io::gta5::shaders::sgd5::{Sgd5Program, Sgd5Table};
use or_io::gta5::shaders::sgd5_pack::constant_buffers;
use sha1::{Digest, Sha1};

/// `SGD2`'s resource type codes of what binds a shader-resource register; the others bind no
/// `PSV0` class anyone has matched.
const SRV_CODES: [u8; 5] = [0x01, 0x02, 0x05, 0x07, 0x42];
/// The bytes a program's stream may hold before it is refused unread.
const MAX_STREAM: usize = 64 << 20;

/// Why a GTA VI program is not translated: by the DXIL front end, or, where it holds native code, by
/// the native front end and its binder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gta6Refusal {
    Dxil(Refusal),
    Native(Unbound),
}

impl Gta6Refusal {
    /// The word a census counts by: the DXIL front end's, or `native:` and the binder's.
    pub fn name(&self) -> String {
        match self {
            Self::Dxil(refusal) => refusal.name(),
            Self::Native(unbound) => format!("native:{}", unbound.name()),
        }
    }
}

impl std::fmt::Display for Gta6Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Dxil(refusal) => std::fmt::Display::fmt(refusal, f),
            Self::Native(unbound) => std::fmt::Display::fmt(unbound, f),
        }
    }
}

/// What one GTA VI program came to through the front end its payload takes.
#[derive(Debug)]
pub struct Gta6Program {
    /// The SHA-1 of its inflated container, as hex: its key in a pack.
    pub key: String,
    pub source_bytes: u32,
    /// Whether its inputs read blend indices, which only a skinned pass's vertex program does.
    pub skinned: bool,
    pub translated: Result<Translated, Gta6Refusal>,
}

/// `program` translated from its DEFLATE stream `stream`, read alone; `Err` where it does not
/// inflate. `effect` is the first table of an effect that runs it, which states the hash a
/// drawable names each of a native program's parameters by.
pub fn translate_gta6_program(
    program: &Sgd5Program,
    stream: &[u8],
    effect: Option<&Sgd5Table>,
) -> Result<Gta6Program, String> {
    if stream.len() > MAX_STREAM {
        return Err(format!(
            "program `{}` states a {}-byte stream, past the {MAX_STREAM} bytes one is read to",
            program.name,
            stream.len()
        ));
    }
    let container = program.inflate(stream).map_err(|e| e.to_string())?;
    let inputs = Container::read(&container).and_then(|c| c.inputs());
    let skinned = inputs.is_ok_and(|inputs| {
        (inputs.iter()).any(|e| e.semantic.eq_ignore_ascii_case("BLENDINDICES"))
    });
    Ok(Gta6Program {
        key: Sha1::digest(&container)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        source_bytes: u32::try_from(container.len()).unwrap_or(u32::MAX),
        skinned,
        translated: match translate(&container, &naming(&program.variables, &container)) {
            Err(Refusal::Container(ContainerError::NativeCode { .. })) => {
                rdna_bind::bind(&container, &program.variables, effect).map_err(Gta6Refusal::Native)
            }
            other => other.map_err(Gta6Refusal::Dxil),
        },
    })
}

/// A variable's name: the GTA V engine name its +0x10 or +0x14 hash is of, else `0x` and the +0x14 hash.
fn variable_name(hash: u32, semantic: u32) -> Option<String> {
    let engine = hash_name(hash);
    Some(match engine.starts_with("0x") {
        true => hash_name(semantic),
        false => engine,
    })
}

/// What `table` names in the program `container` holds. A record states a register and no space:
/// a texture's name goes by class and register, for the plan to place where one space holds it,
/// and a constant buffer by its full register where the container's `PSV0` holds it in one space.
fn naming(table: &Sgd5Table, container: &[u8]) -> Naming {
    let mut naming = Naming::default();
    for r in (table.resources.iter()).filter(|r| SRV_CODES.contains(&r.code)) {
        let key = (ResourceClass::Srv, u32::from(r.slot));
        naming.by_register.insert(key, hash_name(r.semantic_hash));
    }
    let psv = Container::read(container).and_then(|c| c.psv());
    let cbvs: Vec<(u32, u32)> = (psv.iter().flat_map(|p| &p.resources))
        .filter(|r| r.kind == PsvResourceKind::Cbv)
        .map(|r| (r.space, r.lower))
        .collect();
    for (slot, buffer) in constant_buffers(table, &variable_name) {
        let mut spaces = (cbvs.iter()).filter(|(_, lower)| *lower == u32::from(slot));
        let (Some((space, _)), None) = (spaces.next(), spaces.next()) else {
            continue;
        };
        let register = Register {
            class: ResourceClass::Cbv,
            space: *space,
            index: u32::from(slot),
        };
        naming.resources.insert(register, buffer.name.clone());
        naming.constant_buffers.insert(register, buffer);
    }
    naming
}

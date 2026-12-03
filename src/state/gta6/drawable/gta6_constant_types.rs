//! How a GTA VI drawable's constant reads where its effect declares type 0x03, a table of 16
//! entries, or type 0x00 or 0x0F, which no drawable holds.

use or_io::gta5::shaders::sgd5::remap_table;
use or_io::gta5::shaders::shader_defs::{ShaderParamDef, ShaderParamKind};

/// Whether `def` declares type 0x03.
pub(in crate::state) fn is_remap(def: &ShaderParamDef) -> bool {
    def.kind == ShaderParamKind::Unknown(3)
}

/// Three words of type 0x03 as their 16 entries: an entry that maps to itself by its index, a
/// remapped one as `index→value`, and either followed by `:flag` where its flag is set.
pub(in crate::state) fn remap_shown(words: &[u32]) -> Option<String> {
    let table = remap_table(<[u32; 3]>::try_from(words).ok()?);
    let entries: Vec<String> = (table.iter().enumerate())
        .map(|(i, &(value, flag))| {
            let entry = match usize::from(value) == i {
                true => i.to_string(),
                false => format!("{i}→{value}"),
            };
            match flag {
                0 => entry,
                _ => format!("{entry}:{flag}"),
            }
        })
        .collect();
    Some(tr!("16 entries {entries}", entries = entries.join(" ")))
}

/// The words of a constant whose effect declares type 0x00 or 0x0F, in hex, with the declaration
/// refused as stale because no drawable holds either type; `None` for any other declaration.
pub(in crate::state) fn stale(words: &[u32], def: &ShaderParamDef) -> Option<String> {
    let code = match def.kind {
        ShaderParamKind::Bool => 0x00,
        ShaderParamKind::Unknown(0x0F) => 0x0F,
        _ => return None,
    };
    let values: Vec<String> = words.iter().map(|w| format!("{w:#010X}")).collect();
    Some(tr!(
        "{values}; its effect declares type {code}, which no drawable holds, so that declaration is refused as stale",
        values = values.join(", "),
        code = format!("{code:#04X}"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(kind: ShaderParamKind) -> ShaderParamDef {
        ShaderParamDef {
            name: "hash_01234567".to_string(),
            name_hash: 0x0123_4567,
            kind,
            array_len: 1,
            register: 0,
            cbuffer: None,
            drawable_place: None,
            semantic: None,
            semantic_hash: None,
            ui_name: None,
            default: None,
            preset_default: None,
        }
    }

    #[test]
    fn a_boolean_or_structure_declaration_is_refused_as_stale_and_any_other_is_not() {
        let line = stale(&[1, 0xAB], &def(ShaderParamKind::Unknown(0x0F))).expect("stale");
        assert!(line.starts_with("0x00000001, 0x000000AB;"), "{line}");
        assert!(line.contains("type 0x0F"), "{line}");
        assert!(stale(&[1], &def(ShaderParamKind::Bool)).is_some());
        assert_eq!(stale(&[1], &def(ShaderParamKind::Float)), None);
    }
}

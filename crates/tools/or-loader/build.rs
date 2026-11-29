//! Generates the winmm export stubs: every export of the host's own winmm.dll becomes a jump
//! through a table this library fills at start, so the engine's winmm imports work unchanged
//! through the proxy.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The loader is a Windows library: on any other target the crate is empty and needs no stubs.
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").expect("the build's OUT_DIR"));
    let winmm = PathBuf::from(env::var("windir").expect("windir"))
        .join("System32")
        .join("winmm.dll");
    let exports = exports_of(&fs::read(&winmm).expect("the host's winmm.dll reads"));
    let mut asm = String::new();
    let mut statics = String::new();
    let mut table = String::from(
        "/// Every winmm export with the table slot its stub jumps through.\npub(crate) fn table() -> Vec<(&'static str, *mut usize)> {\n    vec![\n",
    );
    let mut def = String::from("LIBRARY winmm\nEXPORTS\n");
    // winmm exports some functions under two names on one ordinal; the first name carries the
    // stub, the others become def aliases of it.
    let mut primary_of: std::collections::BTreeMap<u32, String> = std::collections::BTreeMap::new();
    for (name, ordinal) in &exports {
        if let Some(primary) = primary_of.get(ordinal) {
            def.push_str(&format!("  {name} = {primary}\n"));
            continue;
        }
        primary_of.insert(*ordinal, name.clone());
        let slot = format!("or_loader_winmm_{}", sanitize(name));
        asm.push_str(&format!(
            ".globl {name}\n{name}:\n    jmp qword ptr [rip + {slot}]\n"
        ));
        statics.push_str(&format!(
            "#[no_mangle]\npub static mut {slot}: usize = 0;\n"
        ));
        table.push_str(&format!(
            "        (\"{name}\", std::ptr::addr_of_mut!({slot})),\n"
        ));
        def.push_str(&format!("  {name} = {name} @{ordinal}\n"));
    }
    table.push_str("    ]\n}\n");
    let mut file = String::new();
    file.push_str("core::arch::global_asm!(\n");
    file.push_str(&format!("{asm:?}"));
    file.push_str(");\n\n");
    file.push_str("#[allow(static_mut_refs)]\n");
    file.push_str(&statics);
    file.push('\n');
    file.push_str("#[allow(static_mut_refs)]\n");
    file.push_str(&table);
    fs::write(out.join("winmm_stubs.rs"), file).expect("the stubs are written");
    fs::write(out.join("winmm.def"), def).expect("the def is written");
    let def_arg = format!("/DEF:{}", out.join("winmm.def").display());
    println!("cargo:rustc-cdylib-link-arg={def_arg}");
}

/// `_` is legal in a symbol but not in our table names' suffix; keep the name readable.
fn sanitize(name: &str) -> String {
    name.replace('_', "u_")
}

/// The named exports of a PE: (name, ordinal).
fn exports_of(d: &[u8]) -> Vec<(String, u32)> {
    let u16_at = |at: usize| u16::from_le_bytes([d[at], d[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]);
    let pe = u32_at(0x3C) as usize;
    let opt = pe + 24;
    let magic = u16_at(opt);
    let data_dir = opt + if magic == 0x20B { 112 } else { 96 };
    let export_rva = u32_at(data_dir) as usize;
    let nsec = u16_at(pe + 6) as usize;
    let sec_table = opt + u16_at(pe + 20) as usize;
    let mut sections = Vec::new();
    for i in 0..nsec {
        let at = sec_table + i * 40;
        let vsize = u32_at(at + 8) as usize;
        let vaddr = u32_at(at + 12) as usize;
        let rsize = u32_at(at + 16) as usize;
        let rptr = u32_at(at + 20) as usize;
        sections.push((vaddr, vsize.max(rsize), rptr));
    }
    let to_off = |rva: usize| -> Option<usize> {
        sections
            .iter()
            .find(|(vaddr, size, _)| *vaddr <= rva && rva < vaddr + size)
            .map(|(vaddr, _, rptr)| rptr + (rva - vaddr))
    };
    let at = to_off(export_rva).expect("the export table is mapped");
    let ord_base = u32_at(at + 16);
    let n_names = u32_at(at + 24) as usize;
    let names_rva = u32_at(at + 32) as usize;
    let ords_rva = u32_at(at + 36) as usize;
    let names = to_off(names_rva).expect("the export names are mapped");
    let ords = to_off(ords_rva).expect("the export ordinals are mapped");
    let mut out = Vec::with_capacity(n_names);
    for i in 0..n_names {
        let nrva = u32_at(names + i * 4) as usize;
        let at = to_off(nrva).expect("an export name is mapped");
        let end = d[at..].iter().position(|b| *b == 0).expect("a name ends");
        let name = String::from_utf8_lossy(&d[at..at + end]).into_owned();
        let index = u16_at(ords + i * 2) as u32;
        out.push((name, ord_base + index));
    }
    out
}

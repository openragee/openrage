//! `openrage-cli gta6-mission`: the mission state tables of an inflated body of a GTA VI script
//! archive, as `rpf scan-body` writes one, read by the body's own block table. Nothing is written.

use std::collections::HashMap;
use std::process::ExitCode;

use or_io::gta6::mission_tables::{state_key, Body, Run};
use or_io::gta6::names::Vocabulary;

mod other;

/// ` (name)` where `vocabulary` holds the one name the 32-bit `hash` names, else nothing.
fn said32(vocabulary: &Vocabulary, hash: u32) -> String {
    (vocabulary.name32(hash)).map_or_else(String::new, |name| format!(" ({name})"))
}

const USAGE: &str = "usage: gta6-mission <inflated_body_file> [--name STATE]...";

pub fn run(args: &[String]) -> ExitCode {
    let mut names: HashMap<u32, &str> = HashMap::new();
    let mut file: Option<&str> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--name" | "-n" => match rest.next() {
                Some(name) => {
                    names.insert(state_key(name), name);
                }
                None => return crate::usage_error("--name needs a value"),
            },
            path if file.is_none() && !path.starts_with('-') => file = Some(path),
            _ => return crate::usage_error(USAGE),
        }
    }
    let Some(file) = file else {
        return crate::usage_error(USAGE);
    };
    let read = std::fs::read(file)
        .map_err(|e| e.to_string())
        .and_then(|bytes| lines(&bytes, &names, crate::gta6::names::vocabulary()));
    match read {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {file}: {e}");
            ExitCode::from(1)
        }
    }
}

/// The lines of the body `bytes`, a state named by `names` where given there, else by `vocabulary`.
fn lines(
    bytes: &[u8],
    names: &HashMap<u32, &str>,
    vocabulary: &Vocabulary,
) -> Result<Vec<String>, String> {
    let body = Body::open(bytes).map_err(|e| e.to_string())?;
    let tables = body.tables(bytes).map_err(|e| e.to_string())?;
    let mut out = vec![format!(
        "{} state tables of {} records in {} blocks, each found by the body's block table and type table",
        tables.len(),
        tables.iter().map(|t| t.records.len()).sum::<usize>(),
        body.blocks.len()
    )];
    for (k, table) in tables.iter().enumerate() {
        out.push(format!(
            "table {k} at {:#X}, block {}: {} states",
            table.offset,
            table.block + 1,
            table.records.len()
        ));
        for r in &table.records {
            let name =
                (names.get(&r.key)).map_or_else(|| said32(vocabulary, r.key), |n| format!(" {n}"));
            let (block, offset) = r.run.map_or((0, 0), |(block, offset)| (block + 1, offset));
            out.push(format!(
                "  {:#010X}{name}  {} elements at {offset:#X} of block {block}",
                r.key, r.count
            ));
            match body.run(bytes, &tables, r) {
                None => {}
                Some(Run::Table(to)) => out.push(format!("    records of table {to}")),
                Some(Run::Other { element }) => {
                    out.push(format!(
                        "    elements of {element:#X} bytes that are not placed in the world"
                    ));
                    out.extend(other::lines(bytes, &body, r, vocabulary));
                }
                Some(Run::Placed(elements)) => {
                    for (at, e) in elements {
                        let [x, y, z] = e.position;
                        let [a, b, c] = e.rotation;
                        out.push(format!(
                            "    element at {at:#X}: archetype {:#010X}{}, position {x:.3} {y:.3} {z:.3}, rotation {a:.3} {b:.3} {c:.3}, link {:#010X}",
                            e.archetype, said32(vocabulary, e.archetype), e.link
                        ));
                    }
                }
            }
        }
    }
    Ok(out)
}

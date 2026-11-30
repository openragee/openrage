//! `openrage-cli project acceptance`: the lines of the acceptance sheet a built folder concerns, and which nobody has checked in game.
//!
//! ⚠ It reads the sheet the binary was built with and the names of the files a build wrote. It runs nothing and writes nothing, and a
//! line it prints as loaded is a result a person wrote into the sheet.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use or_project::acceptance::{kinds_in, Concern, Place, Seen, Sheet, Verdict};
use or_project::Target;

use crate::project::{parse, Failure};
use Failure::{Run, Usage};

/// The two editions a line is checked for, in the order they are printed.
const EDITIONS: [Target; 2] = [Target::Legacy, Target::Enhanced];

pub(crate) fn acceptance(args: &[String]) -> Result<ExitCode, Failure> {
    let sheet = Sheet::shipped().map_err(|e| Run(e.to_string()))?;
    acceptance_to(args, &sheet, &mut std::io::stdout().lock())
}

/// What a build's report says of `sheet` for the folder it wrote: what was seen in game of its kinds of file, and where the steps to check are.
///
/// ⚠ The sentences are `Sheet::seen`'s, which the Build tab says too, so the command and the screen read one sheet one way: by the
/// results from where the build loads, story mode for a pack or a package and a server for a resource folder.
pub(crate) fn seen_lines(sheet: &Sheet, built: &Path, stated: Option<Target>) -> Vec<String> {
    let kinds: BTreeSet<String> = match kinds_in(built) {
        Ok(counted) => counted.into_keys().collect(),
        Err(why) => return vec![format!("not read against the acceptance sheet: {why}")],
    };
    let seen = sheet.seen(&kinds, stated, Place::of_built(built));
    let mut lines: Vec<String> = (seen.iter())
        .map(|(edition, seen)| seen.sentence(*edition))
        .collect();
    if !seen.is_empty() {
        lines.extend(sheet.silent_sentence(&kinds));
    }
    if seen.iter().any(|(_, seen)| matches!(seen, Seen::Not(_))) {
        // ⚠ Between quotes, since a folder under a person's own name often holds a space, and the line is there to be copied.
        lines.push(format!(
            "to check: openrage-cli project acceptance \"{}\" lists what to look for, and docs/guides/In_Game_Acceptance.md says how",
            built.display()
        ));
    }
    lines
}

/// Prints [`seen_lines`] for the sheet the binary was built with, under the report of the build that wrote `built`.
pub(crate) fn report_seen(built: &Path, stated: Option<Target>) {
    let lines = match Sheet::shipped() {
        Ok(sheet) => seen_lines(&sheet, built, stated),
        Err(e) => vec![e.to_string()],
    };
    for line in lines {
        println!("  {line}");
    }
}

/// What the sheet holds of a line for one edition, as the end of a line that names the edition.
fn standing(concern: &Concern) -> String {
    let Some(seen) = concern.newest else {
        return "not checked in game".to_string();
    };
    let when = format!(
        "{} on {}, game build {}",
        seen.place.label(),
        seen.date,
        seen.build
    );
    match &seen.verdict {
        Verdict::Loaded => format!("loaded {when}"),
        Verdict::NotLoaded => format!("not loaded {when}"),
        Verdict::LoadedWithFault(fault) => format!("loaded with a fault {when}: {fault}"),
    }
}

/// Prints the lines of `sheet` about the build the arguments name to `out`.
fn acceptance_to(
    args: &[String],
    sheet: &Sheet,
    out: &mut impl Write,
) -> Result<ExitCode, Failure> {
    let (positional, _) = parse(args, &[])?;
    let [built] = positional.as_slice() else {
        return Err(Usage("expected one <built folder>".into()));
    };
    let counted = kinds_in(Path::new(built)).map_err(Run)?;
    let kinds: BTreeSet<String> = counted.keys().cloned().collect();
    let mut text = format!(
        "{built}: {} file(s) of {} kind(s)\n",
        counted.values().sum::<usize>(),
        counted.len()
    );
    let by_edition = EDITIONS.map(|edition| sheet.about(&kinds, edition));
    let [first, _] = &by_edition;
    for (index, concern) in first.iter().enumerate() {
        let line = concern.line;
        text.push_str(&format!(
            "  {} (.{}, {} file(s); {})\n    do:       {}\n    look for: {}\n",
            line.id,
            line.kind,
            counted.get(&line.kind).copied().unwrap_or_default(),
            line.row,
            line.action,
            line.look_for
        ));
        for (edition, concerns) in EDITIONS.iter().zip(&by_edition) {
            let label = format!("{}:", edition.generation().edition_label());
            text.push_str(&format!("    {label:<9} {}\n", standing(&concerns[index])));
        }
    }
    let silent: Vec<String> = (sheet.without_a_line(&kinds).iter())
        .map(|kind| format!(".{kind} ({} file(s))", counted[*kind]))
        .collect();
    if !silent.is_empty() {
        text.push_str(&format!(
            "  the sheet has no line about: {}\n",
            silent.join(", ")
        ));
    }
    if !first.is_empty() {
        // ⚠ Counted by the runs from where this build loads: a line seen only in the other place is not seen for it.
        let place = Place::of_built(Path::new(built));
        let unseen: Vec<String> = (EDITIONS.iter().zip(&by_edition))
            .map(|(edition, concerns)| {
                let not_seen = |c: &&Concern| !c.line.loaded_in(*edition, place);
                format!(
                    "{} of {} line(s) for {}",
                    concerns.iter().filter(not_seen).count(),
                    concerns.len(),
                    edition.generation().edition_label()
                )
            })
            .collect();
        text.push_str(&format!(
            "not seen to load {}: {}\n",
            place.label(),
            unseen.join(", ")
        ));
    }
    text.push_str(
        "A build checks the files. Only a result a person wrote into the sheet says GTA V loaded them:\n\
         docs/guides/In_Game_Acceptance.md says how.\n",
    );
    out.write_all(text.as_bytes())
        .map_err(|e| Run(e.to_string()))?;
    Ok(ExitCode::SUCCESS)
}

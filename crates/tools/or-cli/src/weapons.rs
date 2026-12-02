//! `openrage-cli weapons`: validate the weapons of a project and say what the rules find, and read a build back against them.
//!
//! The plan and the build of weapons are `openrage-cli project plan` and `build`:
//! a weapons content is content like any other, and goes through the one plan.

use std::process::ExitCode;

use or_project::ModuleKind;
use or_weapons::{planned, Depth, Severity};
use serde_json::json;

use crate::project::{
    exit_code_of, plan_holds_contribution, run_validation, run_verification, CheckRow, Failure,
    ModuleValidation, ValidationRow,
};
use Failure::{Run, Usage};

pub fn run(args: &[String]) -> ExitCode {
    let rest = args.get(1..).unwrap_or_default();
    let result = match args.first().map(String::as_str) {
        Some("validate") => validate(rest),
        Some("verify") => verify(rest),
        Some("-h" | "--help" | "help") => {
            print_usage();
            return ExitCode::SUCCESS;
        }
        Some(other) => Err(Usage(format!("unknown weapons command: {other}"))),
        None => {
            print_usage();
            return ExitCode::from(2);
        }
    };
    exit_code_of(result)
}

fn print_usage() {
    eprintln!(
        "Usage:\n  \
         openrage-cli weapons validate <project.openrage-proj> [--module <id>] [--json]\n  \
         openrage-cli weapons verify   <project.openrage-proj> [--build <id>] [--out <folder>] [--json]\n\n\
         validate reads every source of the weapons content, opens its metadata through the typed\n\
         family, reads the weapons the metadata defines, and lists what the rules find, each with a\n\
         code and a severity. It exits 1 when a finding that is not waived is an error.\n\
         verify reads the resource a build wrote against the weapons it was made of: that each\n\
         source reached the place the plan gave it, that every data file reloads and defines the\n\
         weapons, and that the manifest registers it. It exits 1 when a check fails.\n\
         The plan and the build are `openrage-cli project plan` and `build`; weapons go through\n\
         them as any content does.\n\n\
         A build checks the files. It does not test that GTA V loads them.\n"
    );
}

/// Read each resource the build of an output wrote against the weapons content it holds.
fn verify(args: &[String]) -> Result<ExitCode, Failure> {
    run_verification(
        args,
        ModuleKind::Weapons,
        "weapons",
        |project, module, plan, plan_count, folder| {
            // ⚠ Open, not Stat: the type a data file registers under comes from its opened metadata, and without it the manifest is never checked.
            let (model, facts, planned) =
                planned(&project.folder(), module, Depth::Open).map_err(|e| e.to_string())?;
            // ⚠ A split divides between contents and never cuts one, so a module is read in the resource that holds its files.
            if plan_count > 1 && !plan_holds_contribution(plan, &planned.contribution.files) {
                return Ok(None);
            }
            let found = or_weapons::verify::verify(&model, &facts, folder);
            let rows = found
                .checks
                .iter()
                .map(|c| CheckRow {
                    name: c.name.clone(),
                    passed: c.passed,
                    detail: c.detail.clone(),
                })
                .collect();
            Ok(Some((found.is_clean(), rows)))
        },
    )
}

fn validate(args: &[String]) -> Result<ExitCode, Failure> {
    run_validation(
        args,
        ModuleKind::Weapons,
        "weapons",
        20,
        |project, module| {
            let (model, _, planned) = planned(&project.folder(), module, Depth::Open)
                .map_err(|e| Run(format!("content `{}`: {e}", module.id)))?;
            let blocked = planned.findings.iter().any(or_weapons::Finding::blocks);
            let findings_json = json!(planned.findings);
            let rows = planned
                .findings
                .iter()
                .map(|f| ValidationRow {
                    code: f.code.to_string(),
                    severity: match f.severity {
                        Severity::Error => "error",
                        Severity::Warning => "warning",
                        Severity::Info => "note",
                    },
                    message: f.message.clone(),
                    waived: f.waived.clone(),
                })
                .collect();
            Ok(ModuleValidation {
                subject: format!("{} weapon(s)", model.weapons.len()),
                blocked,
                findings_json,
                rows,
            })
        },
    )
}

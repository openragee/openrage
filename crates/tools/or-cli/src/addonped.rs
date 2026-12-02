//! `openrage-cli addonped`: validate the addon peds of a project and say what the rules find, and read a build back against them.
//!
//! The plan and the build of addon peds are `openrage-cli project plan` and `build`:
//! an addon ped is content like any other, and goes through the one plan.

use std::process::ExitCode;

use or_addonped::{planned, Depth, Finding, Severity};
use or_project::ModuleKind;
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
        Some(other) => Err(Usage(format!("unknown addonped command: {other}"))),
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
         openrage-cli addonped validate <project.openrage-proj> [--module <id>] [--json]\n  \
         openrage-cli addonped verify   <project.openrage-proj> [--build <id>] [--out <folder>] [--json]\n\n\
         validate reads every file of the addon ped content, opens it through its reader, reads the\n\
         names the data file defines peds under, and lists what the rules find, each with a code and a\n\
         severity. It exits 1 when a finding that is not waived is an error.\n\
         verify reads the resource a build wrote against the addon peds it was made of: that each\n\
         ped's model streams under its name, that the data file reloads and defines every ped, and\n\
         that the manifest registers it. It exits 1 when a check fails.\n\
         The plan and the build are `openrage-cli project plan` and `build`; an addon ped goes\n\
         through them as any content does.\n\n\
         A build checks the files. It does not test that GTA V loads them.\n"
    );
}

/// Read each resource the build of an output wrote against the addon ped content it holds.
fn verify(args: &[String]) -> Result<ExitCode, Failure> {
    run_verification(
        args,
        ModuleKind::AddonPed,
        "addon ped",
        |project, module, plan, plan_count, folder| {
            let (model, planned) =
                planned(&project.folder(), module, Depth::Open).map_err(|e| e.to_string())?;
            // ⚠ A split divides between contents and never cuts one, so a module is read in the resource that holds its files.
            if plan_count > 1 && !plan_holds_contribution(plan, &planned.contribution.files) {
                return Ok(None);
            }
            let found = or_addonped::verify::verify(&model, folder);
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
        ModuleKind::AddonPed,
        "addon ped",
        20,
        |project, module| {
            let (model, planned) = planned(&project.folder(), module, Depth::Open)
                .map_err(|e| Run(format!("content `{}`: {e}", module.id)))?;
            let blocked = planned.findings.iter().any(Finding::blocks);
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
                subject: format!("{} ped(s)", model.peds.len()),
                blocked,
                findings_json,
                rows,
            })
        },
    )
}

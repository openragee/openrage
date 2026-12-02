//! `openrage-cli particles`: list the effects of a project's particle files, validate them and say what the rules find, and read a build back against them.
//!
//! The plan and the build of particles are `openrage-cli project plan` and `build`:
//! a particles content is content like any other, and goes through the one plan.

use std::process::ExitCode;

use or_particles::{planned, Depth, Severity};
use or_project::ModuleKind;
use serde_json::json;

use crate::project::{
    exit_code_of, modules_of, parse, plan_holds_contribution, run_validation, run_verification,
    CheckRow, Failure, ModuleValidation, ValidationRow,
};
use Failure::{Run, Usage};

pub fn run(args: &[String]) -> ExitCode {
    let rest = args.get(1..).unwrap_or_default();
    let result = match args.first().map(String::as_str) {
        Some("list") => list(rest),
        Some("validate") => validate(rest),
        Some("verify") => verify(rest),
        Some("-h" | "--help" | "help") => {
            print_usage();
            return ExitCode::SUCCESS;
        }
        Some(other) => Err(Usage(format!("unknown particles command: {other}"))),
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
         openrage-cli particles list     <project.openrage-proj> [--module <id>]\n  \
         openrage-cli particles validate <project.openrage-proj> [--module <id>] [--json]\n  \
         openrage-cli particles verify   <project.openrage-proj> [--build <id>] [--out <folder>] [--json]\n\n\
         list names the effects each particle file of the content holds, with the rules and textures\n\
         beside them.\n\
         validate reads every source of the particles content, opens the rules it states, and lists\n\
         what the rules find, each with a code and a severity. It exits 1 when a finding that is not\n\
         waived is an error.\n\
         verify reads the resource a build wrote against the particle files it was made of: that each\n\
         source reached the place the plan gave it and reloads as a particle list. It exits 1 when a\n\
         check fails. The plan and the build are `openrage-cli project plan` and `build`; particles\n\
         go through them as any content does.\n\n\
         A build checks the files. It does not test that GTA V loads them.\n"
    );
}

/// Read each resource the build of an output wrote against the particles content it holds.
fn verify(args: &[String]) -> Result<ExitCode, Failure> {
    run_verification(
        args,
        ModuleKind::Particles,
        "particles",
        |project, module, plan, plan_count, folder| {
            // ⚠ Open, not Stat: the rules a source states are read at that depth.
            let (model, facts, planned) =
                planned(&project.folder(), module, Depth::Open).map_err(|e| e.to_string())?;
            // ⚠ A split divides between contents and never cuts one, so a module is read in the resource that holds its files.
            if plan_count > 1 && !plan_holds_contribution(plan, &planned.contribution.files) {
                return Ok(None);
            }
            let found = or_particles::verify::verify(&model, &facts, folder);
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
        ModuleKind::Particles,
        "particles",
        20,
        |project, module| {
            let (model, _, planned) = planned(&project.folder(), module, Depth::Open)
                .map_err(|e| Run(format!("content `{}`: {e}", module.id)))?;
            let blocked = planned.findings.iter().any(or_particles::Finding::blocks);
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
                subject: format!("{} particle file(s)", model.assets.len()),
                blocked,
                findings_json,
                rows,
            })
        },
    )
}

/// Name the effects each particle file of the content holds.
fn list(args: &[String]) -> Result<ExitCode, Failure> {
    let (positional, flags) = parse(args, &["--module"])?;
    let (project, modules) = modules_of(&positional, &flags, ModuleKind::Particles, "particles")?;
    for id in modules {
        let module = project
            .container
            .module(&id)
            .expect("chosen from the container");
        let (model, facts, _) = planned(&project.folder(), module, Depth::Open)
            .map_err(|e| Run(format!("content `{id}`: {e}")))?;
        println!("content {id}: {} particle file(s)", model.assets.len());
        for asset in &model.assets {
            match facts.source(&asset.source).and_then(|s| s.inside.as_ref()) {
                Some(Ok(inside)) => {
                    println!(
                        "  {}: {} effect(s), {} emitter rule(s), {} particle rule(s), {} texture(s){}",
                        asset.source,
                        inside.effects.len(),
                        inside.emitter_rules,
                        inside.particle_rules,
                        inside.textures,
                        if inside.models { ", with models" } else { "" }
                    );
                    for effect in &inside.effects {
                        println!("    {effect}");
                    }
                }
                Some(Err(why)) => println!("  {}: {why}", asset.source),
                None => println!("  {}: not readable", asset.source),
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

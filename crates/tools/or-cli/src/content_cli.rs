//! Shared `validate` and `verify` runners for content CLIs (`addonped`, `particles`, `weapons`, `maps`, `wardrobe`).

use std::path::Path;
use std::process::ExitCode;

use or_project::{verify, Module, ModuleKind, Plan, Project};
use serde_json::Value;

use crate::project::{modules_of, parse, planned, root_of, Failure};
use Failure::Run;

/// One finding row rendered by [`run_validation`].
pub(crate) struct ValidationRow {
    pub code: String,
    /// `"error"`, `"warning"`, or `"note"`.
    pub severity: &'static str,
    pub message: String,
    pub waived: Option<String>,
}

/// One module's validation report returned to [`run_validation`].
pub(crate) struct ModuleValidation {
    /// Leading item count phrase, e.g. `"3 ped(s)"` or `"2 garment(s) placed"`.
    pub subject: String,
    pub blocked: bool,
    pub findings_json: Value,
    pub rows: Vec<ValidationRow>,
}

/// Shared `validate` subcommand runner for every content CLI (`addonped`, `particles`, `weapons`, `maps`, `wardrobe`).
pub(crate) fn run_validation(
    args: &[String],
    kind: ModuleKind,
    label: &str,
    code_width: usize,
    mut check: impl FnMut(&Project, &Module) -> Result<ModuleValidation, Failure>,
) -> Result<ExitCode, Failure> {
    let json_out = args.iter().any(|a| a == "--json");
    let rest: Vec<String> = args.iter().filter(|a| *a != "--json").cloned().collect();
    let (positional, flags) = parse(&rest, &["--module"])?;
    let (project, modules) = modules_of(&positional, &flags, kind, label)?;
    let mut blocked = false;
    let mut reports = Vec::new();
    for id in modules {
        let module = project
            .container
            .module(&id)
            .expect("chosen from the container");
        let report = check(&project, module)?;
        blocked |= report.blocked;
        if json_out {
            reports.push(serde_json::json!({ "module": id, "findings": report.findings_json }));
            continue;
        }
        let count = |sev: &str| {
            report
                .rows
                .iter()
                .filter(|r| r.severity == sev && r.waived.is_none())
                .count()
        };
        let waived = report.rows.iter().filter(|r| r.waived.is_some()).count();
        println!(
            "content {id}: {}, {} error(s), {} warning(s), {} note(s), {waived} waived",
            report.subject,
            count("error"),
            count("warning"),
            count("note"),
        );
        for row in &report.rows {
            match &row.waived {
                Some(reason) => println!(
                    "  waived  {:<code_width$} {} (waived: {reason})",
                    row.code, row.message
                ),
                None => println!(
                    "  {:<7} {:<code_width$} {}",
                    row.severity, row.code, row.message
                ),
            }
        }
    }
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&Value::Array(reports)).expect("JSON serialises")
        );
    }
    Ok(if blocked {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// One verification check row returned by a content verifier to [`run_verification`].
pub(crate) struct CheckRow {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

/// Whether `plan` holds all of `contribution_files` (used to identify the resource holding a module in split builds).
pub(crate) fn plan_holds_contribution(
    plan: &Plan,
    contribution_files: &[or_project::PlannedFile],
) -> bool {
    !contribution_files.is_empty()
        && contribution_files
            .iter()
            .all(|f| plan.files.iter().any(|p| p.path == f.path))
}

/// Shared `verify` subcommand runner for content CLIs (`addonped`, `particles`, `weapons`, `maps`).
/// Supports `--build`, `--out`, and `--json`, checks output folder existence and `or_project::verify`,
/// and records/fails on planning errors instead of silently skipping broken modules.
pub(crate) fn run_verification(
    args: &[String],
    kind: ModuleKind,
    label: &str,
    mut verify_module: impl FnMut(
        &Project,
        &Module,
        &Plan,
        usize,
        &Path,
    ) -> Result<Option<(bool, Vec<CheckRow>)>, String>,
) -> Result<ExitCode, Failure> {
    let json_out = args.iter().any(|a| a == "--json");
    let rest: Vec<String> = args.iter().filter(|a| *a != "--json").cloned().collect();
    let (positional, flags) = parse(&rest, &["--build", "--out"])?;
    let (project, plans) = planned(&positional, &flags)?;
    let root = root_of(&positional[0], &flags);
    let mut clean = true;
    let mut seen = false;
    let mut json_reports = Vec::new();
    for plan in &plans {
        let Some(output) = project.container.output(&plan.output) else {
            continue;
        };
        let folder = root.join(&plan.resource);
        let matching: Vec<&Module> = (project.container.modules.iter())
            .filter(|m| m.kind == kind && output.take.contains(&m.id))
            .collect();
        if matching.is_empty() {
            continue;
        }
        let mut resource_problems = Vec::new();
        let mut reloaded = String::new();
        if !folder.is_dir() {
            resource_problems.push(format!(
                "{} is not built: there is no such folder",
                folder.display()
            ));
            clean = false;
        } else {
            let proj_found = verify(plan, &folder);
            reloaded = proj_found.reload_line();
            if !proj_found.problems.is_empty() {
                resource_problems.extend(proj_found.problems);
                clean = false;
            }
        }
        let mut module_docs = Vec::new();
        for module in matching {
            seen = true;
            if !folder.is_dir() {
                continue;
            }
            match verify_module(&project, module, plan, plans.len(), &folder) {
                Ok(None) => {}
                Ok(Some((mod_clean, checks))) => {
                    clean &= mod_clean;
                    if json_out {
                        let rows: Vec<Value> = checks
                            .iter()
                            .map(|c| {
                                serde_json::json!({
                                    "name": c.name,
                                    "passed": c.passed,
                                    "detail": c.detail,
                                })
                            })
                            .collect();
                        module_docs.push(serde_json::json!({
                            "module": module.id,
                            "clean": mod_clean,
                            "checks": rows,
                        }));
                    } else {
                        println!("content {} in {}:", module.id, folder.display());
                        for check in &checks {
                            let mark = if check.passed { "ok  " } else { "FAIL" };
                            println!("  {mark} {}: {}", check.name, check.detail);
                        }
                    }
                }
                Err(why) => {
                    clean = false;
                    let msg = format!("content `{}`: {why}", module.id);
                    resource_problems.push(msg.clone());
                    if !json_out {
                        println!("  problem: {msg}");
                    }
                }
            }
        }
        if json_out {
            json_reports.push(serde_json::json!({
                "resource": plan.resource,
                "folder": folder.display().to_string(),
                "clean": resource_problems.is_empty() && module_docs.iter().all(|d| d["clean"].as_bool().unwrap_or(false)),
                "problems": resource_problems,
                "reloaded": reloaded,
                "modules": module_docs,
            }));
        } else {
            for problem in &resource_problems {
                println!("  problem: {problem}");
            }
        }
    }
    if !seen {
        return Err(Run(format!(
            "{} holds no {label} content that a build takes",
            positional[0]
        )));
    }
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&Value::Array(json_reports)).expect("JSON serialises")
        );
    } else if clean {
        println!("This checks the files. It does not test that GTA V loads them.");
    }
    Ok(if clean {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

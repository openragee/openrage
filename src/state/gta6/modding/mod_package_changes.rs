//! What the installed GTA VI mod packages changed, row by row against the originals the installer
//! kept, read as a listed job and grouped by package for the Mods panel; a row opens in the Files tree.

use std::sync::Arc;

use or_project::gta6_mod::changes::Changes as Gta6ModChanges;

use super::mod_package::{Ended, Gta6Mods, Running};
use crate::state::jobs::{JobKind, Outcome, Then};
use crate::state::navigation::Arrival;
use crate::state::rpf9_scan::rpf9_table;
use crate::state::AppState;

/// The indices of `changes`' rows by the package that changed them, in the installed order, those no listed package names last under `None`.
pub(crate) fn by_package(changes: &Gta6ModChanges) -> Vec<(Option<&str>, Vec<usize>)> {
    let mut groups: Vec<(Option<&str>, Vec<usize>)> = (changes.order.iter())
        .map(|name| (Some(name.as_str()), Vec::new()))
        .collect();
    groups.push((None, Vec::new()));
    let last = groups.len() - 1;
    for (at, row) in changes.rows.iter().enumerate() {
        let group = (row.package.as_deref())
            .and_then(|name| groups.iter().position(|(n, _)| *n == Some(name)))
            .unwrap_or(last);
        groups[group].1.push(at);
    }
    groups.retain(|(_, rows)| !rows.is_empty());
    groups
}

impl AppState {
    /// Compare each archive the installed packages changed with the original the installer kept, as a listed job that only reads.
    pub(crate) fn compare_gta6_mods(&mut self) {
        if self.gta6_package_job_runs() {
            return;
        }
        let Some(install) = self.gta6_mods_install() else {
            self.show_error_toast(tr!(
                "Choose a GTA VI install first: a package is installed into one"
            ));
            return;
        };
        let packages = (self.panels.get::<Gta6Mods>())
            .map(|mods| mods.packages.clone())
            .unwrap_or_default();
        let job = Running::new(tr!(
            "Comparing the archives the mod packages changed under {install} with their kept originals",
            install = install.display()
        ));
        self.panels.get_or_default_mut::<Gta6Mods>().running = Some(Arc::clone(&job));
        let rpf9 = self.gta6.rpf9.clone();
        std::thread::spawn(move || {
            let compared = rpf9_table::keys(&rpf9).and_then(|keys| {
                let resolver = rpf9_table::resolver();
                or_project::gta6_mod::changes::changes(
                    &install,
                    &keys,
                    &resolver,
                    &packages,
                    None,
                    &mut |d, t| job.tick(d, t),
                )
            });
            let ended = match compared {
                _ if job.cancel.is_set() => Ended::Stopped,
                Ok(changes) => Ended::Compared(changes),
                Err(why) => Ended::Failed(why),
            };
            job.end(ended);
        });
    }

    /// Keep what a comparison found for the Mods panel, and say it in the job list.
    pub(super) fn gta6_mods_compared(&mut self, changes: Gta6ModChanges) {
        let said = tr_n!(
            "{count} row differs from the originals the installer kept. Nothing was written.",
            "{count} rows differ from the originals the installer kept. Nothing was written.",
            changes.rows.len()
        );
        self.jobs
            .record(JobKind::ModPackage, Outcome::Done(Then::Nothing), said);
        self.panels.get_or_default_mut::<Gta6Mods>().changes = Some(changes);
    }

    /// Open row `at` of the last comparison in the Files tree, as a double click on its row there does.
    pub(crate) fn open_gta6_mod_change(&mut self, at: usize) {
        let Some(install) = self.gta6_mods_install() else {
            return;
        };
        let change = (self.panels.get::<Gta6Mods>())
            .and_then(|mods| mods.changes.as_ref())
            .and_then(|changes| changes.rows.get(at))
            .cloned();
        if let Some(change) = change {
            let archive = install.join(&change.archive);
            self.walk_to(&archive, vec![change.tree_path], Arrival::Open);
        }
    }
}

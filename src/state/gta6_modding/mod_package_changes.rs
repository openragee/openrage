//! What the installed GTA VI mod packages changed, row by row against the originals the installer
//! kept, read as a listed job and grouped by package for the Mods panel; a row opens in the Files tree.

use std::sync::Arc;

use or_cli::Gta6ModChanges;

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
        let packages = (self.panels.peek::<Gta6Mods>())
            .map(|mods| mods.packages.clone())
            .unwrap_or_default();
        let job = Running::new(tr!(
            "Comparing the archives the mod packages changed under {install} with their kept originals",
            install = install.display()
        ));
        self.panels.get::<Gta6Mods>().running = Some(Arc::clone(&job));
        std::thread::spawn(move || {
            let compared = rpf9_table::keys().and_then(|keys| {
                let resolver = rpf9_table::resolver();
                or_cli::gta6_mod_changes(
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
        self.panels.get::<Gta6Mods>().changes = Some(changes);
    }

    /// Open row `at` of the last comparison in the Files tree, as a double click on its row there does.
    pub(crate) fn open_gta6_mod_change(&mut self, at: usize) {
        let Some(install) = self.gta6_mods_install() else {
            return;
        };
        let change = (self.panels.peek::<Gta6Mods>())
            .and_then(|mods| mods.changes.as_ref())
            .and_then(|changes| changes.rows.get(at))
            .cloned();
        if let Some(change) = change {
            let archive = install.join(&change.archive);
            self.walk_to(&archive, vec![change.tree_path], Arrival::Open);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_cli::Gta6ModChange;

    fn change(package: Option<&str>) -> Gta6ModChange {
        Gta6ModChange {
            archive: "a.rpf".into(),
            row: vec!["x.bin".into()],
            hashes: vec![1],
            tree_path: "x.bin".into(),
            kind: String::new(),
            differ: Some((1, 2)),
            package: package.map(str::to_owned),
            what: None,
        }
    }

    #[test]
    fn the_rows_are_grouped_by_package_in_the_installed_order_and_the_unnamed_last() {
        let changes = Gta6ModChanges {
            order: vec!["one".into(), "two".into(), "three".into()],
            archives: vec!["a.rpf".into()],
            rows: vec![
                change(Some("two")),
                change(None),
                change(Some("one")),
                change(Some("two")),
                change(Some("gone")),
            ],
            refused: Vec::new(),
        };
        let groups = by_package(&changes);
        assert_eq!(
            groups,
            [
                (Some("one"), vec![2]),
                (Some("two"), vec![0, 3]),
                (None, vec![1, 4]),
            ]
        );
        assert!(by_package(&Gta6ModChanges::default()).is_empty());
    }
}

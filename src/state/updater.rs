//! The editor's updater: a check at most once a day on a worker, the notice of a newer release, and its
//! install as a job, all through `or_update`, which `openrage-cli update` runs too.
//!
//! ⚠ Nothing is downloaded until the person presses Update now, and a test build or a self-check
//! never reaches the network.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use or_job::{Cancel, Progress};
use or_update::{self as update, Manual, Release, UpdateError};

use super::jobs::{JobKind, Outcome, RunningJob, Then};
use super::{AfterClose, AppState};

const DAY_SECS: u64 = 24 * 60 * 60;

/// The update settings, kept in the prefs.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct UpdatePrefs {
    /// Look for a newer release once a day; on by default, as other editors do (a choice the owner can reverse).
    pub check: bool,
    pub include_prereleases: bool,
    /// When the last check started, in seconds since the epoch.
    pub last_checked: Option<u64>,
}

impl Default for UpdatePrefs {
    fn default() -> Self {
        Self {
            check: true,
            include_prereleases: false,
            last_checked: None,
        }
    }
}

/// Whether a check that last started at `last` is due at `now`, both in seconds since the epoch; a clock set back waits.
pub fn due(last: Option<u64>, now: u64) -> bool {
    last.is_none_or(|last| now.saturating_sub(last) >= DAY_SECS)
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Where downloads and the list of old files live.
fn updates_dir() -> Option<PathBuf> {
    super::prefs::config_root().map(|root| root.join("updates"))
}

/// The folder this executable's package unpacks over, or why it is updated by hand.
fn install_root() -> Result<(PathBuf, PathBuf), Manual> {
    let exe = std::env::current_exe().map_err(|_| Manual::Layout)?;
    let root = update::install_root(&exe, std::env::consts::OS)?;
    Ok((exe, root))
}

/// Why `release` cannot be installed in place here, if it cannot.
fn manual_for(release: &Release) -> Option<Manual> {
    if let Err(manual) = install_root() {
        return Some(manual);
    }
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    update::package_for(&release.assets, os, arch)
        .is_none()
        .then_some(Manual::NoPackage)
}

/// What the notice says when an install is updated by hand.
pub fn manual_words(manual: Manual) -> &'static str {
    match manual {
        Manual::MacOs => {
            tr!("On macOS, download the .dmg from the release page and replace the app.")
        }
        Manual::SystemPackage => tr!(
            "This install belongs to a system package: update it with your package manager or \
             the release's .deb."
        ),
        Manual::DevBuild => tr!("This is a build from source: pull and build again to update."),
        Manual::Layout => tr!(
            "This executable is not where a release package puts it: download the update from \
             the release page."
        ),
        Manual::NotWritable => {
            tr!("The install folder cannot be written: download the update from the release page.")
        }
        Manual::NoPackage => tr!(
            "The release has no package this updater installs for this system: download it \
             from the release page."
        ),
    }
}

struct Installing {
    cancel: Cancel,
    progress: Progress,
    receiver: Receiver<Result<(), UpdateError>>,
    version: String,
    /// The executable as it was started, which the new one replaces at the same path.
    exe: PathBuf,
}

/// The check, the release it found and the install of it.
#[derive(Default)]
pub struct Updater {
    checking: Option<Receiver<Result<Option<Release>, UpdateError>>>,
    /// A release newer than this build, once a check found one.
    pub found: Option<Release>,
    /// Why [`Self::found`] is installed by hand, from its page.
    pub manual: Option<Manual>,
    /// Later was pressed on the notice.
    pub dismissed: bool,
    installing: Option<Installing>,
    /// The version installed over this build and its executable, until a restart.
    pub installed: Option<(String, PathBuf)>,
    /// What the last check said, for Settings.
    pub said: Option<String>,
    swept: bool,
}

impl Updater {
    pub fn is_checking(&self) -> bool {
        self.checking.is_some()
    }

    pub fn is_installing(&self) -> bool {
        self.installing.is_some()
    }

    /// The install running, as the job list draws it.
    pub fn job(&self) -> Option<RunningJob> {
        let running = self.installing.as_ref()?;
        let snap = running.progress.snapshot();
        Some(RunningJob {
            kind: JobKind::Update,
            doing: tr!("Updating OpenRage to {version}", version = running.version),
            fraction: (snap.total > 0).then(|| snap.fraction()),
            detail: tr!(
                "{size} of {size_2} downloaded",
                size = or_job::human_bytes(snap.attempted),
                size_2 = or_job::human_bytes(snap.total)
            ),
            stopping: running.cancel.is_set(),
        })
    }

    /// ⚠ Stops before anything is replaced; once files are being replaced, it finishes.
    pub fn stop(&self) {
        if let Some(running) = &self.installing {
            running.cancel.set();
        }
    }

    /// Run `work` as the install of `version` over `exe`.
    fn start_job(
        &mut self,
        version: String,
        exe: PathBuf,
        work: impl FnOnce(Cancel, Progress) -> Result<(), UpdateError> + Send + 'static,
    ) {
        let (cancel, progress) = (Cancel::new(), Progress::new());
        let (tx, receiver) = channel();
        let (worker_cancel, worker_progress) = (cancel.clone(), progress.clone());
        std::thread::spawn(move || {
            let _ = tx.send(work(worker_cancel, worker_progress));
        });
        self.installing = Some(Installing {
            cancel,
            progress,
            receiver,
            version,
            exe,
        });
    }
}

impl AppState {
    /// The per-frame tick: the old files of the last update removed once, a due check started, and the check and the install read.
    pub fn poll_updates(&mut self) {
        if !std::mem::replace(&mut self.updater.swept, true) && !crate::platform::standing_in() {
            if let Some(dir) = updates_dir() {
                update::sweep_leftovers(&dir);
            }
        }
        if self.prefs.updates.check
            && !self.updater.is_checking()
            && due(self.prefs.updates.last_checked, now_secs())
        {
            self.check_for_updates();
        }
        self.poll_update_check();
        self.poll_update_install();
    }

    /// Ask GitHub for the newest release on a worker, whatever the day's check did.
    pub fn check_for_updates(&mut self) {
        if self.updater.is_checking() || crate::platform::standing_in() {
            return;
        }
        self.prefs.updates.last_checked = Some(now_secs());
        super::save_prefs(&self.prefs);
        let include_pre = self.prefs.updates.include_prereleases;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(update::newest_release(include_pre));
        });
        self.updater.checking = Some(rx);
        self.updater.said = None;
    }

    fn poll_update_check(&mut self) {
        let answer = match self.updater.checking.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Err(TryRecvError::Disconnected)) => None,
            Some(Ok(answer)) => Some(answer),
        };
        self.updater.checking = None;
        match answer {
            Some(Ok(Some(release))) if update::is_newer(&release.version, update::CURRENT) => {
                tracing::info!(version = %release.version, "a newer release is published");
                self.updater.said = Some(tr!(
                    "OpenRage {version} is available",
                    version = release.version
                ));
                self.updater.manual = manual_for(&release);
                self.updater.dismissed = false;
                self.updater.found = Some(release);
            }
            Some(Ok(_)) => {
                self.updater.said = Some(tr!("OpenRage is up to date").to_owned());
            }
            Some(Err(e)) => {
                // ⚠ Quietly: no network is the usual cause, and it is no fault of the person's.
                tracing::warn!(error = %e, "the update check failed");
                self.updater.said = Some(tr!("The check failed: {why}", why = e));
            }
            None => tracing::warn!("the update check's worker ended with no answer"),
        }
    }

    /// Download, check and install the release the notice names, as a job.
    pub fn start_update_install(&mut self) {
        let Some(release) = self.updater.found.clone() else {
            return;
        };
        if self.updater.is_installing() || crate::platform::standing_in() {
            return;
        }
        let (exe, root) = match install_root() {
            Ok(found) => found,
            Err(manual) => {
                self.updater.manual = Some(manual);
                return;
            }
        };
        let Some(dir) = updates_dir() else {
            self.show_error_toast(tr!(
                "There is no settings folder to download the update into"
            ));
            return;
        };
        let version = release.version.to_string();
        self.updater
            .start_job(version, exe, move |cancel, progress| {
                update::install(&release, &root, &dir, &cancel, &progress)
            });
    }

    fn poll_update_install(&mut self) {
        let ended = match self
            .updater
            .installing
            .as_ref()
            .map(|i| i.receiver.try_recv())
        {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Err(TryRecvError::Disconnected)) => Err(UpdateError::Io(std::io::Error::other(
                "the update's worker ended with no answer",
            ))),
            Some(Ok(ended)) => ended,
        };
        let Some(installing) = self.updater.installing.take() else {
            return;
        };
        match ended {
            Ok(()) => {
                let said = tr!(
                    "OpenRage {version} is installed; restart to use it",
                    version = installing.version
                );
                self.jobs
                    .record(JobKind::Update, Outcome::Done(Then::Nothing), said);
                self.updater.found = None;
                self.updater.installed = Some((installing.version, installing.exe));
            }
            Err(UpdateError::Stopped) => self.jobs.record(
                JobKind::Update,
                Outcome::Stopped(Then::Nothing),
                tr!("Stopped before anything was replaced"),
            ),
            Err(e) => {
                tracing::warn!(error = %e, "the update failed");
                let said = tr!("The update failed: {why}", why = e);
                self.jobs
                    .record(JobKind::Update, Outcome::Failed, said.clone());
                self.show_error_toast(said);
            }
        }
    }

    /// Start the installed version and exit, once nothing unsaved would be lost.
    pub fn restart_into_update(&mut self) {
        let Some((_, exe)) = self.updater.installed.clone() else {
            return;
        };
        if !self.unsaved_documents(&self.every_document()).is_empty()
            || self.loses_project(&AfterClose::Exit)
        {
            self.show_warning_toast(tr!(
                "Save or close your unsaved work, then press Restart now"
            ));
            return;
        }
        if crate::platform::standing_in() {
            tracing::info!(
                "the restart's stand-in was asked to start {}",
                exe.display()
            );
            return;
        }
        match std::process::Command::new(&exe).spawn() {
            Ok(_) => self.request_exit(),
            Err(e) => {
                tracing::warn!(exe = %exe.display(), error = %e, "the new version did not start");
                self.show_error_toast(tr!("The new version did not start: {why}", why = e));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn a_check_is_due_once_a_day() {
        assert!(due(None, 1_000), "never checked");
        assert!(!due(Some(1_000), 1_000 + DAY_SECS - 1));
        assert!(due(Some(1_000), 1_000 + DAY_SECS));
        assert!(!due(Some(5_000), 1_000), "a clock set back waits");
    }

    #[test]
    fn a_test_build_never_checks_on_its_own() {
        let mut state = AppState::default();
        state.prefs.updates = UpdatePrefs::default();
        state.poll_updates();
        assert!(
            !state.updater.is_checking(),
            "a test reached for the network"
        );
        assert_eq!(state.prefs.updates.last_checked, None);
    }

    #[test]
    fn an_update_install_is_a_job_the_list_shows_and_stops() {
        let mut state = AppState::default();
        state
            .updater
            .start_job("9.9.9".into(), PathBuf::from("openrage"), |cancel, _| {
                let until = Instant::now() + Duration::from_secs(5);
                while !cancel.is_set() && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(UpdateError::Stopped)
            });
        let listed = state.running_jobs();
        let shown = listed.iter().find(|j| j.kind == JobKind::Update);
        assert!(shown.is_some_and(|j| !j.stopping), "{listed:?}");
        state.cancel_job(JobKind::Update);
        let until = Instant::now() + Duration::from_secs(5);
        while state.updater.is_installing() && Instant::now() < until {
            state.poll_updates();
            std::thread::sleep(Duration::from_millis(2));
        }
        let ended = state.jobs.ended().first().expect("the install ended");
        assert_eq!(ended.kind, JobKind::Update);
        assert_eq!(ended.outcome, Outcome::Stopped(Then::Nothing));
        assert!(state.updater.installed.is_none());
    }
}

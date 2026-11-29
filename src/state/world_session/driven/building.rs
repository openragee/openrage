//! One build a kept index file: a session's thread holds the file while it takes its world's index into it, and a second
//! session of the same file waits for the first to end.
//!
//! ⚠ A wait ends when the holder lets go or when the waiter's own cancel is set, whichever is first; the holder is not joined.

use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use or_job::Cancel;

/// The kept files a thread of the process is taking an index into.
static HELD: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static LET_GO: Condvar = Condvar::new();
/// How long a waiter sleeps before it looks at its cancel again.
const LOOK: Duration = Duration::from_millis(50);

/// A kept file held while an index is taken into it, and let go when dropped.
pub(super) struct Building(PathBuf);

impl Building {
    /// Hold `file` once no other thread does; `None` where `cancel` was set first.
    pub(super) fn of(file: &Path, cancel: &Cancel) -> Option<Self> {
        let mut held = HELD.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            if cancel.is_set() {
                return None;
            }
            if !held.iter().any(|other| other == file) {
                held.push(file.to_owned());
                return Some(Self(file.to_owned()));
            }
            held = match LET_GO.wait_timeout(held, LOOK) {
                Ok((held, _)) => held,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
    }
}

impl Drop for Building {
    fn drop(&mut self) {
        let mut held = HELD.lock().unwrap_or_else(|p| p.into_inner());
        held.retain(|other| *other != self.0);
        LET_GO.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_second_build_of_a_kept_file_waits_for_the_first_and_a_cancelled_one_never_holds_it() {
        let folder = tempfile::tempdir().expect("a scratch folder");
        let file = folder.path().join("world.index");
        let first = Building::of(&file, &Cancel::new()).expect("nothing holds it");
        // Another file is held beside it at once.
        let other = folder.path().join("other.index");
        assert!(Building::of(&other, &Cancel::new()).is_some());

        // A cancelled waiter gives up without the file.
        let cancelled = Cancel::new();
        cancelled.set();
        assert!(Building::of(&file, &cancelled).is_none());

        let held_alone = Arc::new(AtomicBool::new(true));
        let waiter = {
            let (file, held_alone) = (file.clone(), Arc::clone(&held_alone));
            std::thread::spawn(move || {
                let second = Building::of(&file, &Cancel::new());
                // What the first holder saw when it let go: the second held nothing before then.
                (second.is_some(), held_alone.load(Ordering::SeqCst))
            })
        };
        std::thread::sleep(LOOK * 4);
        assert!(!waiter.is_finished(), "the second build did not wait");
        held_alone.store(false, Ordering::SeqCst);
        drop(first);
        let (held, while_the_first_did) = waiter.join().expect("the waiter ends");
        assert!(held && !while_the_first_did);
    }
}

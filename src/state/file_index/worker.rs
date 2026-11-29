//! Go to File's search on a thread of its own, so typing never waits for it: the box sends each
//! question with a generation, the thread answers only the newest it holds, and a frame draws the
//! last answer to the newest question with a mark while a newer one is worked.
//!
//! ⚠ A search reads the roots' listings by their reference count, never a copy. A row costs its
//! path's bytes and 40 bytes beside them, so a million rows hold 40 MB beside their paths, at most
//! twice that while a first walk grows its vectors, and the search adds none of it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::search::{search_in, Search};
use super::{FileIndex, Listing, Offer, Scope};

/// How often the files listed are found again while only the index grows: finding them reads
/// every file of a whole install.
const REFIND: Duration = Duration::from_millis(250);

/// One question: the words, where to look, and the listings to look through.
struct Ask {
    generation: u64,
    text: String,
    scope: Scope,
    install: Option<PathBuf>,
    recent: Vec<Offer>,
    limit: usize,
    roots: Vec<(PathBuf, Arc<Listing>)>,
}

impl Ask {
    fn run(&self) -> Search {
        let install = self.install.as_deref();
        let (roots, recent) = (&self.roots, &self.recent);
        search_in(roots, &self.text, self.scope, install, recent, self.limit)
    }
}

struct Answer {
    generation: u64,
    search: Search,
}

struct Worker {
    asks: Sender<Ask>,
    answers: Receiver<Answer>,
    /// The generation of the newest question sent, which the thread answers alone.
    newest: Arc<AtomicU64>,
}

impl Worker {
    fn spawn(answer: impl Fn(&Ask) -> Search + Send + 'static) -> Self {
        let (asks, asked) = channel::<Ask>();
        let (answered, answers) = channel();
        let newest = Arc::new(AtomicU64::new(0));
        let latest = Arc::clone(&newest);
        std::thread::spawn(move || {
            while let Ok(mut ask) = asked.recv() {
                // The questions waiting behind it are older than the last: they go unanswered.
                while let Ok(newer) = asked.try_recv() {
                    ask = newer;
                }
                let search = answer(&ask);
                if ask.generation != latest.load(Ordering::Acquire) {
                    continue;
                }
                let generation = ask.generation;
                drop(ask);
                if answered.send(Answer { generation, search }).is_err() {
                    break;
                }
            }
        });
        Self {
            asks,
            answers,
            newest,
        }
    }
}

// Each list keeps its own question: two lists of other words drawn in one frame would otherwise
// each send a question that drops the other's, and neither would ever be answered.
/// Which list of files asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seeker {
    Palette = 0,
    Files = 1,
}

/// What a list of files is found for; a change to any of it asks again.
#[derive(Debug, Clone, PartialEq)]
struct Asked {
    query: String,
    scope: Scope,
    files: usize,
    generations: u64,
}

/// The questions the frames asked and the answer they draw.
#[derive(Default)]
pub(super) struct Searcher {
    worker: Option<Worker>,
    /// The newest question sent, and when.
    asked: Option<(Asked, Instant)>,
    /// The generation of the newest question.
    sent: u64,
    /// The answer a frame draws, and the generation it answers.
    shown: (u64, Search),
}

impl Searcher {
    #[cfg(test)]
    fn answering(answer: impl Fn(&Ask) -> Search + Send + 'static) -> Self {
        Self {
            worker: Some(Worker::spawn(answer)),
            ..Self::default()
        }
    }

    /// Whether a newer answer than the one shown is being worked.
    fn working(&self) -> bool {
        self.shown.0 != self.sent
    }

    /// Show `search` as the answer to the newest question, which no answer still worked replaces.
    fn settle(&mut self, search: Search) {
        self.asked = None;
        self.sent += 1;
        self.shown = (self.sent, search);
    }

    fn ask(&mut self, mut ask: Ask) {
        self.sent += 1;
        ask.generation = self.sent;
        let worker = self.worker.get_or_insert_with(|| Worker::spawn(Ask::run));
        worker.newest.store(self.sent, Ordering::Release);
        if worker.asks.send(ask).is_err() {
            tracing::warn!("the search of Go to File stopped; it starts again");
            self.worker = None;
            self.asked = None;
        }
    }

    /// Take what the worker answered.
    fn take(&mut self) {
        let Some(worker) = &self.worker else {
            return;
        };
        let mut answers = Vec::new();
        let stopped = loop {
            match worker.answers.try_recv() {
                Ok(answer) => answers.push(answer),
                Err(TryRecvError::Empty) => break false,
                Err(TryRecvError::Disconnected) => break true,
            }
        };
        for answer in answers {
            self.take_answer(answer);
        }
        if stopped {
            tracing::warn!("the search of Go to File stopped; it starts again");
            self.worker = None;
            self.asked = None;
        }
    }

    fn take_answer(&mut self, answer: Answer) {
        // ⚠ An answer to an older question than the newest is not shown: it answers what is no longer typed.
        if answer.generation == self.sent {
            self.shown = (answer.generation, answer.search);
        }
    }

    /// Wait for answers until the newest question's; how many came.
    #[cfg(test)]
    fn wait(&mut self) -> usize {
        let mut came = 0;
        while self.working() {
            let Some(answer) = self.worker.as_ref().and_then(|w| w.answers.recv().ok()) else {
                break;
            };
            came += 1;
            self.take_answer(answer);
        }
        came
    }
}

impl FileIndex {
    /// The files `text` names as a frame draws them, and whether a newer answer is being worked.
    pub fn find(
        &mut self,
        seeker: Seeker,
        text: &str,
        scope: Scope,
        install: Option<&Path>,
        recent: &[Offer],
        limit: usize,
    ) -> (Search, bool) {
        let at = seeker as usize;
        self.searchers[at].take();
        if text.trim().is_empty() {
            // The files opened lately, which reads no listing.
            let listed = search_in(&[], text, scope, install, recent, limit);
            self.searchers[at].settle(listed);
            return (self.searchers[at].shown.1.clone(), false);
        }
        let asked = Asked {
            query: text.to_string(),
            scope,
            files: self.files(),
            generations: self.generations(),
        };
        let (due, waiting) = match &self.searchers[at].asked {
            None => (true, false),
            Some((before, _)) if *before == asked => (false, false),
            Some((before, at)) => {
                let same = before.query == asked.query && before.scope == asked.scope;
                let due = !same || at.elapsed() >= REFIND;
                (due, !due)
            }
        };
        if due {
            let ask = Ask {
                generation: 0,
                text: text.to_string(),
                scope,
                install: install.map(Path::to_path_buf),
                recent: recent.to_vec(),
                limit,
                roots: self.snapshot(),
            };
            self.searchers[at].asked = Some((asked, Instant::now()));
            self.searchers[at].ask(ask);
        }
        let shown = self.searchers[at].shown.1.clone();
        (shown, waiting || self.searchers[at].working())
    }

    /// Find again on the next frame in every list, showing nothing until it is answered.
    pub fn forget_search(&mut self) {
        for searcher in &mut self.searchers {
            searcher.settle(Search::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Facts, Message, Root, Walk};
    use super::*;

    fn index() -> FileIndex {
        let mut root = Root::new(PathBuf::from("install"), None, false, None, None, false);
        root.listing = Arc::new(Listing {
            files: ["adder.yft", "ladder.ydr"].map(Box::from).to_vec(),
            ..Listing::default()
        });
        FileIndex {
            roots: vec![root],
            ..FileIndex::default()
        }
    }

    fn find(index: &mut FileIndex, text: &str) -> (Search, bool) {
        index.find(Seeker::Palette, text, Scope::All, None, &[], 50)
    }

    fn paths(search: &Search) -> Vec<&str> {
        search.offers.iter().map(|o| o.path.as_str()).collect()
    }

    #[test]
    fn an_answer_to_a_question_older_than_the_newest_is_not_shown() {
        let mut searcher = Searcher {
            sent: 2,
            ..Searcher::default()
        };
        let older = Search {
            total: 1,
            ..Search::default()
        };
        searcher.take_answer(Answer {
            generation: 1,
            search: older,
        });
        assert_eq!(searcher.shown.1, Search::default());
        assert!(searcher.working(), "the newest is still being worked");
        let newest = Search {
            total: 2,
            ..Search::default()
        };
        searcher.take_answer(Answer {
            generation: 2,
            search: newest.clone(),
        });
        assert_eq!(searcher.shown.1, newest);
        assert!(!searcher.working());
    }

    /// The worker is held on a channel rather than timed: a frame that waited for it would never
    /// return, so each frame below returning while it is held is a frame that took no longer.
    #[test]
    fn a_frame_drawn_while_the_search_is_held_does_not_wait_and_the_newest_is_answered() {
        let (release, held) = channel::<()>();
        let (started, starts) = channel::<String>();
        let mut index = index();
        index.searchers[0] = Searcher::answering(move |ask| {
            let _ = started.send(ask.text.clone());
            let _ = held.recv();
            ask.run()
        });
        let (shown, working) = find(&mut index, "adder");
        assert!(working && shown.offers.is_empty());
        assert_eq!(starts.recv().expect("the worker took it"), "adder");
        for text in ["ladd", "ladder"] {
            let (shown, working) = find(&mut index, text);
            assert!(working, "{text}: no mark while the worker is held");
            assert!(shown.offers.is_empty(), "{text}: shown too soon");
        }
        release.send(()).expect("the worker is there");
        assert_eq!(
            starts.recv().expect("the worker took the newest"),
            "ladder",
            "the question between was not dropped"
        );
        release.send(()).expect("the worker is there");
        assert_eq!(
            index.searchers[0].wait(),
            1,
            "an older question was answered"
        );
        let (shown, working) = find(&mut index, "ladder");
        assert!(!working);
        assert_eq!(paths(&shown), ["ladder.ydr"]);
    }

    #[test]
    fn two_lists_of_other_words_drawn_in_turn_are_both_answered() {
        let mut index = index();
        for _ in 0..3 {
            index.find(Seeker::Palette, "ladder", Scope::All, None, &[], 50);
            index.find(Seeker::Files, "adder", Scope::All, None, &[], 50);
        }
        index.searchers[0].wait();
        index.searchers[1].wait();
        let (palette, _) = index.find(Seeker::Palette, "ladder", Scope::All, None, &[], 50);
        let (files, _) = index.find(Seeker::Files, "adder", Scope::All, None, &[], 50);
        assert_eq!(paths(&palette), ["ladder.ydr"]);
        assert!(paths(&files).contains(&"adder.yft"), "{files:?}");
    }

    #[test]
    fn an_empty_question_lists_the_recent_files_at_once() {
        let mut index = index();
        let recent = [Offer {
            root: PathBuf::from("install"),
            path: "adder.yft".into(),
        }];
        let (shown, working) = index.find(Seeker::Palette, " ", Scope::All, None, &recent, 50);
        assert!(!working);
        assert_eq!(paths(&shown), ["adder.yft"]);
    }

    #[test]
    fn a_first_walk_adds_to_a_listing_a_search_reads_without_copying_it() {
        assert_eq!(
            std::mem::size_of::<Box<str>>() + std::mem::size_of::<Facts>(),
            40,
            "the bytes a row costs beside its path, as the module says"
        );
        let mut root = Root::new(PathBuf::from("install"), None, false, None, None, false);
        let (tx, rx) = channel();
        root.walk = Some(Walk {
            rx,
            cancel: Arc::default(),
        });
        let read = Arc::clone(&root.listing);
        let found = Message::Found(vec![Box::from("a.ydr")], vec![Facts::UNKNOWN]);
        tx.send(found).expect("sent");
        assert_eq!(root.drain(), None);
        assert!(
            Arc::ptr_eq(&read, &root.listing),
            "the listing a search reads was copied"
        );
        drop(read);
        assert_eq!(root.drain(), None);
        assert_eq!(root.listing.files, [Box::<str>::from("a.ydr")]);
        assert_eq!(root.listing.facts, [Facts::UNKNOWN]);
    }
}

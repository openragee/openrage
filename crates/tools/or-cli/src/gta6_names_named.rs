//! The named rules of `hashes mine`: each a way to make candidates from what the tables' named
//! rows and the bodies read state, hashed against the unresolved entries, bounded in candidates and
//! in time, and reported with its candidates, the names it found and its seconds. `--rule <name>`
//! runs one alone.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use or_io::container::rpf::{Gta6Mount, GtaViKeys};
use or_io::gta6::audio_data::{stamped, AudioData};
use or_io::gta6::audio_links::{layout, ItemLayout, SlotValue};
use or_io::gta6::dialogue::pairs;
use or_io::gta6::hash::{name_hash64, NameHasher};
use or_job::Cancel;

use super::joaat::{backward, forward, meet, unfinal};
use super::{read_body, stem_of, walk_archive, Bounds, Miner, Source};

/// The candidates one rule hashes at most.
// ponytail: one ceiling for every rule; the report says when a rule stopped at it.
const RULE_CAP: u64 = 1 << 30;
/// The time one rule runs at most.
const RULE_TIME: Duration = Duration::from_secs(600);
/// The candidates one set of the prop-set rule hashes at most, so one set does not starve the rest.
const SET_CAP: u64 = 1 << 26;
/// The leaves of a table read to tell whether it states dialogue or audio game data.
// ponytail: a table that holds a few such bodies among many others can be missed; read it with
// `--archive` and the string walk.
const SAMPLE: usize = 8;
/// The audio container a speech line's takes are stored in.
const AUDIO_EXT: &str = ".awc";
/// A dialogue key's two letters, `_` and four-character line code after its group's root, and the
/// `_` and code alone, as `dialogue::pairs` reads a key.
const KEY_TAIL: usize = 7;
const LINE_CODE: usize = 5;
/// The longest ending a named conversation body's name adds to its keys' root.
const MAX_ENDING: usize = 24;
/// How far past the largest number its named siblings show a slot of the numbering rule runs.
const SLACK: u64 = 3;
/// The candidates one shape of the numbering rule makes at most; a shape past it is not tried.
const SHAPE_CAP: u64 = 20_000;
/// The commonest first tokens of the labels the kit rule tries as heads.
const LABEL_HEADS: usize = 150;
/// The kit rows a directory needs before the kit rules learn from it.
const KIT_ROWS: usize = 2;
/// The smallest number a kit's tail runs to.
const KIT_NUMBERS: u32 = 9;
/// The characters a kit's middle has, hashed ahead from its head and undone behind from its tail.
const KIT_MIDDLE: (usize, usize) = (3, 2);
/// The forward states one meet in the middle holds at most.
const MEET_CAP: usize = 1 << 24;
/// How far past the numbers the named cells show the cell rule runs.
const CELL_SLACK: u32 = 64;
/// The most numbers the cell rule runs through, which each target crosses with themselves.
const CELL_SPAN: u32 = 4096;
/// The commonest tokens the label-word and prop-set rules try.
const WORDS: usize = 3000;
/// The models one prop set tries at most.
const MODELS: usize = 4096;
/// The numberings the label-word rule puts after a word.
const LABEL_NUMBERS: [&str; 11] = [
    "", "_01", "_02", "_03", "_1", "_2", "_3", "01", "02", "1", "2",
];
/// The numbers the prop-set rule puts after a word.
const WORD_NUMBERS: [&str; 5] = ["01", "02", "03", "1", "2"];

/// What the bodies read state that the rules make names of, case-folded.
#[derive(Default)]
pub(super) struct Said {
    /// The dialogue keys and line labels the conversation bodies state.
    keys: BTreeSet<String>,
    labels: BTreeSet<String>,
    /// The endings a named conversation body's name adds to the root of its keys.
    list_endings: BTreeSet<String>,
    /// The texts the items of audio game data state.
    audio: BTreeSet<String>,
    /// The bodies read, and the tables read whole.
    bodies: u64,
    tables: usize,
}

impl Said {
    /// Takes what `body`, the body of the row named `name` where it has one, states; whether it
    /// states dialogue or is audio game data.
    pub(super) fn body(&mut self, body: &[u8], name: Option<&str>) -> bool {
        let found = pairs(body);
        let last = name.map(|name| split_last(name).1.to_ascii_lowercase());
        for &(key, label) in &found {
            let key = key.to_ascii_lowercase();
            let root = &key[..key.len().saturating_sub(KEY_TAIL)];
            let end = (last.as_deref())
                .and_then(|last| last.strip_prefix(root))
                .filter(|end| !root.is_empty() && !end.is_empty() && end.len() <= MAX_ENDING);
            if let Some(end) = end {
                self.list_endings.insert(end.to_string());
            }
            self.keys.insert(key);
            self.labels.insert(label.to_ascii_lowercase());
        }
        let audio = stamped(body);
        if audio {
            self.audio_texts(body);
        }
        !found.is_empty() || audio
    }

    /// The texts the laid-out items of the audio game data `body` state.
    fn audio_texts(&mut self, body: &[u8]) {
        let Ok(data) = AudioData::read(body) else {
            return;
        };
        for item in data.items() {
            let Some(ItemLayout::Table(table)) = layout(&data, &item) else {
                continue;
            };
            for value in table.values {
                if let SlotValue::Text(text) = value.value {
                    if text.len() >= 3 && text.bytes().all(name_byte) {
                        self.audio.insert(text.to_ascii_lowercase());
                    }
                }
            }
        }
    }

    /// The report's line of what was read.
    pub(super) fn line(&self) -> String {
        format!(
            "  said          {} bodies read, {} tables read whole: {} dialogue keys, {} line \
             labels, {} list endings, {} audio texts",
            self.bodies,
            self.tables,
            self.keys.len(),
            self.labels.len(),
            self.list_endings.len(),
            self.audio.len()
        )
    }
}

fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_-./@".contains(&b)
}

/// `name`'s directory, up to and with its last `/`, and its last component.
fn split_last(name: &str) -> (&str, &str) {
    name.split_at(name.rfind('/').map_or(0, |cut| cut + 1))
}

/// Reads the leaf `at` of `mount` into `miner.said`; whether it states dialogue or audio game
/// data, and `None` once `bounds` stops the walk.
fn read_leaf(
    miner: &mut Miner,
    file: &mut File,
    mount: &Gta6Mount,
    at: usize,
    keys: &GtaViKeys,
    (bounds, since): (&Bounds<'_>, u64),
) -> Option<bool> {
    if bounds.stops(miner.said.bodies, since) {
        return None;
    }
    let entry = &mount.archive.entries[at];
    let Some(body) = read_body(file, mount, entry, keys, &bounds.holding) else {
        return Some(false);
    };
    miner.said.bodies += 1;
    let name = miner.name64(entry.name64).map(str::to_ascii_lowercase);
    Some(miner.said.body(body.as_ref(), name.as_deref()))
}

/// Reads into `miner.said`, of every table of `archives`, [`SAMPLE`] leaves spread over it, and
/// every leaf of a table where one of them states dialogue or audio game data, within `bounds`;
/// how many tables were refused.
pub(super) fn read_said(
    miner: &mut Miner,
    archives: &[PathBuf],
    keys: &GtaViKeys,
    bounds: &Bounds<'_>,
) -> usize {
    let mut refused = 0;
    for (i, path) in archives.iter().enumerate() {
        if !bounds.reads(i) {
            continue;
        }
        let since = miner.said.bodies;
        walk_archive(path, keys, &mut refused, &mut |file, mount, leaves, _| {
            let step = (leaves.len() / SAMPLE).max(1);
            let sampled: Vec<usize> = leaves.iter().copied().step_by(step).take(SAMPLE).collect();
            let mut states = false;
            for &at in &sampled {
                match read_leaf(miner, file, mount, at, keys, (bounds, since)) {
                    Some(said) => states |= said,
                    None => return,
                }
            }
            if !states {
                return;
            }
            miner.said.tables += 1;
            for &at in leaves.iter().filter(|at| !sampled.contains(at)) {
                if read_leaf(miner, file, mount, at, keys, (bounds, since)).is_none() {
                    return;
                }
            }
        });
    }
    refused
}

/// What one rule spent: the candidates it hashed, when it began, the ceiling that stopped it, and
/// a smaller ceiling that cut a part of it short.
pub(super) struct Tries {
    candidates: u64,
    began: Instant,
    stopped: Option<&'static str>,
    cut: Option<&'static str>,
    cancel: Cancel,
}

impl Tries {
    fn new(cancel: &Cancel) -> Self {
        Self {
            candidates: 0,
            began: Instant::now(),
            stopped: None,
            cut: None,
            cancel: cancel.clone(),
        }
    }

    /// Whether the rule may go on: neither of its ceilings is reached, and no Ctrl-C came.
    fn alive(&mut self) -> bool {
        if self.stopped.is_none() && self.cancel.is_set() {
            self.stopped = Some("Ctrl-C");
        }
        if self.stopped.is_none() && self.candidates >= RULE_CAP {
            self.stopped = Some("its candidate ceiling");
        }
        if self.stopped.is_none() && self.began.elapsed() > RULE_TIME {
            self.stopped = Some("its time ceiling");
        }
        self.stopped.is_none()
    }

    /// Counts a candidate; whether it may be hashed.
    fn more(&mut self) -> bool {
        // The clock is read once in 65 536 candidates, and the candidate ceiling is a multiple.
        if self.stopped.is_some() || (self.candidates.is_multiple_of(1 << 16) && !self.alive()) {
            return false;
        }
        self.candidates += 1;
        true
    }

    /// The report's tail: the ceiling that stopped the rule, or the one that cut a part short.
    fn note(&self) -> String {
        match (self.stopped, self.cut) {
            (Some(why), _) => format!("; stopped at {why}"),
            (None, Some(why)) => format!("; part cut short by {why}"),
            (None, None) => String::new(),
        }
    }
}

/// A rule `hashes mine` runs, and `--rule` runs alone by its name.
pub(super) struct Rule {
    pub(super) name: &'static str,
    /// Whether the rule makes its candidates from what the bodies state.
    pub(super) reads: bool,
    run: fn(&mut Miner, &mut Tries),
}

/// Every named rule, in the order a whole run runs them.
pub(super) const RULES: &[Rule] = &[
    Rule {
        name: "speech",
        reads: true,
        run: Miner::speech_rule,
    },
    Rule {
        name: "lists",
        reads: true,
        run: Miner::lists_rule,
    },
    Rule {
        name: "text-tables",
        reads: true,
        run: Miner::text_tables_rule,
    },
    Rule {
        name: "label-words",
        reads: true,
        run: Miner::label_words_rule,
    },
    Rule {
        name: "kits",
        reads: true,
        run: Miner::kits_rule,
    },
    Rule {
        name: "kits-joaat",
        reads: false,
        run: Miner::kits_joaat_rule,
    },
    Rule {
        name: "numbering",
        reads: false,
        run: Miner::numbering_rule,
    },
    Rule {
        name: "swap",
        reads: false,
        run: Miner::swap_rule,
    },
    Rule {
        name: "swap2",
        reads: false,
        run: Miner::swap2_rule,
    },
    Rule {
        name: "cells",
        reads: false,
        run: Miner::cells_rule,
    },
    Rule {
        name: "prop-sets",
        reads: false,
        run: Miner::prop_sets_rule,
    },
    Rule {
        name: "audio-texts",
        reads: true,
        run: Miner::audio_texts_rule,
    },
];

/// The rule named `name`.
pub(super) fn rule(name: &str) -> Option<&'static Rule> {
    RULES.iter().find(|rule| rule.name == name)
}

/// `text` without its trailing number runs: `_` and digits, again, then digits.
fn uncounted(text: &str) -> &str {
    let mut t = text;
    loop {
        let bare = t.trim_end_matches(|c: char| c.is_ascii_digit());
        match bare.strip_suffix('_') {
            Some(cut) if bare.len() < t.len() => t = cut,
            _ => break,
        }
    }
    t.trim_end_matches(|c: char| c.is_ascii_digit())
}

/// `text`, then each `_` prefix of it past its first three characters, the longest first.
fn prefixes(text: &str, each: &mut impl FnMut(&str)) {
    each(text);
    let mut rest = text;
    while let Some(cut) = rest.rfind('_').filter(|&cut| cut > 2) {
        rest = &rest[..cut];
        each(rest);
    }
}

/// Whether `word` is a lower-case letter and then lower-case letters or digits.
fn is_word(word: &str) -> bool {
    let mut bytes = word.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// The `limit` commonest of `counts`, the commonest first, then alphabetically.
fn commonest(counts: HashMap<String, u64>, limit: usize) -> Vec<String> {
    let mut ranked: Vec<(String, u64)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.into_iter().take(limit).map(|(w, _)| w).collect()
}

/// The head, the middle tokens, the letter and the number of a kit's last component
/// `head_middle_x_nn`.
fn kit(last: &str) -> Option<(&str, Vec<&str>, &str, u32)> {
    let tokens: Vec<&str> = last.split('_').collect();
    let [head, middle @ .., letter, number] = tokens.as_slice() else {
        return None;
    };
    let lettered = letter.len() == 1 && letter.bytes().all(|b| b.is_ascii_lowercase());
    let numbered = number.len() == 2 && number.bytes().all(|b| b.is_ascii_digit());
    let n = number.parse().ok()?;
    (lettered && numbered && !head.is_empty() && !middle.is_empty())
        .then(|| (*head, middle.to_vec(), *letter, n))
}

/// The head and the two numbers of a last component `head[x][y]`.
fn cell(last: &str) -> Option<(&str, u32, u32)> {
    let (rest, y) = last.strip_suffix(']')?.rsplit_once("][")?;
    let (head, x) = rest.rsplit_once('[')?;
    let number = |s: &str| {
        let digits = (1..=6).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| s.parse().ok()).flatten()
    };
    Some((head, number(x)?, number(y)?))
}

/// `last`'s text parts and digit runs, alternating from a text part; `None` with no run or a run
/// past six digits.
fn digit_runs(last: &str) -> Option<(Vec<&str>, Vec<&str>)> {
    let (mut texts, mut runs, mut from) = (Vec::new(), Vec::new(), 0);
    let bytes = last.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if !bytes[at].is_ascii_digit() {
            at += 1;
            continue;
        }
        let end = (at..bytes.len())
            .find(|&i| !bytes[i].is_ascii_digit())
            .unwrap_or(bytes.len());
        texts.push(&last[from..at]);
        runs.push(&last[at..end]);
        (from, at) = (end, end);
    }
    texts.push(&last[from..]);
    (!runs.is_empty() && runs.iter().all(|run| run.len() <= 6)).then_some((texts, runs))
}

/// The hash of `dir` and `tokens` joined by `_`, with each `(place, token)` of `swapped` in place.
fn joined_hash(dir: &str, tokens: &[&str], swapped: &[(usize, &str)]) -> u64 {
    let mut state = NameHasher::default().with(dir.as_bytes());
    for (at, token) in tokens.iter().enumerate() {
        if at > 0 {
            state = state.with(b"_");
        }
        let token = (swapped.iter().find(|(place, _)| *place == at)).map_or(*token, |(_, t)| *t);
        state = state.with(token.as_bytes());
    }
    state.finish()
}

fn joined(dir: &str, tokens: &[&str], swapped: &[(usize, &str)]) -> String {
    let tokens: Vec<&str> = (tokens.iter().enumerate())
        .map(|(at, token)| {
            (swapped.iter().find(|(place, _)| *place == at)).map_or(*token, |(_, t)| *t)
        })
        .collect();
    format!("{dir}{}", tokens.join("_"))
}

impl Miner {
    /// Runs `only`, or every rule of [`RULES`]; a report line per rule run.
    pub(super) fn named_rules(&mut self, only: Option<&Rule>, cancel: &Cancel) -> Vec<String> {
        let was = std::mem::replace(&mut self.source, Source::Rules);
        let mut lines = Vec::new();
        for rule in RULES
            .iter()
            .filter(|r| only.is_none_or(|o| o.name == r.name))
        {
            if cancel.is_set() {
                break;
            }
            let mut tries = Tries::new(cancel);
            let before = self.found64.len();
            (rule.run)(self, &mut tries);
            lines.push(format!(
                "  rule {:<14}{} candidates, {} named, {:.1} s{}",
                rule.name,
                tries.candidates,
                self.found64.len() - before,
                tries.began.elapsed().as_secs_f64(),
                tries.note()
            ));
        }
        self.source = was;
        lines
    }

    /// Counts a candidate whose hash is `hash`, and spells it where it is an unresolved entry's;
    /// whether the rule may go on.
    fn offer(&mut self, tries: &mut Tries, hash: u64, spell: impl FnOnce() -> String) -> bool {
        if !tries.more() {
            return false;
        }
        if self.unresolved(hash) {
            self.try_entry(&spell());
        }
        true
    }

    fn offer_name(&mut self, tries: &mut Tries, name: &str) -> bool {
        self.offer(tries, name_hash64(name.as_bytes()), || name.to_string())
    }

    /// Whether table `at` holds an unresolved row.
    fn open(&self, at: usize) -> bool {
        self.tree[at].rows.iter().any(|&row| self.unresolved(row))
    }

    /// The places of the tables that hold an unresolved row.
    fn open_tables(&self) -> Vec<usize> {
        (0..self.tree.len()).filter(|&at| self.open(at)).collect()
    }

    /// The named rows of table `at` by directory: the last components of each, case-folded,
    /// sorted and once each.
    fn named_dirs(&self, at: usize) -> BTreeMap<String, Vec<String>> {
        let mut dirs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for name in self.tree[at]
            .rows
            .iter()
            .filter_map(|&row| self.name64(row))
        {
            let name = name.to_ascii_lowercase();
            let (dir, last) = split_last(&name);
            dirs.entry(dir.to_string())
                .or_default()
                .insert(last.to_string());
        }
        (dirs.into_iter())
            .map(|(dir, lasts)| (dir, lasts.into_iter().collect()))
            .collect()
    }

    /// The 32-bit names the unresolved rows of table `at` state.
    fn open32(&self, at: usize) -> Vec<u32> {
        (self.tree[at].rows.iter())
            .filter(|&&row| self.unresolved(row))
            .filter_map(|row| self.entry.get(row).copied().flatten())
            .collect()
    }

    /// Every dialogue key and line label, whole and without its trailing numbers, and each `_`
    /// prefix of both.
    fn label_stems(&self) -> BTreeSet<String> {
        let mut stems = BTreeSet::new();
        for said in self.said.keys.iter().chain(&self.said.labels) {
            for form in [said.as_str(), uncounted(said)] {
                prefixes(form, &mut |stem| {
                    if stem.len() >= 3 {
                        stems.insert(stem.to_string());
                    }
                });
            }
        }
        stems
    }

    /// The tokens of the dialogue keys and line labels, each split at `_`.
    fn label_tokens(&self) -> Vec<Vec<String>> {
        (self.said.keys.iter().chain(&self.said.labels))
            .map(|said| {
                (said.split('_'))
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .collect()
    }

    /// A speech container is named after a line label without its take number: each label stem
    /// with the audio container's extension.
    fn speech_rule(&mut self, tries: &mut Tries) {
        for stem in self.label_stems() {
            if !self.offer_name(tries, &format!("{stem}{AUDIO_EXT}")) {
                return;
            }
        }
    }

    /// A conversation body is named after a label stem with the ending a named one adds to its
    /// keys' root.
    fn lists_rule(&mut self, tries: &mut Tries) {
        let endings: Vec<String> = self.said.list_endings.iter().cloned().collect();
        if endings.is_empty() {
            return;
        }
        for stem in self.label_stems() {
            let at = NameHasher::default().with(stem.as_bytes());
            for end in &endings {
                let hash = at.with(end.as_bytes()).finish();
                if !self.offer(tries, hash, || format!("{stem}{end}")) {
                    return;
                }
            }
        }
    }

    /// A text table is named after a dialogue key without its line code, with and without the
    /// two letters before it.
    fn text_tables_rule(&mut self, tries: &mut Tries) {
        let keys: Vec<String> = self.said.keys.iter().cloned().collect();
        for key in &keys {
            for cut in [LINE_CODE, KEY_TAIL] {
                let group = &key[..key.len().saturating_sub(cut)];
                if group.len() >= 3 && !self.offer_name(tries, group) {
                    return;
                }
            }
        }
    }

    /// The first two tokens of every label of three or more, with one of the [`WORDS`] commonest
    /// later tokens and each of [`LABEL_NUMBERS`].
    fn label_words_rule(&mut self, tries: &mut Tries) {
        let (mut heads, mut counts) = (BTreeSet::new(), HashMap::<String, u64>::new());
        for tokens in self.label_tokens() {
            if tokens.len() < 3 {
                continue;
            }
            heads.insert(format!("{}_{}", tokens[0], tokens[1]));
            for word in tokens[2..].iter().filter(|w| is_word(w)) {
                *counts.entry(word.clone()).or_default() += 1;
            }
        }
        let words = commonest(counts, WORDS);
        for head in &heads {
            let at = NameHasher::default().with(head.as_bytes()).with(b"_");
            for word in &words {
                let at_word = at.with(word.as_bytes());
                for number in LABEL_NUMBERS {
                    let hash = at_word.with(number.as_bytes()).finish();
                    if !self.offer(tries, hash, || format!("{head}_{word}{number}")) {
                        return;
                    }
                }
            }
        }
    }

    /// Each directory of [`KIT_ROWS`] or more named kits `head_middle_x_nn`: its heads, its middle
    /// tokens, the letters and the largest number seen.
    fn kit_dirs(&self) -> Vec<(usize, String, KitParts)> {
        let mut out = Vec::new();
        for at in self.open_tables() {
            for (dir, lasts) in self.named_dirs(at) {
                let mut parts = KitParts::default();
                let mut rows = 0;
                for last in &lasts {
                    let Some((head, middle, letter, n)) = kit(stem_of(last)) else {
                        continue;
                    };
                    rows += 1;
                    parts.heads.insert(head.to_string());
                    parts.middles.extend(middle.into_iter().map(str::to_owned));
                    parts.letters.insert(letter.to_string());
                    parts.most = parts.most.max(n);
                }
                if rows >= KIT_ROWS {
                    out.push((at, dir, parts));
                }
            }
        }
        out
    }

    /// Each directory of named kits, with every kit head and the [`LABEL_HEADS`] commonest label
    /// heads, every short label or kit token, and each letter and number its kits show.
    fn kits_rule(&mut self, tries: &mut Tries) {
        let mut counts: HashMap<String, u64> = HashMap::new();
        let mut words: BTreeSet<String> = BTreeSet::new();
        for tokens in self.label_tokens().into_iter().filter(|t| t.len() >= 2) {
            *counts.entry(tokens[0].clone()).or_default() += 1;
            let short = |w: &&String| (2..=8).contains(&w.len()) && is_word(w);
            words.extend(tokens.iter().filter(short).cloned());
        }
        let label_heads = commonest(counts, LABEL_HEADS);
        for (_, dir, parts) in self.kit_dirs() {
            let heads: BTreeSet<&str> = (parts.heads.iter().chain(&label_heads))
                .map(String::as_str)
                .collect();
            let tokens: BTreeSet<&str> = (words.iter().chain(&parts.middles))
                .map(String::as_str)
                .collect();
            let tails = parts.tails();
            for head in heads {
                let at = NameHasher::default()
                    .with(dir.as_bytes())
                    .with(head.as_bytes())
                    .with(b"_");
                for token in &tokens {
                    let at_token = at.with(token.as_bytes());
                    for tail in &tails {
                        let hash = at_token.with(tail.as_bytes()).finish();
                        if !self.offer(tries, hash, || format!("{dir}{head}_{token}{tail}")) {
                            return;
                        }
                    }
                }
            }
        }
    }

    /// Each directory of named kits, by the 32-bit names of its table's unresolved rows: a kit head,
    /// up to five characters, and each letter and number its kits show, met in the middle. A
    /// candidate is a 32-bit match, confirmed by the 64-bit name.
    fn kits_joaat_rule(&mut self, tries: &mut Tries) {
        for (at, dir, parts) in self.kit_dirs() {
            let targets = self.open32(at);
            let heads: Vec<String> = parts.heads.iter().map(|h| format!("{dir}{h}_")).collect();
            let tails = parts.tails();
            let mut going = true;
            let (began, cancel) = (tries.began, tries.cancel.clone());
            let alive = move || began.elapsed() <= RULE_TIME && !cancel.is_set();
            let whole = meet(
                &heads,
                &tails,
                KIT_MIDDLE,
                &targets,
                MEET_CAP,
                &alive,
                &mut |name| {
                    going = self.offer_name(tries, &name);
                    going
                },
            );
            if !going || !tries.alive() {
                return;
            }
            if !whole {
                tries.cut = Some("the meet-in-the-middle ceiling");
            }
        }
    }

    /// In each directory, the named rows of one shape, each digit run a slot: every slot run from
    /// 0 to [`SLACK`] past the largest number seen in it, at each width seen, the slots crossed.
    fn numbering_rule(&mut self, tries: &mut Tries) {
        for at in self.open_tables() {
            for (dir, lasts) in self.named_dirs(at) {
                let mut shapes: BTreeMap<Vec<&str>, Vec<(u64, BTreeSet<usize>)>> = BTreeMap::new();
                for last in &lasts {
                    let Some((texts, runs)) = digit_runs(last) else {
                        continue;
                    };
                    let slots = (shapes.entry(texts))
                        .or_insert_with(|| vec![(0, BTreeSet::new()); runs.len()]);
                    for ((most, widths), run) in slots.iter_mut().zip(&runs) {
                        *most = (*most).max(run.parse().unwrap_or(0));
                        widths.insert(run.len());
                    }
                }
                for (texts, slots) in &shapes {
                    let values: Vec<Vec<String>> = (slots.iter())
                        .map(|(most, widths)| {
                            let mut seen = BTreeSet::new();
                            (0..=most + SLACK)
                                .flat_map(|n| widths.iter().map(move |&w| format!("{n:0w$}")))
                                .filter(|v| seen.insert(v.clone()))
                                .collect()
                        })
                        .collect();
                    let total = (values.iter()).fold(1u64, |n, v| n.saturating_mul(v.len() as u64));
                    if total > SHAPE_CAP {
                        continue;
                    }
                    let mut picked = vec![0usize; values.len()];
                    for _ in 0..total {
                        let mut name = format!("{dir}{}", texts[0]);
                        for (slot, &i) in picked.iter().enumerate() {
                            name.push_str(&values[slot][i]);
                            name.push_str(texts[slot + 1]);
                        }
                        if !self.offer_name(tries, &name) {
                            return;
                        }
                        for (slot, i) in picked.iter_mut().enumerate().rev() {
                            *i += 1;
                            if *i < values[slot].len() {
                                break;
                            }
                            *i = 0;
                        }
                    }
                }
            }
        }
    }

    fn swap_rule(&mut self, tries: &mut Tries) {
        self.swaps(tries, false);
    }

    fn swap2_rule(&mut self, tries: &mut Tries) {
        self.swaps(tries, true);
    }

    /// In each directory, the named rows split at `_` and grouped by their first token and token
    /// count: each row with one token after the first (`two`: two tokens) replaced by every other
    /// token its group shows in that place.
    // ponytail: two swaps over every directory pass the rule's ceiling; the report says so.
    fn swaps(&mut self, tries: &mut Tries, two: bool) {
        for at in self.open_tables() {
            for (dir, lasts) in self.named_dirs(at) {
                let mut groups: BTreeMap<(&str, usize), Vec<Vec<&str>>> = BTreeMap::new();
                for last in &lasts {
                    let tokens: Vec<&str> = last.split('_').collect();
                    groups
                        .entry((tokens[0], tokens.len()))
                        .or_default()
                        .push(tokens);
                }
                for names in groups.values().filter(|names| names.len() > 1) {
                    let width = names[0].len();
                    let values: Vec<BTreeSet<&str>> = (0..width)
                        .map(|i| names.iter().map(|tokens| tokens[i]).collect())
                        .collect();
                    for tokens in names {
                        for i in 1..width {
                            for &v in values[i].iter().filter(|v| **v != tokens[i]) {
                                let more = if two {
                                    self.swap_second(tries, &dir, tokens, &values, (i, v))
                                } else {
                                    let hash = joined_hash(&dir, tokens, &[(i, v)]);
                                    self.offer(tries, hash, || joined(&dir, tokens, &[(i, v)]))
                                };
                                if !more {
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// `tokens` with `first` swapped in and each later token swapped for another of `values`.
    fn swap_second(
        &mut self,
        tries: &mut Tries,
        dir: &str,
        tokens: &[&str],
        values: &[BTreeSet<&str>],
        first: (usize, &str),
    ) -> bool {
        for j in first.0 + 1..tokens.len() {
            for &w in values[j].iter().filter(|w| **w != tokens[j]) {
                let swapped = [first, (j, w)];
                let hash = joined_hash(dir, tokens, &swapped);
                if !self.offer(tries, hash, || joined(dir, tokens, &swapped)) {
                    return false;
                }
            }
        }
        true
    }

    /// Every named row's name with its cell cut, with each ending a named `head[x][y]` row's head
    /// shows and every pair of numbers [`CELL_SLACK`] around those such rows show, met in the
    /// middle against the 32-bit names of every unresolved row. A candidate is a 32-bit match,
    /// confirmed by the 64-bit name.
    fn cells_rule(&mut self, tries: &mut Tries) {
        let mut names: Vec<String> = Vec::new();
        let (mut kinds, mut range) = (BTreeSet::new(), None::<(u32, u32)>);
        for table in &self.tree {
            for name in table.rows.iter().filter_map(|&row| self.name64(row)) {
                let name = name.to_ascii_lowercase();
                if let Some((head, x, y)) = cell(split_last(&name).1) {
                    if let Some(cut) = head.rfind('_') {
                        kinds.insert(head[cut..].to_string());
                    }
                    let (lo, hi) = range.unwrap_or((x, x));
                    range = Some((lo.min(x).min(y), hi.max(x).max(y)));
                }
                names.push(name);
            }
        }
        let (Some((lo, hi)), false) = (range, kinds.is_empty()) else {
            return;
        };
        let kinds: Vec<String> = kinds.into_iter().collect();
        let mut bases = HashSet::new();
        for name in &names {
            let (dir, last) = split_last(stem_of(name));
            let last = last.split('[').next().unwrap_or(last);
            let last = (kinds
                .iter()
                .find_map(|kind| last.strip_suffix(kind.as_str())))
            .unwrap_or(last);
            bases.insert(format!("{dir}{last}"));
        }
        drop(names);
        let bases: Vec<String> = bases.into_iter().collect();
        let mut met: HashMap<u32, (u32, u8)> = HashMap::new();
        for (b, base) in bases.iter().enumerate() {
            let at = forward(0, base.as_bytes());
            for (k, kind) in kinds.iter().enumerate().take(usize::from(u8::MAX)) {
                let state = forward(forward(at, kind.as_bytes()), b"[");
                met.entry(state).or_insert((b as u32, k as u8));
            }
        }
        // A run of numbers past CELL_SPAN is cut there: each target crosses it with itself.
        let (from, to) = (lo.saturating_sub(CELL_SLACK), hi.saturating_add(CELL_SLACK));
        let to = match to - from > CELL_SPAN {
            true => {
                tries.cut = Some("the cell number ceiling");
                from + CELL_SPAN
            }
            false => to,
        };
        let numbers: Vec<String> = (from..=to).map(|n| n.to_string()).collect();
        let targets: BTreeSet<u32> = (self.entry.iter())
            .filter(|&(hash, _)| !self.found64.contains_key(hash))
            .filter_map(|(_, name32)| *name32)
            .collect();
        for target in targets {
            if !tries.alive() {
                return;
            }
            let closed = backward(unfinal(target), b"]");
            for y in &numbers {
                if !tries.alive() {
                    return;
                }
                let before_y = backward(backward(closed, y.as_bytes()), b"][");
                for x in &numbers {
                    let Some(&(b, k)) = met.get(&backward(before_y, x.as_bytes())) else {
                        continue;
                    };
                    let name = format!("{}{}[{x}][{y}]", bases[b as usize], kinds[usize::from(k)]);
                    if !self.offer_name(tries, &name) {
                        return;
                    }
                }
            }
        }
    }

    /// Each directory whose named rows share a `_` prefix, each with the rest of each row's
    /// name: a rest's stem that names a row of another table makes that table's named stems the
    /// directory's models, tried after the prefix with nothing, a number, one of the [`WORDS`]
    /// commonest tokens of the named rows, or such a word and a number.
    fn prop_sets_rule(&mut self, tries: &mut Tries) {
        let mut sets: Vec<(usize, String, String)> = Vec::new();
        let mut wanted: HashMap<String, Vec<usize>> = HashMap::new();
        for at in self.open_tables() {
            for (dir, lasts) in self.named_dirs(at) {
                let Some(prefix) = shared_prefix(&lasts) else {
                    continue;
                };
                for last in &lasts {
                    prefixes(stem_of(&last[prefix.len()..]), &mut |model| {
                        wanted
                            .entry(model.to_string())
                            .or_default()
                            .push(sets.len());
                    });
                }
                sets.push((at, dir, prefix));
            }
        }
        if sets.is_empty() {
            return;
        }
        let mut pools: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); sets.len()];
        let mut counts: HashMap<String, u64> = HashMap::new();
        for (t, table) in self.tree.iter().enumerate() {
            for name in table.rows.iter().filter_map(|&row| self.name64(row)) {
                let last = stem_of(split_last(name).1).to_ascii_lowercase();
                for set in wanted.get(&last).into_iter().flatten() {
                    if sets[*set].0 != t {
                        pools[*set].insert(t);
                    }
                }
                for word in last.split('_').filter(|w| is_word(w)) {
                    *counts.entry(word.to_string()).or_default() += 1;
                }
            }
        }
        let tails = prop_tails(&commonest(counts, WORDS));
        for (set, (_, dir, prefix)) in sets.iter().enumerate() {
            let mut models = BTreeSet::new();
            'pool: for &t in &pools[set] {
                for name in self.tree[t].rows.iter().filter_map(|&row| self.name64(row)) {
                    if models.len() >= MODELS {
                        break 'pool;
                    }
                    models.insert(stem_of(split_last(name).1).to_ascii_lowercase());
                }
            }
            let mut budget = SET_CAP;
            'set: for model in &models {
                let at = (NameHasher::default())
                    .with(dir.as_bytes())
                    .with(prefix.as_bytes())
                    .with(model.as_bytes());
                for tail in &tails {
                    if budget == 0 {
                        tries.cut = Some("a set's candidate ceiling");
                        break 'set;
                    }
                    budget -= 1;
                    let hash = at.with(tail.as_bytes()).finish();
                    if !self.offer(tries, hash, || format!("{dir}{prefix}{model}{tail}")) {
                        return;
                    }
                }
            }
        }
    }

    /// Each text audio game data states, whole, as its last component and its stem, each without
    /// its trailing numbers and as each `_` prefix, alone and with the audio container's extension.
    fn audio_texts_rule(&mut self, tries: &mut Tries) {
        let mut forms = BTreeSet::new();
        for text in &self.said.audio {
            let last = split_last(text).1;
            for whole in [text.as_str(), last, stem_of(last)] {
                for form in [whole, uncounted(whole)] {
                    prefixes(form, &mut |p| {
                        if p.len() >= 3 {
                            forms.insert(p.to_string());
                        }
                    });
                }
            }
        }
        for form in forms {
            for name in [form.clone(), format!("{form}{AUDIO_EXT}")] {
                if !self.offer_name(tries, &name) {
                    return;
                }
            }
        }
    }
}

/// What a directory's named kits show.
#[derive(Default)]
struct KitParts {
    heads: BTreeSet<String>,
    middles: BTreeSet<String>,
    letters: BTreeSet<String>,
    most: u32,
}

impl KitParts {
    /// `_`, each letter, `_` and each two-digit number up to the largest seen, at least to
    /// [`KIT_NUMBERS`].
    fn tails(&self) -> Vec<String> {
        let most = self.most.clamp(KIT_NUMBERS, 99);
        (self.letters.iter())
            .flat_map(|letter| (0..=most).map(move |n| format!("_{letter}_{n:02}")))
            .collect()
    }
}

/// The longest `_`-ended prefix every one of two or more `lasts` has and goes on past.
fn shared_prefix(lasts: &[String]) -> Option<String> {
    let (first, rest) = lasts.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let mut prefix: &str = first;
    for last in rest {
        let mut common = (prefix.bytes().zip(last.bytes()))
            .take_while(|(a, b)| a == b)
            .count();
        while !prefix.is_char_boundary(common) {
            common -= 1;
        }
        prefix = &prefix[..common];
    }
    let prefix = &prefix[..prefix.rfind('_')? + 1];
    let past = lasts.iter().all(|last| last.len() > prefix.len());
    (prefix.len() > 1 && past).then(|| prefix.to_string())
}

/// Nothing, `_` and each number to 20 bare and two and three digits wide, then each of `words`
/// after a `_`, alone and with each of [`WORD_NUMBERS`] after it or after a further `_`.
fn prop_tails(words: &[String]) -> Vec<String> {
    let mut tails = vec![String::new()];
    for n in 0..=20 {
        tails.extend([format!("_{n}"), format!("_{n:02}"), format!("_{n:03}")]);
    }
    for word in words {
        tails.push(format!("_{word}"));
        for n in WORD_NUMBERS {
            tails.extend([format!("_{word}_{n}"), format!("_{word}{n}")]);
        }
    }
    let mut seen = HashSet::new();
    tails.retain(|tail| seen.insert(tail.clone()));
    tails
}

#[cfg(test)]
#[path = "gta6_names_named_tests.rs"]
mod tests;

//! `hashes mine`: names for the hashes of a GTA VI install that no table names. Candidates are the
//! strings the install's bodies, the user's executable and the user's lifted script listings
//! state, and what rules make of the names already resolved; a candidate is kept only where its
//! hash equals an unresolved one, and the matches go to the user's file as `0xHASH<TAB>name`, the
//! rows `NameResolver` and `ParserNames` read.

use std::cell::Cell;
use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::hash::BuildHasher;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_io::container::rpf::{Gta6Entry, Gta6Mount, GtaViKeys, NameResolver, GTA6_EXE_ENV};
use or_job::Cancel;

use super::census_cap::{Cap, CapUnit};
use super::gta6_hashes::{read_row, row_size};
use or_io::gta6::hash::{name_hash32, name_hash64, NameHasher};
use or_io::gta6::names::{vocabulary_file, Vocabulary};
use or_io::gta6::script::native_addresses::LISTING_SUFFIX;
use or_io::meta::binary::layout::{ContainerLayout, MetaLayout};
use or_io::meta::binary::pso::schema::{PsoSchemaItem, ARRAY_INFO_NAME_HASH};
use or_io::meta::binary::pso::string_names::document_strings;
use or_io::meta::binary::ragepar_names::{self, ParserNames};
use or_io::meta::binary::{detect_binary_format, parse_meta_binary_full, BinaryFormat};
use or_io::meta::diagnostics::Diagnostics;
use or_io::meta::schema::SchemaLibrary;
use or_io::meta::Value;
use or_io::{literal_string_hash, string_hash};

#[path = "gta6_names_rules.rs"]
mod rules;
use rules::{NESTED_CAP, SIBLING_CAP};
#[path = "gta6_names_cross.rs"]
mod cross;
#[path = "gta6_names_joaat.rs"]
mod joaat;
#[path = "gta6_names_named.rs"]
mod named;

const USAGE: &str = "\
usage: openrage-cli hashes mine <install-folder | archive.rpf> --out <file> [--names <dir>] [--keys <snapshot>] [--exe <exe>] [--listings <dir>] [--range <count>] [--max-bodies <n>|unlimited] [--max-total <n>|unlimited] [--archive <n>]... [--rule <name>]
  Writes the names it finds to <file> as 0xHASH<TAB>name rows, after each archive as it goes;
  rows already in <file> are kept. At the end it also merges them into the names table of the
  configuration folder, which every verb, the explorer and the metadata reader read with no
  setting. No archive is written.
  --listings <dir>   also try the string literals of the lifted script listings in <dir>
                     (else OPENRAGE_LIFTED_LISTINGS)
  --max-bodies <n>   read at most <n> bodies of each archive in each walk (default 50000)
  --max-total <n>    read at most <n> bodies of the whole install in each walk (default unlimited)
  --archive <n>      read the bodies of the n-th archive only, as the report numbers them; give it
                     again for more. Every archive's table is still read for its unnamed rows
  --rule <name>      run only the named rule <name>: the tables are read, and for a rule that
                     reads bodies, a few leaves of every table and every leaf of a table that
                     states dialogue or audio game data. Each rule reports its candidates, the
                     names it found and its seconds. The rules: speech, lists, text-tables,
                     label-words, kits, kits-joaat, numbering, swap, swap2, cells, prop-sets,
                     audio-texts
  -h, --help         print this text";

const CROSS_USAGE: &str = "usage: openrage-cli hashes cross <install-folder | archive.rpf> --out <file> [--names <dir>] [--keys <snapshot>] [--exe <exe>]
  Names the entries no name resolves from the parts of the names known: every stem of a known
  name with every frequent ending, number and word, hashed on every thread. Only the tables are
  read, no body. Writes the names it finds to <file> as 0xHASH<TAB>name rows after the rows it
  holds, and merges them into the names table of the configuration folder, which every verb and
  the explorer read with no setting. No archive is written.
  -h, --help         print this text";

const MIN_CANDIDATE: usize = 3;
const MAX_CANDIDATE: usize = 160;
/// The longest structure or member name tried.
const MAX_IDENT: usize = 96;
/// A body stated larger than this is not read: it is a movie or a stream, which states no name.
const MAX_BODY: u64 = 64 << 20;
/// The bytes of a body whose strings are taken.
const BODY_PREFIX: usize = 16 << 20;
const MAX_DEPTH: usize = 8;
/// The directory-and-stem joins tried in one table at most; a join hashes only its last component.
const JOIN_CAP: usize = 1 << 31;
/// The last components one table's bodies give that are held for its joins at most.
// ponytail: a table past this joins only the ones met first; the report counts the rest dropped.
const BASENAME_CAP: usize = 1 << 21;
const EXE_WINDOW: u64 = 16 << 20;
/// The bytes one executable window carries into the next, so a string across the edge is whole once.
const EXE_OVERLAP: usize = 256;
const DEFAULT_RANGE: u32 = 100;
/// A body larger than this is not read for its schema in the first walk.
const SCHEMA_BODY: u64 = 4 << 20;
/// The candidate hashes held to skip a repeated try; cleared past this, as a repeat is cheap.
const SEEN_CAP: usize = 1 << 22;
const BODIES_FLAG: &str = "--max-bodies";
/// The bodies each walk reads of one archive by default, so that every archive is sampled.
const DEFAULT_BODIES: u64 = 50_000;
const TOTAL_FLAG: &str = "--max-total";
const LISTINGS_ENV: &str = "OPENRAGE_LIFTED_LISTINGS";
const ARCHIVE_FLAG: &str = "--archive";

/// A table the first walk met: the table above it, the 64-bit name of the row it was opened from
/// there, and its rows' 64-bit names.
struct Table {
    parent: Option<usize>,
    from: Option<u64>,
    rows: Vec<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Space {
    Entry,
    Class,
    Member,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    #[default]
    Install,
    Executable,
    Listings,
    Rules,
}

/// What one archive gave: the bodies each walk read of it and the rows its string walk made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ArchiveRead {
    schema_bodies: u64,
    string_bodies: u64,
    rows: usize,
    /// Whether the per-archive ceiling stopped each walk with a body of it still unread.
    schema_short: bool,
    string_short: bool,
}

/// The unresolved hashes of an install, the candidates tried against them and what matched.
#[derive(Default)]
struct Miner {
    /// Unresolved entry names, each with the 32-bit name its entry states beside it.
    entry: HashMap<u64, Option<u32>>,
    /// Unresolved structure and enum names.
    class: HashSet<u32>,
    /// Unresolved member and enum-value names.
    member: HashSet<u32>,
    /// The 64-bit and 32-bit hashes the kept rows or a name table already name.
    known64: HashSet<u64>,
    known32: HashSet<u32>,
    /// The names the tables' entries already have, the rules' seeds.
    resolved: Vec<String>,
    held: HashSet<String>,
    found64: BTreeMap<u64, String>,
    found_class: BTreeMap<u32, String>,
    found_member: BTreeMap<u32, String>,
    /// Every name found, in the order found.
    order: Vec<String>,
    /// The rows found and not yet written out, as `NameResolver::add_hash_name_tsv` reads them.
    pending: String,
    /// The 32-bit hashes a row was made for, so a hash both a class and a member is written once.
    written32: HashSet<u32>,
    /// The rows made in all.
    rows: usize,
    by: BTreeMap<(Space, Source), usize>,
    source: Source,
    tried32: u64,
    seen: HashSet<u64>,
    state: RandomState,
    tables: usize,
    /// The bodies the first walk read for their schemas, and those the second read for strings.
    schema_bodies: u64,
    bodies: usize,
    skipped: usize,
    joins_skipped: usize,
    basenames_dropped: usize,
    schemas_unread: usize,
    /// Every table the first walk met, in walk order, and the ones open on its path from the root.
    tree: Vec<Table>,
    path: Vec<usize>,
    /// The names the resolver and the kept rows give the tables' rows, by 64-bit hash.
    named64: HashMap<u64, String>,
    /// The unnamed nested archives whose candidates ran past [`NESTED_CAP`].
    nested_capped: HashSet<u64>,
    /// The tables whose sibling candidates ran past [`SIBLING_CAP`], by their place in `tree`.
    siblings_capped: HashSet<usize>,
    /// Each archive walked, in walk order.
    archives: Vec<ArchiveRead>,
    /// What the conversation bodies and audio game data read state, which the named rules use.
    said: named::Said,
}

impl Miner {
    fn new() -> Self {
        Self::default()
    }

    /// Takes the hashes the rows of an existing output file name as named already.
    fn keep_rows(&mut self, text: &str) {
        for line in text.lines() {
            let Some(digits) = (line.split('\t').next()).and_then(|h| h.strip_prefix("0x")) else {
                continue;
            };
            match digits.len() {
                16 => {
                    let Ok(hash) = u64::from_str_radix(digits, 16) else {
                        continue;
                    };
                    self.known64.insert(hash);
                    if let Some(name) = line.split('\t').nth(1).map(str::trim_end) {
                        self.named64.insert(hash, name.to_string());
                    }
                }
                8 => self.known32.extend(u32::from_str_radix(digits, 16).ok()),
                _ => {}
            }
        }
    }

    /// Takes the unnamed entries of one table as targets; the names `resolver` gives the others.
    fn add_table(&mut self, entries: &[Gta6Entry], resolver: &NameResolver) -> Vec<String> {
        let mut named = Vec::new();
        for entry in entries.iter().filter(|e| e.name64 != 0) {
            match resolver.lookup(entry.name64) {
                Some(name) => {
                    if self.held.insert(name.to_string()) {
                        self.resolved.push(name.to_string());
                    }
                    self.named64.insert(entry.name64, name.to_string());
                    named.push(name.to_string());
                }
                None if !self.known64.contains(&entry.name64) => {
                    self.entry.entry(entry.name64).or_insert(entry.name32);
                }
                None => {}
            }
        }
        named
    }

    /// Records the table met at `place` of the walk.
    fn place(&mut self, (depth, from): Place, entries: &[Gta6Entry]) {
        self.tables += 1;
        self.path.truncate(depth);
        let parent = self.path.last().copied();
        self.path.push(self.tree.len());
        let rows = entries.iter().map(|e| e.name64).collect();
        self.tree.push(Table { parent, from, rows });
    }

    /// The name a row has, from the resolver, the kept rows or this run.
    fn name64(&self, hash: u64) -> Option<&str> {
        (self.found64.get(&hash).or_else(|| self.named64.get(&hash))).map(String::as_str)
    }

    /// Whether `hash` is an unresolved entry's that this run has not named.
    fn unresolved(&self, hash: u64) -> bool {
        self.entry.contains_key(&hash) && !self.found64.contains_key(&hash)
    }

    /// Joins each directory of `dirs` with each of `basenames`, whole, without its extension and
    /// with each of `exts` in place of it, through one hash state per directory; a join is spelled
    /// out only where its hash is an unresolved entry's.
    fn join(&mut self, dirs: &BTreeSet<String>, basenames: &BTreeSet<String>, exts: &[String]) {
        let was = std::mem::replace(&mut self.source, Source::Rules);
        let mut budget = JOIN_CAP;
        for dir in dirs {
            let state = NameHasher::default().with(dir.as_bytes());
            for base in basenames {
                if budget == 0 {
                    self.joins_skipped += 1;
                    continue;
                }
                budget -= 1;
                let stem = stem_of(base);
                let at_stem = state.with(stem.as_bytes());
                self.try_joined(dir, stem, at_stem.finish());
                if stem.len() < base.len() {
                    let whole = at_stem.with(&base.as_bytes()[stem.len()..]);
                    self.try_joined(dir, base, whole.finish());
                }
                for ext in exts {
                    if self.unresolved(at_stem.with(ext.as_bytes()).finish()) {
                        self.try_entry(&format!("{dir}{stem}{ext}"));
                    }
                }
            }
        }
        self.source = was;
    }

    fn try_joined(&mut self, dir: &str, base: &str, hash: u64) {
        if self.unresolved(hash) {
            self.try_entry(&format!("{dir}{base}"));
        }
    }

    /// Mines the bodies of one table, then joins the directories its names hold with the last
    /// component of each string they state, and of each string member their documents read to
    /// with the extensions its named rows carry too.
    fn mine_table<B: AsRef<[u8]>>(
        &mut self,
        named: &[String],
        bodies: impl IntoIterator<Item = B>,
        keys: Option<&GtaViKeys>,
    ) {
        let mark = self.order.len();
        let (mut basenames, mut values) = (BTreeSet::new(), BTreeSet::new());
        // Each body is dropped before the next is read.
        for body in bodies {
            self.bodies += 1;
            self.body(body.as_ref(), keys, &mut basenames, &mut values);
        }
        let found = self.order[mark..].to_vec();
        let names: Vec<String> = (named.iter().chain(&found))
            .map(|name| name.to_ascii_lowercase())
            .collect();
        let dirs: BTreeSet<String> = (names.iter())
            .filter_map(|name| name.rfind('/').map(|at| name[..=at].to_string()))
            .collect();
        let exts: BTreeSet<&str> = (names.iter())
            .map(|name| &name[stem_of(name).len()..])
            .filter(|ext| !ext.is_empty())
            .collect();
        let exts: Vec<String> = exts.into_iter().map(str::to_owned).collect();
        self.join(&dirs, &basenames, &[]);
        self.join(&dirs, &values, &exts);
    }

    /// Tries the strings of one body; the last component of each goes into `basenames`, and of
    /// each string member the metadata reader reads of it into `values` as well.
    fn body(
        &mut self,
        bytes: &[u8],
        keys: Option<&GtaViKeys>,
        basenames: &mut BTreeSet<String>,
        values: &mut BTreeSet<String>,
    ) {
        let format = detect_binary_format(bytes);
        if let Some(format) = format {
            // The first walk took the schema of every body up to this size.
            let schema = format == BinaryFormat::Pso && bytes.len() as u64 > SCHEMA_BODY;
            let library = SchemaLibrary::default();
            match parse_meta_binary_full(&library, bytes, &mut Diagnostics::lenient()) {
                Ok((instance, layout)) => {
                    if schema {
                        self.schema_of(&layout);
                    }
                    let mut texts = Vec::new();
                    for (_, value) in &instance.fields {
                        value_strings(value, &mut |text| texts.push(text.to_string()));
                    }
                    for text in texts {
                        candidates(text.as_bytes(), &mut |piece, last| {
                            if last && values.len() < BASENAME_CAP {
                                values.insert(piece.to_ascii_lowercase());
                            }
                        });
                        self.consider(text.as_bytes(), Some(basenames));
                    }
                }
                Err(_) => self.schemas_unread += usize::from(schema),
            }
        }
        if format == Some(BinaryFormat::Pso) {
            for text in document_strings(bytes, keys).unwrap_or_default() {
                self.consider(text.as_bytes(), Some(basenames));
            }
        }
        self.consider(&bytes[..bytes.len().min(BODY_PREFIX)], Some(basenames));
    }

    /// Takes the structure, enum, member and value hashes of a PSO body's schema no table names.
    fn schema_targets(&mut self, bytes: &[u8]) {
        let library = SchemaLibrary::default();
        match parse_meta_binary_full(&library, bytes, &mut Diagnostics::lenient()) {
            Ok((_, layout)) => self.schema_of(&layout),
            Err(_) => self.schemas_unread += 1,
        }
    }

    /// Takes the hashes of a PSO `layout`'s schema no table names.
    fn schema_of(&mut self, layout: &MetaLayout) {
        let ContainerLayout::Pso(pso) = &layout.container else {
            return;
        };
        let unnamed = |hash: &u32| *hash != 0 && !self.known32.contains(hash);
        let (mut classes, mut members) = (Vec::new(), Vec::new());
        for item in &pso.schema.items {
            match item {
                PsoSchemaItem::Struct(s) => {
                    classes.push(s.name_hash);
                    let real = s
                        .entries
                        .iter()
                        .filter(|e| e.name_hash != ARRAY_INFO_NAME_HASH);
                    members.extend(real.map(|e| e.name_hash));
                }
                PsoSchemaItem::Enum(e) => {
                    classes.push(e.name_hash);
                    members.extend(e.entries.iter().map(|v| v.name_hash));
                }
            }
        }
        classes.retain(unnamed);
        members.retain(unnamed);
        self.class.extend(classes);
        self.member.extend(members);
    }

    /// Tries each string `bytes` states; the last component of each goes into `basenames`.
    fn consider(&mut self, bytes: &[u8], mut basenames: Option<&mut BTreeSet<String>>) {
        candidates(bytes, &mut |piece, last| {
            self.try_name(piece);
            if let (true, Some(held)) = (
                last && piece.len() >= MIN_CANDIDATE,
                basenames.as_deref_mut(),
            ) {
                let piece = piece.to_ascii_lowercase();
                if held.len() < BASENAME_CAP {
                    held.insert(piece);
                } else if !held.contains(&piece) {
                    self.basenames_dropped += 1;
                }
            }
        });
    }

    /// The names of the kept vocabulary, which a harvest of the install's bodies gathered.
    fn mine_vocabulary(&mut self, vocabulary: &Vocabulary) {
        let mut text = Vec::new();
        if vocabulary.write(&mut text).is_err() {
            return;
        }
        // Past the head line, each line is a two-character kind, a space and the name.
        for line in text.split(|b| *b == b'\n').skip(1) {
            if let Some(name) = line.get(3..) {
                self.consider(name, None);
            }
        }
    }

    /// The strings of the executable at `path`, read a window at a time.
    fn mine_exe(&mut self, path: &Path) -> std::io::Result<()> {
        self.source = Source::Executable;
        let mut file = File::open(path)?;
        let mut carry = Vec::new();
        loop {
            let mut window = std::mem::take(&mut carry);
            let had = window.len();
            (&mut file).take(EXE_WINDOW).read_to_end(&mut window)?;
            if window.len() == had {
                break;
            }
            self.consider(&window, None);
            carry = window[window.len().saturating_sub(EXE_OVERLAP)..].to_vec();
        }
        self.source = Source::Install;
        Ok(())
    }

    /// The string literals of the lifted script listings in `folder`, which name the streams,
    /// movies and documents the scripts load; how many listings were read.
    fn mine_listings(&mut self, folder: &Path) -> std::io::Result<usize> {
        let is_listing = |path: &Path| {
            let name = path.file_name().and_then(|n| n.to_str());
            path.is_file() && name.is_some_and(|n| n.ends_with(LISTING_SUFFIX))
        };
        let listed = std::fs::read_dir(folder)?.flatten().map(|e| e.path());
        let mut paths: Vec<PathBuf> = listed.filter(|p| is_listing(p)).collect();
        paths.sort();
        self.source = Source::Listings;
        for path in &paths {
            let text = std::fs::read(path)?;
            for literal in string_literals(&text) {
                self.consider(literal, None);
            }
        }
        self.source = Source::Install;
        Ok(paths.len())
    }

    fn try_name(&mut self, name: &str) {
        if self.seen.len() >= SEEN_CAP {
            self.seen.clear();
        }
        let fresh = self.seen.insert(self.state.hash_one(name));
        if !fresh || !(MIN_CANDIDATE..=MAX_CANDIDATE).contains(&name.len()) {
            return;
        }
        // A plain file is named with its extension, a resource and a nested archive without.
        let lower = name.to_ascii_lowercase();
        self.try_entry(&lower);
        let stem = stem_of(&lower);
        if stem.len() < lower.len() {
            self.try_entry(stem);
        }
        if is_ident(name) {
            self.try_ident(name, self.source);
        }
    }

    fn try_entry(&mut self, form: &str) {
        let word = name_hash64(form.as_bytes());
        let Some(&said) = self.entry.get(&word) else {
            return;
        };
        // The 32-bit name the entry states beside the word has to agree.
        if said.is_some_and(|hash| hash != name_hash32(form.as_bytes()))
            || self.found64.contains_key(&word)
        {
            return;
        }
        self.found64.insert(word, form.to_string());
        self.record(Space::Entry, self.source, word, form);
    }

    /// A structure name is hashed as written; a member name as written or case-folded, both occur.
    fn try_ident(&mut self, name: &str, source: Source) {
        self.tried32 += 1;
        let literal = literal_string_hash(name.as_bytes());
        if self.class.contains(&literal) && !self.found_class.contains_key(&literal) {
            self.found_class.insert(literal, name.to_string());
            self.record(Space::Class, source, u64::from(literal), name);
        }
        for hash in [literal, string_hash(name.as_bytes())] {
            if self.member.contains(&hash) && !self.found_member.contains_key(&hash) {
                self.found_member.insert(hash, name.to_string());
                self.record(Space::Member, source, u64::from(hash), name);
            }
        }
    }

    /// Counts `name`, found for `hash` in `space`, and makes its row.
    fn record(&mut self, space: Space, source: Source, hash: u64, name: &str) {
        *self.by.entry((space, source)).or_default() += 1;
        self.order.push(name.to_string());
        let row = match space {
            Space::Entry => format!("0x{hash:016X}\t{name}\n"),
            _ if !self.written32.insert(hash as u32) => return,
            _ => format!("0x{hash:08X}\t{name}\n"),
        };
        self.pending.push_str(&row);
        self.rows += 1;
    }

    /// The rows made since the last call.
    fn take_rows(&mut self) -> String {
        std::mem::take(&mut self.pending)
    }

    /// The report: what was read, and per space how many unresolved hashes were named and how.
    fn lines(&self, refused: usize) -> Vec<String> {
        let by = |space, source| self.by.get(&(space, source)).copied().unwrap_or(0);
        let sources = |space| {
            format!(
                "{} from the install's strings, {} from the executable, {} from the script \
                 listings, {} by the rules",
                by(space, Source::Install),
                by(space, Source::Executable),
                by(space, Source::Listings),
                by(space, Source::Rules)
            )
        };
        // The 32-bit spaces carry a chance rate: each identifier tried names a hash by chance once in 2^32.
        let chance = |flavours: f64, unresolved: usize| {
            flavours * self.tried32 as f64 * unresolved as f64 / 4_294_967_296.0
        };
        let mut lines = vec![
            format!(
                "  tables        {} read, {refused} refused; {} bodies read for their schemas, {} \
                 for their strings, {} not read",
                self.tables, self.schema_bodies, self.bodies, self.skipped
            ),
            format!(
                "  entry names   {} of {} unresolved 64-bit names: {}",
                self.found64.len(),
                self.entry.len(),
                sources(Space::Entry)
            ),
            format!(
                "  class names   {} of {} unresolved structure and enum hashes: {}; about {:.1} by chance over {} identifiers",
                self.found_class.len(),
                self.class.len(),
                sources(Space::Class),
                chance(1.0, self.class.len()),
                self.tried32
            ),
            format!(
                "  member names  {} of {} unresolved member and value hashes: {}; about {:.1} by chance",
                self.found_member.len(),
                self.member.len(),
                sources(Space::Member),
                chance(2.0, self.member.len())
            ),
        ];
        if self.joins_skipped > 0 {
            lines.push(format!(
                "  joins         {} not tried past {JOIN_CAP} in a table",
                self.joins_skipped
            ));
        }
        if self.basenames_dropped > 0 {
            lines.push(format!(
                "  basenames     {} not held for joins past {BASENAME_CAP} in a table",
                self.basenames_dropped
            ));
        }
        if !self.siblings_capped.is_empty() {
            lines.push(format!(
                "  siblings      {} tables not tried past {SIBLING_CAP} candidates",
                self.siblings_capped.len()
            ));
        }
        if !self.nested_capped.is_empty() {
            lines.push(format!(
                "  nested        {} unnamed archives not tried past {NESTED_CAP} candidates",
                self.nested_capped.len()
            ));
        }
        if self.schemas_unread > 0 {
            lines.push(format!(
                "  schemas       {} PSO bodies whose schema did not read",
                self.schemas_unread
            ));
        }
        lines
    }

    /// A line per archive of `paths`, numbered in walk order and named from `install`, with what
    /// each walk read of it and the names found per 1000 bodies, then a line for each walk that
    /// one of `bounds`' ceilings stopped short.
    fn walk_lines(&self, paths: &[PathBuf], install: &Path, bounds: &Bounds<'_>) -> Vec<String> {
        let mut lines = Vec::new();
        for (at, (path, read)) in paths.iter().zip(&self.archives).enumerate() {
            let name = path.strip_prefix(install).unwrap_or(path);
            let head = format!("  archive {:<6}{}", at + 1, name.display());
            if !bounds.reads(at) {
                lines.push(format!(
                    "{head}: table read, no body (not given to {ARCHIVE_FLAG})"
                ));
                continue;
            }
            let rate = match read.string_bodies {
                0 => String::new(),
                n => format!(
                    ", {:.1} per 1000 bodies",
                    read.rows as f64 * 1000.0 / n as f64
                ),
            };
            let short = read.schema_short || read.string_short;
            lines.push(format!(
                "{head}: {} bodies read for their schemas, {} for their strings, {} names \
                 found{rate}{}",
                read.schema_bodies,
                read.string_bodies,
                read.rows,
                if short {
                    "; stopped at the ceiling"
                } else {
                    ""
                }
            ));
        }
        let schema: Vec<(u64, bool)> = (self.archives.iter())
            .map(|a| (a.schema_bodies, a.schema_short))
            .collect();
        let string: Vec<(u64, bool)> = (self.archives.iter())
            .map(|a| (a.string_bodies, a.string_short))
            .collect();
        let walks = [
            ("schema walk", schema, self.schema_bodies),
            ("string walk", string, self.bodies as u64),
        ];
        for (walk, each, all) in walks {
            let stopped = each.iter().filter(|(_, short)| *short).count();
            let most = (each.iter().filter(|(_, short)| *short))
                .map(|(n, _)| *n)
                .max();
            let note = most.and_then(|n| bounds.bodies.note(n, BODIES_FLAG));
            if let Some(note) = note {
                let of = each.len();
                lines.push(format!("  {walk}   {stopped} of {of} archives: {note}"));
            }
            if let Some(note) = bounds.total.note(all, TOTAL_FLAG) {
                lines.push(format!("  {walk}   {note}"));
            }
        }
        lines
    }
}

/// A byte a path or a name is spelled with.
fn path_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_-+@./\\:$#~".contains(&b)
}

/// Each path-shaped run of `bytes`, then each tail of it after a `/`; `each` is told whether the
/// piece is the run's last component.
fn candidates(bytes: &[u8], each: &mut impl FnMut(&str, bool)) {
    for run in bytes.split(|b| !path_byte(*b)) {
        if !(MIN_CANDIDATE..=MAX_CANDIDATE).contains(&run.len())
            || !run.iter().any(u8::is_ascii_alphabetic)
        {
            continue;
        }
        let text: String = (run.iter())
            .map(|&b| if b == b'\\' { '/' } else { char::from(b) })
            .collect();
        let text = text.trim_end_matches('.');
        let mut at = 0;
        loop {
            let piece = &text[at..];
            let next = piece.find('/');
            if !piece.is_empty() {
                each(piece, next.is_none());
            }
            match next {
                Some(n) => at += n + 1,
                None => break,
            }
        }
    }
}

/// `name` without the extension of its last component.
fn stem_of(name: &str) -> &str {
    let from = name.rfind('/').map_or(0, |at| at + 1);
    match name[from..].rfind('.') {
        Some(dot) if dot > 0 => &name[..from + dot],
        _ => name,
    }
}

/// Whether `name` is shaped as a C++ structure or member name.
fn is_ident(name: &str) -> bool {
    let bytes = name.as_bytes();
    name.len() <= MAX_IDENT
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':'))
}

/// Each text `value` holds: its strings, the names its hashes were read by, and those of every
/// value inside it.
fn value_strings(value: &Value, each: &mut impl FnMut(&str)) {
    match value {
        Value::String(text) => each(text),
        Value::Hash(hashed) if !hashed.raw.is_empty() => each(&hashed.raw),
        Value::Struct(inner) | Value::Pointer(Some(inner)) => {
            (inner.fields.iter()).for_each(|(_, value)| value_strings(value, each))
        }
        Value::Array(items) => items.iter().for_each(|value| value_strings(value, each)),
        Value::Map(pairs) => pairs.iter().for_each(|(key, value)| {
            value_strings(key, each);
            value_strings(value, each);
        }),
        _ => {}
    }
}

/// What each `"…"` of `text` holds; a `\` keeps the byte after it inside, and a literal ends at
/// the end of its line, so one quote out of place spoils one line.
fn string_literals(text: &[u8]) -> Vec<&[u8]> {
    let mut literals = Vec::new();
    let mut at = 0;
    while let Some(open) = text[at..].iter().position(|&b| b == b'"') {
        let start = at + open + 1;
        let mut end = start;
        while end < text.len() && !matches!(text[end], b'"' | b'\n') {
            // ⚠ A `\` at a line's end keeps nothing: the line end still closes the literal.
            let escapes = text[end] == b'\\' && text.get(end + 1) != Some(&b'\n');
            end += if escapes { 2 } else { 1 };
        }
        let end = end.min(text.len());
        literals.push(&text[start..end]);
        at = (end + 1).min(text.len());
    }
    literals
}

/// Where a table sits in the walk: its depth, and the 64-bit name of the row it was opened from.
type Place = (usize, Option<u64>);

type Visit<'a> = dyn FnMut(&mut File, &Gta6Mount, &[usize], Place) + 'a;

/// Visits the table of `mount` with the entries that are not archives, then each nested table.
fn walk(
    file: &mut File,
    mount: &Gta6Mount,
    keys: &GtaViKeys,
    (depth, from): Place,
    refused: &mut usize,
    visit: &mut Visit<'_>,
) {
    let (mut leaves, mut nested) = (Vec::new(), Vec::new());
    for (at, entry) in mount.archive.entries.iter().enumerate() {
        match mount.entry_begins_archive(&mut *file, entry) {
            Ok(false) => leaves.push(at),
            Ok(true) if depth < MAX_DEPTH => nested.push(at),
            _ => *refused += 1,
        }
    }
    visit(file, mount, &leaves, (depth, from));
    for at in nested {
        let entry = &mount.archive.entries[at];
        match mount.open_nested(&mut *file, entry, keys) {
            Ok(child) => {
                let place = (depth + 1, Some(entry.name64));
                walk(file, &child, keys, place, refused, visit);
            }
            Err(_) => *refused += 1,
        }
    }
}

/// Visits every table of the archive at `path`; an archive whose table does not open is refused.
fn walk_archive(path: &Path, keys: &GtaViKeys, refused: &mut usize, visit: &mut Visit<'_>) {
    let opened = File::open(path)
        .map_err(|e| e.to_string())
        .and_then(|mut file| {
            let root = Gta6Mount::open_root(&mut file, keys).map_err(|e| e.to_string())?;
            Ok((file, root))
        });
    match opened {
        Ok((mut file, root)) => walk(&mut file, &root, keys, (0, None), refused, visit),
        Err(e) => {
            eprintln!("  {}: {e}", path.display());
            *refused += 1;
        }
    }
}

/// How many bodies read are held at once, and the most that ever were.
#[derive(Default)]
struct Holding {
    now: Cell<usize>,
    peak: Cell<usize>,
}

/// A body read, counted by its [`Holding`] until it is dropped.
struct Held<'a> {
    bytes: Vec<u8>,
    holding: &'a Holding,
}

impl<'a> Held<'a> {
    fn new(bytes: Vec<u8>, holding: &'a Holding) -> Self {
        let now = holding.now.get() + 1;
        holding.now.set(now);
        holding.peak.set(holding.peak.get().max(now));
        Self { bytes, holding }
    }
}

impl AsRef<[u8]> for Held<'_> {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.holding.now.set(self.holding.now.get() - 1);
    }
}

/// The size `entry`'s row states, the larger of its stored and inflated sizes where it states both.
fn stated_size(mount: &Gta6Mount, entry: &Gta6Entry) -> Option<u64> {
    row_size(mount, entry).max(entry.stored)
}

/// The inflated body of `entry`, read by its table row and deciphered where it is enciphered;
/// `None` where it cannot be read.
fn read_body<'a>(
    file: &mut File,
    mount: &Gta6Mount,
    entry: &Gta6Entry,
    keys: &GtaViKeys,
    holding: &'a Holding,
) -> Option<Held<'a>> {
    if stated_size(mount, entry).is_some_and(|len| len > MAX_BODY)
        || (entry.cipher.is_some() && !keys.has_content_keys())
    {
        return None;
    }
    let bytes = read_row(file, mount, entry, keys, MAX_BODY).ok()?;
    Some(Held::new(bytes, holding))
}

/// `install` where it is an archive, else every `*.rpf` in it and in each folder of its `pack`.
fn archives(install: &Path) -> Vec<PathBuf> {
    match install.is_file() {
        true => vec![install.to_path_buf()],
        false => or_title::install::gta6_files::mounted(install),
    }
}

/// The first `*.exe` directly in `install`.
fn first_exe(install: &Path) -> Option<PathBuf> {
    let listed = std::fs::read_dir(install).ok()?.flatten().map(|e| e.path());
    let mut exes: Vec<PathBuf> = listed
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .collect();
    exes.sort();
    exes.into_iter().next()
}

/// The names folder `dir` or `OPENRAGE_GTA6_NAMES` gives, with the vocabulary kept in the configuration folder.
fn load_resolver(dir: Option<&Path>) -> NameResolver {
    crate::gta6_name_sources::load(dir)
}

/// Joins `rows` to what `out` holds now, or to `kept` where it is gone, under the lock its other writers take.
fn write_rows(out: &Path, kept: &str, rows: &str) -> std::io::Result<()> {
    let directory = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(directory)?;
    let name = out.file_name().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the names output needs a file name",
        )
    })?;
    let beside = |suffix: &str| {
        let mut adjacent = std::ffi::OsString::from(".");
        adjacent.push(name);
        adjacent.push(suffix);
        directory.join(adjacent)
    };
    // A mining snapshot can be stale; cache output must share the cache writer's lock.
    let lock_path = if name == std::ffi::OsStr::new("resolved-names.tsv") {
        directory.join(".resolved-names.lock")
    } else {
        beside(".lock")
    };
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_path)?;
    lock.lock()?;
    let mut text = match std::fs::read_to_string(out) {
        Ok(latest) => latest,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => kept.to_string(),
        Err(error) => return Err(error),
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    // A hash already named keeps its name, in whichever case its digits are written.
    let hash_of = |row: &str| row.split('\t').next().unwrap_or(row).to_ascii_lowercase();
    let mut present: HashSet<String> = text.lines().map(hash_of).collect();
    for row in rows.lines() {
        if present.insert(hash_of(row)) {
            text.push_str(row);
            text.push('\n');
        }
    }
    let temporary = beside(".tmp");
    let result = (|| {
        let mut file = File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, out)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/// The class and member rows `miner` found, in eight lower-case digits as the names cache writes them.
fn rows32(miner: &Miner) -> String {
    let mut rows = BTreeMap::new();
    for (&hash, name) in miner.found_class.iter().chain(&miner.found_member) {
        rows.entry(hash).or_insert(name.as_str());
    }
    (rows.iter())
        .map(|(hash, name)| format!("0x{hash:08x}\t{name}\n"))
        .collect()
}

/// Merges the entry names `miner` found into the table under `config` that every verb's names
/// cache reads, then its class and member names, which the metadata reader reads from there.
fn merge_into_config(miner: &Miner, config: &Path) {
    let table = ragepar_names::mined_table(config);
    let folder = table.parent().unwrap_or(config);
    let found = (miner.found64.iter()).map(|(&hash, name)| (hash, name.as_str()));
    // The names cache rewrites the table with the 32-bit rows it holds, so they go in after it.
    if let Err(error) = NameResolver::cache_names(folder, found) {
        tracing::warn!(%error, "could not update the local GTA VI names cache");
    }
    let rows = rows32(miner);
    if rows.is_empty() {
        return;
    }
    if let Err(error) = write_rows(&table, "", &rows) {
        tracing::warn!(%error, "could not add the class and member names to the local GTA VI names");
    }
}

/// Has the metadata reader read the class and member names `hashes mine` merged into the configuration folder.
pub fn read_mined_parser_names() {
    if let Some(config) = or_title::config::config_dir() {
        ragepar_names::use_config_dir(&config);
    }
}

/// The file `out`, written anew with the rows `kept` held before, which the rows found follow.
fn open_rows(out: &Path, kept: &str) -> std::io::Result<BufWriter<File>> {
    if let Some(folder) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder)?;
    }
    let mut file = BufWriter::new(File::create(out)?);
    file.write_all(kept.as_bytes())?;
    if !kept.is_empty() && !kept.ends_with('\n') {
        file.write_all(b"\n")?;
    }
    file.flush()?;
    Ok(file)
}

/// Writes the rows `miner` made since the last write to `out`, and flushes it.
fn flush_rows(miner: &mut Miner, out: &mut dyn Write) -> std::io::Result<()> {
    out.write_all(miner.take_rows().as_bytes())?;
    out.flush()
}

struct Options {
    install: PathBuf,
    out: PathBuf,
    names: Option<PathBuf>,
    keys: Option<PathBuf>,
    exe: Option<PathBuf>,
    listings: Option<PathBuf>,
    range: u32,
    bodies: Cap,
    total: Cap,
    /// The archives whose bodies are read, by their place in walk order from 1; every one where empty.
    chosen: BTreeSet<usize>,
    /// The one named rule `--rule` runs alone.
    rule: Option<&'static named::Rule>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let (mut install, mut out, mut names, mut keys, mut exe) = (None, None, None, None, None);
    let mut listings = None;
    let mut range = DEFAULT_RANGE;
    let mut bodies = Cap::new(DEFAULT_BODIES, CapUnit::Count("bodies"));
    let mut total = Cap::new(0, CapUnit::Count("bodies")).lifted();
    let mut chosen = BTreeSet::new();
    let mut rule = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if let Some(v) = arg.strip_prefix("--max-bodies=") {
            bodies = bodies.parse(BODIES_FLAG, v)?;
            continue;
        }
        if let Some(v) = arg.strip_prefix("--max-total=") {
            total = total.parse(TOTAL_FLAG, v)?;
            continue;
        }
        let mut value = |what: &str| {
            (it.next().map(PathBuf::from)).ok_or_else(|| format!("{arg} needs {what}"))
        };
        match arg.as_str() {
            "--out" => out = Some(value("a file")?),
            "--names" => names = Some(value("a folder")?),
            "--keys" => keys = Some(value("a snapshot file")?),
            "--exe" => exe = Some(value("the executable")?),
            "--listings" => listings = Some(value("a folder")?),
            BODIES_FLAG => {
                let v = value("a count")?;
                bodies = bodies.parse(BODIES_FLAG, &v.to_string_lossy())?;
            }
            ARCHIVE_FLAG => {
                let place = value("a place in walk order")?;
                let place = (place.to_str().and_then(|p| p.parse().ok()))
                    .filter(|n: &usize| *n > 0)
                    .ok_or("--archive needs a place in walk order, from 1")?;
                chosen.insert(place);
            }
            "--rule" => {
                let name = value("a rule's name")?;
                let name = name.to_string_lossy();
                rule = Some(named::rule(&name).ok_or_else(|| {
                    let names: Vec<&str> = named::RULES.iter().map(|r| r.name).collect();
                    format!("no rule {name}: the rules are {}", names.join(", "))
                })?);
            }
            TOTAL_FLAG => {
                let v = value("a count")?;
                total = total.parse(TOTAL_FLAG, &v.to_string_lossy())?;
            }
            "--range" => {
                let count = value("a count")?;
                range = (count
                    .to_str()
                    .and_then(|c| c.parse().ok())
                    .filter(|n| *n > 0))
                .ok_or("--range needs a count")?;
            }
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other if install.is_none() => install = Some(PathBuf::from(other)),
            _ => return Err("give one install".to_string()),
        }
    }
    Ok(Options {
        install: install.ok_or("give an install folder or an archive")?,
        out: out.ok_or("give --out, the file the names are written to")?,
        names,
        keys,
        exe,
        listings,
        range,
        bodies,
        total,
        chosen,
        rule,
    })
}

/// How far the walk reads: the bodies each walk may read of one archive and of the install, the
/// flag Ctrl-C sets, and the count of bodies held at once.
struct Bounds<'a> {
    bodies: Cap,
    total: Cap,
    cancel: &'a Cancel,
    holding: Holding,
    /// The archives whose bodies are read, by their place from 1; every one where empty.
    chosen: BTreeSet<usize>,
}

impl<'a> Bounds<'a> {
    fn new(bodies: Cap, cancel: &'a Cancel) -> Self {
        Self {
            bodies,
            total: Cap::new(0, CapUnit::Count("bodies")).lifted(),
            cancel,
            holding: Holding::default(),
            chosen: BTreeSet::new(),
        }
    }

    /// Whether the bodies of the archive at `at` of the walk, from 0, are read.
    fn reads(&self, at: usize) -> bool {
        self.chosen.is_empty() || self.chosen.contains(&(at + 1))
    }

    /// Whether a walk that has read `read` bodies, `since` of them before this archive, stops.
    fn stops(&self, read: u64, since: u64) -> bool {
        self.cancel.is_set() || self.bodies.reached(read - since) || self.total.reached(read)
    }
}

/// Walks every table of `archives` for its unnamed entries and its schemas' hashes, then again for
/// its bodies' strings, so each string is tried against every unresolved hash as it is read; each
/// walk reads one body at a time and at most as many as `bounds` allows, and the rows found are
/// written to `out` after each archive. How many tables were refused.
fn mine_archives(
    miner: &mut Miner,
    archives: &[PathBuf],
    keys: &GtaViKeys,
    resolver: &NameResolver,
    bounds: &Bounds<'_>,
    out: &mut dyn Write,
) -> std::io::Result<usize> {
    let (mut refused, total) = (0, archives.len());
    let first = miner.archives.len();
    for (i, path) in archives.iter().enumerate() {
        eprintln!("  schemas [{}/{total}] {}", i + 1, path.display());
        let since = miner.schema_bodies;
        let mut short = false;
        // An archive not chosen gives its tables' unnamed rows as targets, and no body.
        let reads = bounds.reads(i);
        walk_archive(path, keys, &mut refused, &mut |file, mount, leaves, at| {
            let entries = &mount.archive.entries;
            miner.place(at, entries);
            miner.add_table(entries, resolver);
            for &at in leaves.iter().filter(|_| reads) {
                let entry = &entries[at];
                if bounds.stops(miner.schema_bodies, since) {
                    short |= bounds.bodies.reached(miner.schema_bodies - since);
                    break;
                }
                if stated_size(mount, entry).is_some_and(|n| n > SCHEMA_BODY) {
                    continue;
                }
                let Some(body) = read_body(&mut *file, mount, entry, keys, &bounds.holding) else {
                    continue;
                };
                miner.schema_bodies += 1;
                if detect_binary_format(&body.bytes) == Some(BinaryFormat::Pso) {
                    miner.schema_targets(&body.bytes);
                }
            }
        });
        let read = miner.schema_bodies - since;
        miner.archives.push(ArchiveRead {
            schema_bodies: read,
            schema_short: short,
            ..ArchiveRead::default()
        });
        eprintln!("  schemas [{}/{total}] {read} bodies read", i + 1);
    }
    for (i, path) in archives.iter().enumerate() {
        if !bounds.reads(i) {
            continue;
        }
        eprintln!("  strings [{}/{total}] {}", i + 1, path.display());
        let (since, rows) = (miner.bodies as u64, miner.rows);
        let mut short = false;
        walk_archive(path, keys, &mut 0, &mut |file, mount, leaves, _| {
            let entries = &mount.archive.entries;
            let named: Vec<String> = (entries.iter())
                .filter_map(|e| resolver.lookup(e.name64).map(str::to_owned))
                .collect();
            let (mut skipped, mut taken) = (0, miner.bodies as u64);
            let holding = &bounds.holding;
            let bodies = leaves.iter().filter_map(|&at| {
                if bounds.stops(taken, since) {
                    short |= bounds.bodies.reached(taken - since);
                    return None;
                }
                let body = read_body(&mut *file, mount, &entries[at], keys, holding);
                skipped += usize::from(body.is_none());
                taken += u64::from(body.is_some());
                body
            });
            miner.mine_table(&named, bodies, Some(keys));
            miner.skipped += skipped;
        });
        flush_rows(miner, out)?;
        let read = &mut miner.archives[first + i];
        read.string_bodies = miner.bodies as u64 - since;
        read.rows = miner.rows - rows;
        read.string_short = short;
        eprintln!(
            "  strings [{}/{total}] {} bodies read, {} names found",
            i + 1,
            read.string_bodies,
            read.rows
        );
    }
    Ok(refused)
}

fn mine(options: &Options) -> Result<Vec<String>, String> {
    let keys = crate::gta6_keys::load(options.keys.as_deref(), options.exe.as_deref())?;
    let resolver = load_resolver(options.names.as_deref());
    let local = match &options.names {
        Some(dir) => Some(ParserNames::load_dir(dir).map_err(|e| e.to_string())?),
        None => None,
    };
    let kept = match std::fs::read_to_string(&options.out) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", options.out.display())),
    };
    let archives = archives(&options.install);
    if archives.is_empty() {
        return Err(format!("no .rpf in {}", options.install.display()));
    }
    if let Some(past) = options.chosen.iter().find(|&&n| n > archives.len()) {
        return Err(format!(
            "{ARCHIVE_FLAG} {past}: {} holds {} archives",
            options.install.display(),
            archives.len()
        ));
    }
    let mut miner = Miner::new();
    miner.keep_rows(&kept);
    let mut seeds32 = Vec::new();
    for names in [local.as_ref(), ragepar_names::installed()]
        .into_iter()
        .flatten()
    {
        for (hash, name) in names.pairs() {
            miner.known32.insert(hash);
            seeds32.push(name.to_string());
        }
    }
    let cancel = super::jobs::on_interrupt();
    let mut bounds = Bounds::new(options.bodies, &cancel);
    bounds.total = options.total;
    bounds.chosen = options.chosen.clone();
    let unwritten = |e: std::io::Error| format!("{}: {e}", options.out.display());
    // The rows are written beside the output as they are found, so a run that stops keeps them
    // there and leaves the output whole; they are joined to it under its lock at the end.
    let mining = options.out.with_extension("mining");
    let mut out = open_rows(&mining, "").map_err(unwritten)?;
    let refused = mine_archives(&mut miner, &archives, &keys, &resolver, &bounds, &mut out)
        .map_err(unwritten)?;
    if let Some(config) = or_title::config::config_dir() {
        miner.mine_vocabulary(&Vocabulary::load(&vocabulary_file(&config)));
    }
    let exe = (options.exe.clone())
        .or_else(|| std::env::var_os(GTA6_EXE_ENV).map(PathBuf::from))
        .or_else(|| first_exe(&options.install));
    if let Some(exe) = exe.as_ref().filter(|_| !cancel.is_set()) {
        miner
            .mine_exe(exe)
            .map_err(|e| format!("{}: {e}", exe.display()))?;
    }
    let listings =
        (options.listings.clone()).or_else(|| std::env::var_os(LISTINGS_ENV).map(PathBuf::from));
    let mut listings_read = None;
    if let Some(folder) = listings.as_ref().filter(|_| !cancel.is_set()) {
        let read =
            (miner.mine_listings(folder)).map_err(|e| format!("{}: {e}", folder.display()))?;
        listings_read = Some(read);
    }
    flush_rows(&mut miner, &mut out).map_err(unwritten)?;
    miner.rules(seeds32, options.range);
    flush_rows(&mut miner, &mut out).map_err(unwritten)?;
    if !cancel.is_set() {
        named::read_said(&mut miner, &archives, &keys, &bounds);
    }
    let rule_lines = miner.named_rules(None, &cancel);
    flush_rows(&mut miner, &mut out).map_err(unwritten)?;
    drop(out);
    let found = miner.rows;
    let rows = std::fs::read_to_string(&mining).map_err(unwritten)?;
    write_rows(&options.out, &kept, &rows).map_err(unwritten)?;
    let _ = std::fs::remove_file(&mining);
    let config = or_title::config::config_dir();
    if let Some(config) = &config {
        merge_into_config(&miner, config);
    }
    let mut lines = miner.lines(refused);
    lines.push(miner.said.line());
    lines.extend(rule_lines);
    if exe.is_none() {
        lines.push(format!(
            "  executable    none read: pass --exe or set {GTA6_EXE_ENV}"
        ));
    }
    lines.push(match (&listings, listings_read) {
        (Some(folder), Some(read)) => {
            format!("  listings      {read} read from {}", folder.display())
        }
        _ => format!("  listings      none read: pass --listings or set {LISTINGS_ENV}"),
    });
    lines.extend(miner.walk_lines(&archives, &options.install, &bounds));
    lines.push(format!(
        "  written       {}: {found} rows found, after the rows it held; no archive is written",
        options.out.display()
    ));
    if let Some(config) = &config {
        lines.push(format!(
            "  merged        {}: what every verb and the metadata reader read with no setting",
            ragepar_names::mined_table(config).display()
        ));
    }
    if cancel.is_set() {
        lines.push(
            "  CANCELLED     the walk stopped short; the rows found before it are written"
                .to_string(),
        );
    }
    Ok(lines)
}

/// `hashes cross`: reads every table of the install for its unnamed entries and names them by the cross products.
fn cross_names(options: &Options) -> Result<Vec<String>, String> {
    let keys = crate::gta6_keys::load(options.keys.as_deref(), options.exe.as_deref())?;
    let resolver = load_resolver(options.names.as_deref());
    let unwritten = |e: std::io::Error| format!("{}: {e}", options.out.display());
    let kept = match std::fs::read_to_string(&options.out) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(unwritten(e)),
    };
    let archives = archives(&options.install);
    if archives.is_empty() {
        return Err(format!("no .rpf in {}", options.install.display()));
    }
    let mut miner = Miner::new();
    miner.keep_rows(&kept);
    let mut refused = 0;
    for path in &archives {
        walk_archive(path, &keys, &mut refused, &mut |_, mount, _, at| {
            let entries = &mount.archive.entries;
            miner.place(at, entries);
            miner.add_table(entries, &resolver);
        });
    }
    let config = or_title::config::config_dir();
    let vocabulary = config
        .as_ref()
        .map(|c| Vocabulary::load(&vocabulary_file(c)));
    let extra: Vec<String> = (vocabulary.iter())
        .flat_map(|v| v.names().map(str::to_string))
        .collect();
    let mut lines = vec![format!(
        "hashes cross: {} tables read, {refused} refused; {} entries unresolved",
        miner.tables,
        miner.entry.len()
    )];
    lines.extend(miner.cross(extra));
    let rows = miner.take_rows();
    write_rows(&options.out, &kept, &rows).map_err(unwritten)?;
    lines.push(format!(
        "  written       {}: {} of {} unresolved names found, after the rows it held; no archive is written",
        options.out.display(),
        miner.found64.len(),
        miner.entry.len()
    ));
    if let Some(config) = &config {
        merge_into_config(&miner, config);
        lines.push(format!(
            "  merged        {}: what every verb and the metadata reader read with no setting",
            ragepar_names::mined_table(config).display()
        ));
    }
    Ok(lines)
}

/// Takes every table of `archives` for its unnamed rows, no body read; how many were refused.
fn read_tables(
    miner: &mut Miner,
    archives: &[PathBuf],
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> usize {
    let mut refused = 0;
    for path in archives {
        walk_archive(path, keys, &mut refused, &mut |_, mount, _, at| {
            let entries = &mount.archive.entries;
            miner.place(at, entries);
            miner.add_table(entries, resolver);
        });
    }
    refused
}

/// `hashes mine --rule`: reads every table, and the bodies `rule` reads, then runs `rule` alone.
fn one_rule(options: &Options, rule: &named::Rule) -> Result<Vec<String>, String> {
    let keys = crate::gta6_keys::load(options.keys.as_deref(), options.exe.as_deref())?;
    let resolver = load_resolver(options.names.as_deref());
    let unwritten = |e: std::io::Error| format!("{}: {e}", options.out.display());
    let kept = match std::fs::read_to_string(&options.out) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(unwritten(e)),
    };
    let archives = archives(&options.install);
    if archives.is_empty() {
        return Err(format!("no .rpf in {}", options.install.display()));
    }
    let mut miner = Miner::new();
    miner.keep_rows(&kept);
    let refused = read_tables(&mut miner, &archives, &keys, &resolver);
    let mut lines = vec![format!(
        "hashes mine --rule {}: {} tables read, {refused} refused; {} entries unresolved",
        rule.name,
        miner.tables,
        miner.entry.len()
    )];
    let cancel = super::jobs::on_interrupt();
    if rule.reads {
        let mut bounds = Bounds::new(options.bodies, &cancel);
        bounds.total = options.total;
        bounds.chosen = options.chosen.clone();
        named::read_said(&mut miner, &archives, &keys, &bounds);
        lines.push(miner.said.line());
    }
    lines.extend(miner.named_rules(Some(rule), &cancel));
    let rows = miner.take_rows();
    write_rows(&options.out, &kept, &rows).map_err(unwritten)?;
    lines.push(format!(
        "  written       {}: {} names found, after the rows it held; no archive is written",
        options.out.display(),
        miner.found64.len()
    ));
    if let Some(config) = or_title::config::config_dir() {
        merge_into_config(&miner, &config);
        lines.push(format!(
            "  merged        {}: what every verb and the metadata reader read with no setting",
            ragepar_names::mined_table(&config).display()
        ));
    }
    Ok(lines)
}

pub(crate) fn run(args: &[String]) -> ExitCode {
    let split = args.split_first().map(|(verb, rest)| (verb.as_str(), rest));
    let Some((verb @ ("mine" | "cross"), rest)) = split else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let usage = if verb == "cross" { CROSS_USAGE } else { USAGE };
    if rest.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{usage}");
        return ExitCode::SUCCESS;
    }
    let options = match parse(rest) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("Error: {e}");
            eprintln!("{usage}");
            return ExitCode::from(2);
        }
    };
    let ran = match (verb, options.rule) {
        ("cross", _) => cross_names(&options),
        (_, Some(rule)) => one_rule(&options, rule),
        _ => mine(&options),
    };
    match ran {
        Ok(lines) => {
            lines.iter().for_each(|line| println!("{line}"));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

// Shared with the `rpf9` tests, which use parts of it this file does not.
#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "rpf9_fixture.rs"]
mod fixture;

#[cfg(test)]
mod tests {
    use super::fixture::{self, Body};
    use super::*;

    fn found<'a>(miner: &'a Miner, path: &str) -> Option<&'a str> {
        miner
            .found64
            .get(&name_hash64(path.as_bytes()))
            .map(String::as_str)
    }

    /// The walk over an archive enciphered under a synthetic key: a parent table whose one named
    /// entry has a numbered sibling and whose document states a name and a path, and a nested table
    /// holding the entry the path names.
    #[test]
    fn a_synthetic_archive_s_unnamed_entries_are_found_by_a_sibling_and_a_stated_string() {
        let keys = fixture::keys();
        let child = fixture::archive(&[("zq/data/levels.xml", Body::Zlib(fixture::pso("zq")))]);
        let parent = fixture::archive(&[
            ("zq/props/crate_01", Body::Zlib(fixture::pso("crate"))),
            ("zq/props/crate_07", Body::Zlib(fixture::pso("crate"))),
            ("zq/props/lamp_post", Body::Zlib(fixture::pso("lamp"))),
            (
                "zq/docs/list",
                Body::Zlib(fixture::pso("lamp_post platform:/zq/data/levels.xml")),
            ),
            ("zq/nested", Body::Nested(child)),
        ]);
        let dir = tempfile::tempdir().expect("a scratch folder");
        std::fs::write(dir.path().join("parent.rpf"), &parent).expect("the archive is written");
        let mut resolver = NameResolver::new();
        resolver.insert(name_hash64(b"zq/props/crate_01"), "zq/props/crate_01");

        let mut miner = Miner::new();
        let cancel = Cancel::new();
        let bounds = Bounds::new(Cap::new(DEFAULT_BODIES, CapUnit::Count("bodies")), &cancel);
        let mut written = Vec::new();
        let refused = mine_archives(
            &mut miner,
            &archives(dir.path()),
            &keys,
            &resolver,
            &bounds,
            &mut written,
        )
        .expect("the rows are written");
        // A name the walk found is written before the rules run.
        let row = format!(
            "0x{:016X}\tzq/data/levels.xml\n",
            name_hash64(b"zq/data/levels.xml")
        );
        let written = String::from_utf8(written).expect("the rows are text");
        assert!(written.contains(&row), "{written}");
        miner.rules(Vec::new(), DEFAULT_RANGE);

        assert_eq!(
            (refused, miner.tables),
            (0, 2),
            "the nested table is walked"
        );
        assert_eq!(miner.entry.len(), 5, "every entry but the named one");
        for path in [
            "zq/props/crate_07",
            "zq/props/lamp_post",
            "zq/data/levels.xml",
        ] {
            assert_eq!(found(&miner, path), Some(path));
        }
        assert_eq!(found(&miner, "zq/docs/list"), None);
        assert_eq!(miner.by.get(&(Space::Entry, Source::Install)), Some(&1));
        assert_eq!(miner.by.get(&(Space::Entry, Source::Rules)), Some(&2));
    }

    /// The smallest archive of the build mined under a ceiling of four bodies: each walk reads at
    /// most four, one at a time. Install-gated.
    #[test]
    fn the_miner_runs_on_the_build_within_its_ceiling() {
        const CEILING: u64 = 4;
        let present = |var: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.exists())
        };
        let snapshot = present(or_io::container::rpf::GTA6_SNAPSHOT_ENV);
        let (Some(snapshot), Some(build)) = (snapshot, present("OPENRAGE_GTA6_BUILD")) else {
            or_test_support::skip_install(
                "hashes mine over a GTA VI build",
                format_args!(
                    "set {} and OPENRAGE_GTA6_BUILD",
                    or_io::container::rpf::GTA6_SNAPSHOT_ENV
                ),
            );
            return;
        };
        let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
        let size = |p: &PathBuf| std::fs::metadata(p).map_or(u64::MAX, |m| m.len());
        let mut smallest = archives(&build);
        smallest.sort_by_key(size);
        smallest.truncate(3);
        assert_eq!(smallest.len(), 3, "the build holds three archives");

        let mut miner = Miner::new();
        let cancel = Cancel::new();
        let bounds = Bounds::new(Cap::at(CEILING, CapUnit::Count("bodies")), &cancel);
        let refused = mine_archives(
            &mut miner,
            &smallest,
            &keys,
            &NameResolver::new(),
            &bounds,
            &mut std::io::sink(),
        )
        .expect("the rows are written");
        assert!(miner.tables > 0, "{refused} tables refused");
        assert_eq!(miner.archives.len(), 3, "a record per archive");
        for read in &miner.archives {
            assert!(read.schema_bodies <= CEILING && read.string_bodies <= CEILING);
        }
        let each: u64 = miner.archives.iter().map(|a| a.string_bodies).sum();
        assert_eq!(
            each, miner.bodies as u64,
            "the archives' bodies add up to the walk's"
        );
        assert!(bounds.holding.peak.get() <= 1, "one body held at a time");
    }

    #[test]
    fn writing_mined_names_preserves_matches_added_after_the_snapshot() {
        let dir = tempfile::tempdir().expect("scratch");
        let out = dir.path().join("resolved-names.tsv");
        let first = "initial/path";
        let later = "concurrent/path";
        let snapshot = format!("0x{:016x}\t{first}\n", name_hash64(first.as_bytes()));
        let latest = format!(
            "{snapshot}0x{:016x}\t{later}\n",
            name_hash64(later.as_bytes())
        );
        std::fs::write(&out, &latest).expect("concurrent cache update");
        write_rows(&out, &snapshot, "").expect("merge mining output");
        assert_eq!(std::fs::read_to_string(out).expect("read"), latest);
    }
}

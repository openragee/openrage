//! The checks over a folder of lifted listings and a folder of compiled programs, on a machine
//! that has them: every input reads, every function does after the passes what it did before,
//! what is written reads back, two runs write the same, and a function lifted from its bytes
//! does what its listing does.
//!
//! Slow tier, by its module in `.config/nextest.toml`. The folders are named by variables and
//! never looked for: without its variable a test records that it skipped and asserts nothing.
//! ⚠ Both folders are game-derived. Nothing of them is written anywhere: a report is counts, and
//! the first words of what went wrong.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use super::*;
use crate::gta5::script::natives::NativeDb;
use crate::gta6::script::class;
use crate::gta6::script::ir::{Const, StoreKind, VmType};
use crate::gta6::script::lift::LiftError;
use crate::gta6::script::opcode::Op;
use crate::gta6::script::program::{FunctionRow, Program};
use crate::gta6::script::project::{self, index};
use crate::gta6::script::reparse::{self, ReparseError};
use crate::gta6::script::{decode, decompile, function_in, lift, print, Pass};

#[path = "exec_members_tests.rs"]
mod members;
#[path = "exec_async_tests.rs"]
mod written;

/// A folder of `*.ysc.cs`.
const LISTINGS: &str = "OPENRAGE_LIFTED_LISTINGS";
/// Parts of file names with commas between, to narrow a run to the inputs that hold one of them.
const ONLY: &str = "OPENRAGE_LIFTED_ONLY";
/// A folder of deciphered compiled programs, flat or one folder an archive.
const PROGRAMS: &str = "OPENRAGE_GTA6_SCRIPTS";
/// The project file of every listing of the folder; without it a listing is checked with its own part alone.
const PROJECT: &str = "OPENRAGE_LIFTED_PROJECT";
/// A file of the differences a run is known to find, a line each as the report writes it up to its second `: `; the run then fails on any other and on any of these it does not find.
const EXPECTED: &str = "OPENRAGE_LIFTED_EXPECTED";

/// A natives list the readable source is written and read back with; without it the text names no native's types.
const NATIVES: &str = "OPENRAGE_LIFTED_NATIVES";

/// The names of the natives list [`NATIVES`] names, else none.
// ⚠ A file named that does not read fails: the run would have read back less than was asked.
fn natives_named() -> Names {
    let Some(path) = std::env::var_os(NATIVES) else {
        return Names::default();
    };
    let bytes = std::fs::read(&path).unwrap_or_else(|why| panic!("{NATIVES}: {why}"));
    let label = path.to_string_lossy().into_owned();
    let list = NativeDb::parse(label, &bytes).unwrap_or_else(|why| panic!("{NATIVES}: {why}"));
    Names {
        natives: Some(list),
        ..Names::default()
    }
}

/// The project [`PROJECT`] names, where it names one.
// ⚠ A file named that does not load fails: the run would have checked with less than was asked.
pub(super) fn whole_project() -> Option<Project> {
    let path = std::env::var_os(PROJECT)?;
    let bytes = std::fs::read(&path).unwrap_or_else(|why| panic!("{PROJECT}: {why}"));
    Some(index::load(&bytes).unwrap_or_else(|why| panic!("{PROJECT}: {why}")))
}

/// Names lists, separated as `PATH` is, that the before/after checks run the passes with: with none, every check runs with no list.
const NAMES: &str = "OPENRAGE_LIFTED_NAMES";

/// The lists [`NAMES`] names, read in order.
// ⚠ A list named that does not read fails: the run would have checked with less than was asked.
fn listed_names() -> Names {
    let mut names = Names::default();
    let Some(paths) = std::env::var_os(NAMES) else {
        return names;
    };
    for path in std::env::split_paths(&paths) {
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|why| panic!("{NAMES}: {}: {why}", path.display()));
        let label = path.display().to_string();
        names
            .read_list(&label, &text)
            .unwrap_or_else(|why| panic!("{NAMES}: {why}"));
    }
    names
}

const WORKERS: usize = 8;
/// One function in this many is also read back as `--profile exact` writes it.
const EXACT_EVERY: usize = 8;
/// The differences the suite that reads text back keeps the words of: the rest are counted.
const SHOWN: usize = 100;
/// The stack of a worker: the reader and the passes recurse on what a listing nests.
const STACK: usize = 256 << 20;

/// The entries of `dir` that `keep` takes.
// ⚠ A variable that names nothing readable fails: every suite would have skipped and passed.
fn entries(var: &str, dir: &Path, keep: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let read = std::fs::read_dir(dir);
    let read = read.unwrap_or_else(|why| panic!("{var} is `{}`: {why}", dir.display()));
    let paths = read.filter_map(Result::ok).map(|entry| entry.path());
    paths.filter(|path| keep(path.as_path())).collect()
}

/// `paths` as a run takes them: those [`ONLY`] narrows it to, the smallest first so that a first failure shows soon.
fn ordered(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let only = std::env::var(ONLY).ok().map(|only| only.to_lowercase());
    let named = |path: &PathBuf| match (&only, path.file_name()) {
        (Some(only), Some(name)) => {
            let name = name.to_string_lossy().to_lowercase();
            only.split(',').any(|part| name.contains(part))
        }
        (Some(_), None) => false,
        (None, _) => true,
    };
    let mut paths: Vec<PathBuf> = paths.into_iter().filter(named).collect();
    paths.sort_by_cached_key(|path| {
        (
            std::fs::metadata(path).map_or(0, |meta| meta.len()),
            path.clone(),
        )
    });
    paths
}

fn is_listing(path: &Path) -> bool {
    path.to_string_lossy().ends_with(".ysc.cs")
}

/// The listings of the folder [`LISTINGS`] names; `None`, recorded as a skip, where it names none.
fn listings(what: &str) -> Option<Vec<PathBuf>> {
    let Some(dir) = std::env::var_os(LISTINGS) else {
        let detail = format!("set {LISTINGS} to a folder of lifted listings");
        or_test_support::skip_corpus(what, detail);
        return None;
    };
    let found = entries(LISTINGS, Path::new(&dir), is_listing);
    assert!(
        !found.is_empty(),
        "{LISTINGS} names a folder with no `.ysc.cs` file"
    );
    Some(ordered(found))
}

/// Every file of the folder [`PROGRAMS`] names and of the folders in it, whatever [`ONLY`] says; `None`, recorded as a skip, where it names none.
fn programs(what: &str) -> Option<Vec<PathBuf>> {
    let Some(dir) = std::env::var_os(PROGRAMS) else {
        let detail = format!("set {PROGRAMS} to a folder of deciphered compiled scripts");
        or_test_support::skip_install(what, detail);
        return None;
    };
    let dir = Path::new(&dir);
    let mut found = entries(PROGRAMS, dir, Path::is_file);
    for archive in entries(PROGRAMS, dir, Path::is_dir) {
        found.extend(entries(PROGRAMS, &archive, Path::is_file));
    }
    assert!(!found.is_empty(), "{PROGRAMS} names a folder with no file");
    Some(found)
}

/// The program a listing states in its head, read from the head alone.
fn program_of(listing: &Path) -> Option<u32> {
    use std::io::Read;
    // The head is the imports, a line each, and a few lines more.
    let mut head = Vec::new();
    let file = std::fs::File::open(listing).ok()?;
    file.take(64 << 10).read_to_end(&mut head).ok()?;
    let head = String::from_utf8_lossy(&head);
    let (_, stated) = head.split_once("[VmProgram(0x")?;
    u32::from_str_radix(stated.get(..8)?, 16).ok()
}

/// What a compiled program and its listing are both named by: the hash, without what each puts round it.
fn stem(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase());
    let name = name.unwrap_or_default();
    let name = name.strip_suffix(".ysc.cs").unwrap_or(&name);
    let bare = name.strip_prefix("0x").or(name.strip_prefix("hash_"));
    bare.unwrap_or(name).to_owned()
}

/// Hands `paths` to the workers and gathers what `work` makes of each, in the order of `paths`.
// ponytail: an input is one worker's work, so the largest listing bounds the wall; hand out
// functions instead when that is what a run waits for.
fn each<T: Send>(paths: &[PathBuf], work: impl Fn(&Path) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let made: Mutex<Vec<(usize, T)>> = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            let worker = std::thread::Builder::new().stack_size(STACK);
            let spawned = worker.spawn_scoped(scope, || loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                let Some(path) = paths.get(n) else {
                    break;
                };
                let one = work(path);
                made.lock().expect("no worker panicked").push((n, one));
            });
            spawned.expect("a worker starts");
        }
    });
    let mut made = made.into_inner().expect("no worker panicked");
    made.sort_by_key(|(n, _)| *n);
    made.into_iter().map(|(_, one)| one).collect()
}

/// `run`, with a panic in it as `None` and not as the end of the suite.
fn caught<T>(run: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).ok()
}

/// Takes from every call of `f` the names a listing's declarations give it, gives a native its handler's address for a hash and a type of the runtime its number for a name: a compiled program states the address and the number alone.
fn by_address(f: &mut cfg::Function) {
    // A type of the runtime has its number with the top bit set; a listing names some of them.
    let numbered = |ty: &mut VmType| {
        if ty.id & 0x8000_0000 != 0 {
            ty.name = format!("type_{:08X}", ty.id);
        }
    };
    let mut known = |e: &mut Expr| {
        // What a listing cannot say: a type's token is to it the float of the token's bits, and a
        // conversion of inferred meaning is nothing at all.
        let said = match &mut *e {
            Expr::Call {
                callee: Callee::Intrinsic { name, ty, .. },
                args,
                ..
            } => match (name.as_str(), ty, args.as_mut_slice()) {
                (decode::TYPE_TOKEN, Some(ty), []) => {
                    let bits = ty.id as i32 as i64 as u64;
                    Some(Expr::Const(Const {
                        bits,
                        kind: Kind::F32,
                    }))
                }
                ("i64_to_i32", _, [x]) => {
                    let x = std::mem::replace(x, Expr::GuidEmpty);
                    Some(Expr::cast(Scalar::I32, x))
                }
                ("u64_to_u32", _, [x]) => {
                    let x = std::mem::replace(x, Expr::GuidEmpty);
                    Some(Expr::cast(Scalar::U32, x))
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(said) = said {
            *e = said;
        }
        let callee = match e {
            Expr::Call { callee, .. } => callee,
            Expr::NewObject(ty) | Expr::VirtualFunctionRef { ty, .. } => return numbered(ty),
            // One instruction pushes 32 bits widened by their sign; a listing writes them as a
            // float where it takes them for one, which leaves the upper half of the cell zero.
            Expr::Const(c) if c.kind == Kind::F32 => {
                c.bits = c.bits as u32 as i32 as i64 as u64;
                return;
            }
            Expr::NewArray { ty, wrapper, .. } => {
                wrapper.clear();
                return numbered(ty);
            }
            _ => return,
        };
        match callee {
            Callee::Native {
                namespace,
                name,
                hash,
                rva,
            } => {
                (*namespace, *hash) = (None, u64::from(*rva));
                name.clear();
            }
            Callee::Local { name, .. } => name.clear(),
            Callee::Import { module, name, .. } => {
                module.clear();
                name.clear();
            }
            Callee::Builtin { path, .. } => path.clear(),
            Callee::Virtual {
                class, method, ty, ..
            } => {
                class.clear();
                method.clear();
                // A slot of a type of the runtime is called by the type's own name in a listing and by its number in a program: neither says which the other means.
                let hashed = ty.len() == 21 && ty.starts_with("type_");
                if !hashed {
                    *ty = "a type of the runtime".to_owned();
                }
            }
            Callee::Intrinsic { wrapper, ty, name } => {
                *wrapper = None;
                // A listing names the two stores of a whole cell into an array each by the other's name: the element types of the arrays say which is which.
                if name == "array_set_ref" {
                    *name = "array_set_u64".to_owned();
                }
                // A listing prints one cast, whatever the mode of the instruction.
                let cast = format!("{}<", decode::CAST);
                if let Some(ty) = name.strip_prefix(&cast) {
                    *name = format!("try_cast<{ty}");
                }
                // The modes past the two a listing can tell apart are printed as the same cast.
                let moded = name
                    .strip_prefix("cast_mode_")
                    .and_then(|rest| rest.split_once('<'));
                let moded = moded.filter(|(mode, _)| mode.bytes().all(|b| b.is_ascii_digit()));
                if let Some(ty) = moded.map(|(_, ty)| ty.to_owned()) {
                    *name = format!("try_cast<{ty}");
                }
                if let Some(ty) = ty {
                    numbered(ty);
                }
            }
        }
    };
    for block in &mut f.cfg.blocks {
        for stmt in &mut block.stmts {
            stmt.each_expr_mut(&mut |top| top.walk_mut(&mut known));
        }
        if let Some(e) = block.term.expr_mut() {
            e.walk_mut(&mut known);
        }
    }
}

/// Why a function was not lifted, its offsets left out, with the kinds of call in it whose cells no table states.
fn refused(program: &Program, project: &Project, row: &FunctionRow, why: &LiftError) -> String {
    let insns = decode::function_in(program, project, row).unwrap_or_default();
    let mut kinds = BTreeSet::new();
    for op in insns.iter().flat_map(|insn| &insn.ops) {
        if let Op::Unsized { callee, .. } = op {
            kinds.insert(match callee {
                Callee::Virtual { .. } => "a slot",
                Callee::Intrinsic { .. } => "an array element",
                Callee::Builtin { .. } => "a builtin",
                _ => "a function",
            });
        }
    }
    let what = match why {
        LiftError::Stack { what, .. } => what.as_str(),
        LiftError::Disasm(_) => "an instruction does not decode",
    };
    format!("not lifted: {what}; calls of unstated cells: {kinds:?}")
}

/// Where the debug forms of two things first part, as the names of the variants and fields round that place.
// ⚠ Only words a `{`, `(` or `:` follows are kept, which are the code's own: no name and no value of the corpus.
fn parting(a: &impl std::fmt::Debug, b: &impl std::fmt::Debug) -> String {
    let (a, b) = (format!("{a:?}"), format!("{b:?}"));
    let same = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    // The debug form of a string keeps its letters, which may be of several bytes.
    let whole = |n: &usize| a.is_char_boundary(*n) && b.is_char_boundary(*n);
    let same = (0..=same).rev().find(whole).unwrap_or(0);
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    // The words before the place, each with what follows it.
    let mut context: Vec<&str> = Vec::new();
    let mut rest = &a[..same.min(a.len())];
    while let Some(start) = rest.find(word) {
        let tail = &rest[start..];
        let len = tail.find(|c| !word(c)).unwrap_or(tail.len());
        let after = tail[len..].trim_start();
        if after.starts_with(['{', '(', ':']) && !tail.starts_with(|c: char| c.is_ascii_digit()) {
            context.push(&tail[..len]);
        }
        rest = &tail[len..];
    }
    let last: Vec<&str> = context.iter().rev().take(3).rev().copied().collect();
    // The variant each side has at the place, where a variant is what differs.
    let variant = |text: &str| -> String {
        let from = text[..same.min(text.len())]
            .rfind(|c| !word(c))
            .map_or(0, |n| n + 1);
        let tail = &text[from..];
        let name = &tail[..tail.find(|c| !word(c)).unwrap_or(tail.len())];
        match name.starts_with(|c: char| c.is_ascii_uppercase()) {
            true => name.to_owned(),
            false => "a value".to_owned(),
        }
    };
    format!("{} | {} / {}", last.join(" > "), variant(&a), variant(&b))
}

/// The comparison that holds exactly where `op` does not.
fn opposite(op: BinOp) -> BinOp {
    match op {
        BinOp::Eq => BinOp::Ne,
        BinOp::Ne => BinOp::Eq,
        BinOp::Lt => BinOp::Ge,
        BinOp::Ge => BinOp::Lt,
        BinOp::Le => BinOp::Gt,
        _ => BinOp::Le,
    }
}

/// The sense of a test: the comparison it comes down to, where it is one, else whether it holds where what it tests is zero.
fn sense(cond: &Expr) -> (Option<BinOp>, bool) {
    let truth = |e: &Expr| {
        let mut e = e;
        while let Expr::Cast { e: inner, .. } = e {
            e = &**inner;
        }
        match e {
            Expr::Truth(_) | Expr::Unary { op: UnOp::Not, .. } => true,
            Expr::Binary { op, .. } => op.is_logical(),
            _ => false,
        }
    };
    let (mut e, mut not) = (cond, false);
    loop {
        match e {
            Expr::Truth(inner) | Expr::Cast { e: inner, .. } => e = &**inner,
            Expr::Unary {
                op: UnOp::Not,
                e: inner,
            } => {
                not = !not;
                e = &**inner;
            }
            // A truth held against zero is the truth, or its opposite.
            Expr::Binary {
                op: op @ (BinOp::Eq | BinOp::Ne),
                l,
                r,
                ..
            } if matches!(&**r, Expr::Const(c) if c.bits == 0) && truth(l) => {
                not ^= *op == BinOp::Eq;
                e = &**l;
            }
            Expr::Binary { op, .. } if op.is_comparison() => {
                let op = if not { opposite(*op) } else { *op };
                return (Some(op), false);
            }
            _ => return (None, not),
        }
    }
}

/// The sense of the test a block ends in, and the offsets of the two blocks it goes to.
type End = ((Option<BinOp>, bool), u32, u32);

/// The blocks, by their offsets, at whose end the two forms of one flat function test the same thing the other way round, and the branches held against each other.
// ⚠ Needs no run: a branch no seed reaches is read here too. Turned is the same two targets
// under opposite tests, or one test with its targets exchanged.
fn turned(lifted: &cfg::Function, read: &cfg::Function) -> (Vec<u32>, u64) {
    let ends = |f: &cfg::Function| {
        let offset = |block: usize| f.cfg.blocks.get(block).and_then(|b| b.at);
        let mut ends: BTreeMap<u32, End> = BTreeMap::new();
        for block in &f.cfg.blocks {
            let (Some(at), Terminator::Branch { cond, then, els }) = (block.at, &block.term) else {
                continue;
            };
            if let (Some(then), Some(els)) = (offset(*then), offset(*els)) {
                ends.insert(at, (sense(cond), then, els));
            }
        }
        ends
    };
    let (ours, theirs) = (ends(lifted), ends(read));
    let (mut found, mut held) = (Vec::new(), 0);
    for (at, (test, then, els)) in &ours {
        let Some((other, their_then, their_els)) = theirs.get(at) else {
            continue;
        };
        held += 1;
        let same_way = (then, els) == (their_then, their_els);
        let other_way = (then, els) == (their_els, their_then) && then != els;
        let against = match (test, other) {
            ((Some(a), _), (Some(b), _)) => *b == opposite(*a),
            ((None, not), (None, their_not)) => not != their_not,
            _ => false,
        };
        if (test == other && other_way) || (against && same_way) {
            found.push(*at);
        }
    }
    (found, held)
}

/// Where two forms of one function first part.
fn cause(lifted: &cfg::Function, read: &cfg::Function) -> String {
    // The types the instructions name are what no listing states.
    let mut head = lifted.head.clone();
    head.value_types.clear();
    if head != read.head {
        return format!("head: {}", parting(&head, &read.head));
    }
    if lifted.cfg.blocks.len() != read.cfg.blocks.len() {
        return "the count of blocks".to_owned();
    }
    for (a, b) in lifted.cfg.blocks.iter().zip(&read.cfg.blocks) {
        if let Some((s, t)) = a.stmts.iter().zip(&b.stmts).find(|(s, t)| s != t) {
            return format!("statement: {}", parting(s, t));
        }
        if a.stmts.len() != b.stmts.len() {
            return "the count of statements of a block".to_owned();
        }
        if a.term != b.term {
            return format!("end of a block: {}", parting(&a.term, &b.term));
        }
        if a.at != b.at {
            return "the offset of a block".to_owned();
        }
    }
    "nothing".to_owned()
}

/// Counts by what they count, and the first words on each thing that went wrong.
#[derive(Default)]
struct Found {
    counts: BTreeMap<&'static str, u64>,
    /// Where a lifted function and its listing's first part, by [`cause`].
    causes: BTreeMap<String, u64>,
    wrong: Vec<String>,
    /// Where something was counted that fails nothing, the first of each kind: a finding to read.
    noted: Vec<String>,
}

/// The places of what fails nothing that a report keeps the words of.
const NOTED: usize = 40;

impl Found {
    fn count(&mut self, what: &'static str, n: u64) {
        *self.counts.entry(what).or_default() += n;
    }

    /// Counts what fails nothing at `at`, and keeps where, while few are kept.
    fn note(&mut self, what: &'static str, at: &str) {
        self.count(what, 1);
        if self.noted.len() < NOTED {
            self.noted.push(format!("{what}: {at}"));
        }
    }

    /// Notes what went wrong at `at`, cut short: the rest of a failure is cells of the corpus.
    fn wrong(&mut self, what: &'static str, at: &str, why: &str) {
        self.count(what, 1);
        let why: String = why.chars().take(160).collect();
        self.wrong.push(format!("{what}: {at}: {why}"));
    }

    /// Takes what the before/after check of the function at `at` came to; a difference is counted under the pass it names.
    fn checked(&mut self, at: &str, checked: Option<Result<Checked, String>>) {
        match checked {
            Some(Ok(done)) if done.skipped => self.count("functions not run", 1),
            Some(Ok(done)) => {
                self.count("functions compared", 1);
                self.count("seeds run", done.seeds.into());
                self.count("blocks entered", done.reached.into());
                self.count("blocks", done.blocks.into());
                // What entered them, and what stands before those none did.
                for (by, entered) in Turned::ALL.into_iter().zip(done.entered) {
                    self.count(by.label(), entered.into());
                }
                for (before, left) in inputs::LEFT.into_iter().zip(done.left) {
                    self.count(before, left.into());
                }
                self.count("parameter cells stated 32 bits", done.stated_low.into());
                if done.read_high {
                    self.note(
                        "functions whose parameter stated 32 bits is read for more",
                        at,
                    );
                }
            }
            Some(Err(why)) => {
                let first = why.split(',').next().unwrap_or("");
                // A proof of the project the function's own code denies, by its kind.
                let proof = PROOFS.into_iter().find(|kind| *kind == first);
                let what = match (Pass::from_name(first), proof) {
                    (Some(pass), _) => pass.name(),
                    (None, Some(kind)) => kind,
                    (None, None) => "differs",
                };
                self.wrong(what, at, &why);
            }
            None => self.wrong("panics", at, "a pass or the oracle panicked"),
        }
    }

    /// Takes what reading the text of the function at `at` back came to: `None` for a panic, `Some(None)` for a function that does not lower.
    fn read_back(&mut self, at: &str, read: Option<Option<Result<(), ReparseError>>>) {
        match read {
            Some(Some(Ok(()))) => self.count("functions that read back", 1),
            Some(Some(Err(ReparseError::Differs {
                text, held, form, ..
            }))) => {
                // By the form first, so that what a cut list of differences leaves out stays counted by what it is.
                let why = format!("{form}: the text says `{text}`, the function holds `{held}`");
                self.wrong("functions that read back as another", at, &why);
                *self
                    .causes
                    .entry(format!("read back as another: {form}"))
                    .or_default() += 1;
            }
            // ⚠ Counted and compared by nothing: the bound is what one function may take of memory.
            Some(Some(Err(ReparseError::TooLarge { .. }))) => {
                self.count("functions too large to read back", 1);
            }
            // ⚠ Counted by the form, and compared no further than it.
            Some(Some(Err(ReparseError::Unread { form, .. }))) => {
                self.count("functions with a form not read back yet", 1);
                *self
                    .causes
                    .entry(format!("a form not read back: {form}"))
                    .or_default() += 1;
            }
            Some(Some(Err(why))) => self.wrong("functions not read", at, &why.to_string()),
            Some(None) => self.wrong("functions not decompiled", at, "does not lower"),
            None => self.wrong("panics", at, "a pass, the printer or the reader panicked"),
        }
    }

    /// Keeps the words of the first `most` things that went wrong and counts the rest, which stay counted by what they are.
    fn keep(&mut self, most: usize) {
        let more = self.wrong.len().saturating_sub(most);
        if more > 0 {
            self.wrong.truncate(most);
            self.count("differences counted and not shown", more as u64);
        }
    }

    fn all(parts: impl IntoIterator<Item = Found>) -> Found {
        let mut all = Found::default();
        for part in parts {
            for (what, n) in part.counts {
                all.count(what, n);
            }
            for (cause, n) in part.causes {
                *all.causes.entry(cause).or_default() += n;
            }
            all.wrong.extend(part.wrong);
            let room = NOTED.saturating_sub(all.noted.len());
            all.noted.extend(part.noted.into_iter().take(room));
        }
        all
    }

    fn report(&self, label: &str) {
        eprintln!("{label}: {:?}", self.counts);
        let mut causes: Vec<(&String, &u64)> = self.causes.iter().collect();
        causes.sort_by_key(|(cause, n)| (std::cmp::Reverse(**n), *cause));
        for (cause, n) in causes.into_iter().take(60) {
            eprintln!("{label}: parts at {cause}: {n}");
        }
        for wrong in self.wrong.iter().take(400) {
            eprintln!("{label}: {wrong}");
        }
        for noted in &self.noted {
            eprintln!("{label}: noted, failing nothing: {noted}");
        }
    }

    /// Whether what went wrong is what the file [`EXPECTED`] names says a run finds: nothing, where no file is named.
    // ⚠ A difference is known by what it is and where: `what: file: function`, never by the cells of the corpus that follow.
    fn as_expected(&self, label: &str) -> bool {
        let place = |line: &str| -> String {
            let mut parts = line.splitn(4, ": ");
            let known: Vec<&str> = parts.by_ref().take(3).collect();
            known.join(": ")
        };
        let found: BTreeSet<String> = self.wrong.iter().map(|line| place(line)).collect();
        let expected: BTreeSet<String> = match std::env::var_os(EXPECTED) {
            Some(path) => {
                let text = std::fs::read_to_string(&path);
                let text = text.unwrap_or_else(|why| panic!("{EXPECTED}: {why}"));
                text.lines().map(place).filter(|l| !l.is_empty()).collect()
            }
            None => BTreeSet::new(),
        };
        for new in found.difference(&expected) {
            eprintln!("{label}: not expected: {new}");
        }
        for gone in expected.difference(&found) {
            eprintln!("{label}: expected and not found: {gone}");
        }
        eprintln!(
            "{label}: {} difference(s) found, {} expected",
            found.len(),
            expected.len()
        );
        found == expected
    }
}

/// Holds the two functions an `async` method gives back to the kick-off and the step function it was made of, each as the passes left it.
fn given_back(
    join: &passes::async_await::Join,
    finished: &[tree::Function],
    project: &Project,
) -> Result<(), String> {
    let (kick, step) = join
        .parts()
        .ok_or("the method does not go back into two functions")?;
    for (part, was) in [(kick, &finished[join.kick]), (step, &finished[join.step])] {
        let name = part.head.name.clone();
        let part =
            cfg::lower(part).map_err(|e| format!("{name} given back does not lower: {e}"))?;
        let was = cfg::lower(was.clone()).map_err(|e| format!("{name} does not lower: {e}"))?;
        agree(&part, &was, Limits::CORPUS, project).map_err(|why| format!("{name}: {why}"))?;
    }
    Ok(())
}

#[test]
fn every_function_of_every_listing_does_what_it_did() {
    let what = "the before/after check over a folder of lifted listings";
    let Some(paths) = listings(what) else {
        return;
    };
    let names = listed_names();
    let whole = whole_project();
    let found = each(&paths, |path| {
        let (mut first, mut every) = (Found::default(), Found::default());
        let text = std::fs::read_to_string(path).expect("the listing is text");
        let stem = stem(path);
        let listing = match Listing::open(&text) {
            Ok(listing) => listing,
            Err(why) => {
                first.wrong("listings refused", &stem, &format!("line {}", why.line()));
                return (first, every);
            }
        };
        // What the passes of the source level know of the program: the project named, else its own part of one.
        let own = match &whole {
            Some(_) => None,
            None => {
                let part = index::of_listing(&text).map(|part| index::merge(vec![part]));
                if part.is_err() {
                    every.count("listings with no project", 1);
                }
                Some(part.unwrap_or_default())
            }
        };
        let project = whole.as_ref().or(own.as_ref()).unwrap_or(Project::empty());
        let all = Context::new(&names, project, Options::default());
        let mut finished = Vec::new();
        for f in listing.functions() {
            let f = match f {
                Ok(f) => f,
                Err(why) => {
                    first.wrong("listings refused", &stem, &format!("line {}", why.line()));
                    break;
                }
            };
            let at = format!("{stem}: {}", f.head.name);
            let again = f.clone();
            if let Some(Ok(done)) = caught(|| function_in(f.clone(), &all, &mut Stats::default())) {
                finished.push(done);
            }
            let four = Context::baseline(&names);
            first.checked(&at, caught(|| check_in(f, &four, Limits::CORPUS)));
            every.checked(&at, caught(|| check_in(again, &all, Limits::CORPUS)));
        }
        for join in passes::async_await::joins(&finished, &all) {
            let at = format!("{stem}: {}", join.whole.head.name);
            every.count("async methods joined", 1);
            match caught(|| given_back(&join, &finished, project)) {
                Some(Ok(())) => every.count("async methods given back as their two functions", 1),
                Some(Err(why)) => every.wrong("join", &at, &why),
                None => every.wrong("panics", &at, "the join's way back or the oracle panicked"),
            }
        }
        let imports = listing.imports.clone();
        written::given_back(&stem, listing.program, imports, &finished, &all, &mut every);
        (first, every)
    });
    let (first, every): (Vec<Found>, Vec<Found>) = found.into_iter().unzip();
    let (first, every) = (Found::all(first), Found::all(every));
    eprintln!("ORACLE: {} listing(s)", paths.len());
    first.report("ORACLE, the four first passes");
    every.report("ORACLE, every pass");
    assert!(first.wrong.is_empty() && every.wrong.is_empty());
}

/// The tallies of the addresses of locals handed to a function, by what the callee reaches against what the passes take it to reach.
const REACHED: [&str; 4] = [
    "addresses whose callee reaches no further than the passes take it to",
    "addresses whose callee reaches further than the passes take it to",
    "addresses whose callee reaches without bound",
    "addresses whose callee the project holds no reach of",
];

/// Holds each address of a local that `f` hands to a function against what the callee reaches: what the passes take it to reach is the local alone where it is proved one cell wide, else every local up to the next one so proved.
fn reached_sites(f: &mut cfg::Function, project: &Project, found: &mut Found, at: &str) {
    passes::values::widths(f);
    let singles: BTreeSet<u32> = (f.head.vars.iter())
        .filter_map(|(var, info)| match var {
            Var::Local(n) if info.single => Some(*n),
            _ => None,
        })
        .collect();
    let frame = f.head.locals;
    let taken = |start: u32| -> u64 {
        let end = match singles.contains(&start) {
            true => start.saturating_add(1),
            false => singles
                .range(start.saturating_add(1)..)
                .next()
                .copied()
                .unwrap_or(frame),
        };
        u64::from(end.clamp(start, frame.max(start)) - start) * 8
    };
    let head = f.head.clone();
    let mut sites: Vec<(u64, Option<u32>)> = Vec::new();
    let mut note = |top: &Expr| {
        top.walk(&mut |e| {
            let Expr::Call { callee, args, .. } = e else {
                return;
            };
            let Some(to) = project::signatures::key_of(head.program, callee) else {
                return;
            };
            let mut cell = Some(0u32);
            for arg in args {
                if let (
                    Some(n),
                    Expr::AddrOf {
                        var: Var::Local(k),
                        cell: c,
                    },
                ) = (cell, arg)
                {
                    let start = k.saturating_add(*c);
                    sites.push((taken(start), project.reach(to, n)));
                }
                cell = cell
                    .zip(print::cells_of(arg, &head))
                    .and_then(|(a, b)| a.checked_add(b));
            }
        });
    };
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            stmt.each_expr(&mut note);
        }
        if let Some(e) = block.term.expr() {
            note(e);
        }
    }
    for (assumed, reach) in sites {
        let tally = match reach {
            None => 3,
            Some(project::reach::UNBOUNDED) => 2,
            Some(bytes) if u64::from(bytes) <= assumed => 0,
            Some(bytes) => {
                let why = format!("reaches {bytes} bytes where the passes take {assumed}");
                found.wrong("addresses past what the passes take", at, &why);
                1
            }
        };
        found.count(REACHED[tally], 1);
    }
}

#[test]
fn every_address_of_a_local_handed_to_a_function_reaches_no_further_than_the_passes_take_it() {
    let what =
        "the reach of every address of a local a listing hands to a function, against the project";
    let Some(paths) = listings(what) else {
        return;
    };
    let Some(project) = whole_project() else {
        or_test_support::skip_corpus(what, format!("set {PROJECT} to the project of the folder"));
        return;
    };
    let found = each(&paths, |path| {
        let mut found = Found::default();
        let text = std::fs::read_to_string(path).expect("the listing is text");
        let stem = stem(path);
        let Ok(listing) = Listing::open(&text) else {
            found.count("listings refused", 1);
            return found;
        };
        for f in listing.functions() {
            let Ok(f) = f else {
                found.count("listings refused", 1);
                break;
            };
            let at = format!("{stem}: {}", f.head.name);
            if let Ok(mut lowered) = cfg::lower(f) {
                reached_sites(&mut lowered, &project, &mut found, &at);
            }
        }
        found
    });
    let found = Found::all(found);
    eprintln!("REACH: {} listing(s)", paths.len());
    found.report("REACH");
}

/// What the code of one function refers to: functions and types by name, and the slots it calls through on a type.
#[derive(Default)]
pub(super) struct Referred {
    pub functions: BTreeSet<FunctionKey>,
    pub types: BTreeSet<TypeKey>,
    pub slots: BTreeSet<(TypeKey, u32)>,
}

/// What the code of `f` refers to: a call by import, a function reference, a call through a slot and the function it resolves to, a type made, cast to or held through.
pub(super) fn referred(f: &cfg::Function, project: &Project) -> Referred {
    let mut found = Referred::default();
    let mut named: Vec<(Option<TypeKey>, Option<u32>)> = Vec::new();
    let mut note = |top: &Expr| {
        top.walk(&mut |e| match e {
            Expr::Call { callee, .. } => match callee {
                Callee::Import { program, at, .. } => {
                    found.functions.insert(FunctionKey::new(*program, *at));
                }
                Callee::Virtual { ty, slot, .. } => named.push((TypeKey::of_name(ty), Some(*slot))),
                Callee::Intrinsic { ty: Some(ty), .. } => named.push((TypeKey::of(ty), None)),
                _ => {}
            },
            Expr::FunctionRef { program, at } => {
                found.functions.insert(FunctionKey::new(*program, *at));
            }
            Expr::VirtualFunctionRef { ty, slot, .. } => named.push((TypeKey::of(ty), Some(*slot))),
            Expr::NewObject(ty) | Expr::NewArray { ty, .. } => named.push((TypeKey::of(ty), None)),
            _ => {}
        });
    };
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            stmt.each_expr(&mut note);
        }
        if let Some(e) = block.term.expr() {
            note(e);
        }
    }
    for (ty, slot) in named {
        let Some(ty) = ty.filter(|ty| ty.builtin().is_none()) else {
            continue;
        };
        found.types.insert(ty);
        if let Some(slot) = slot {
            found.slots.insert((ty, slot));
            found.functions.extend(project.slot(ty, slot));
        }
    }
    found
}

/// Holds what the code of `f` refers to in other programs to what the project says other programs refer to, and gives the slots it calls through.
fn held_outside(
    f: &cfg::Function,
    project: &Project,
    found: &mut Found,
    at: &str,
) -> BTreeSet<(TypeKey, u32)> {
    let own = f.head.program;
    let referred = referred(f, project);
    for key in referred.functions.iter().filter(|key| key.program() != own) {
        match project.reached_from_outside(*key) {
            true => found.count("functions of another program referred to, held", 1),
            false => {
                let why = format!(
                    "refers to func_{:06X} of program {:08X}, which the project says no other program reaches",
                    key.at(),
                    key.program()
                );
                found.wrong("references the project denies", at, &why);
            }
        }
    }
    let home = |ty: &TypeKey| project.types.get(ty).map(|facts| facts.home);
    for ty in &referred.types {
        if home(ty).is_none_or(|home| home == own) {
            continue;
        }
        match project.type_named_outside(*ty) {
            true => found.count("types of another program named, held", 1),
            false => {
                let why = format!("names {ty}, which the project says no other program names");
                found.wrong("references the project denies", at, &why);
            }
        }
    }
    referred.slots
}

/// Holds the lines of types to what the project says other programs refer to: a base or an interface of another program's is named by the program whose type derives from it, and a function a type fills a slot with is reached from every program that calls through that slot on the type or a base of it.
// ⚠ `sites` are the slots each program's code calls through, by program: a function a call may
// run there is reached from that program whether or not an object of its type ever gets there.
fn lines_outside(
    project: &Project,
    sites: &BTreeMap<(TypeKey, u32), BTreeSet<u32>>,
    found: &mut Found,
) {
    for (ty, facts) in &project.types {
        let mut line = vec![*ty];
        let mut base = facts.base;
        for _ in 0..BASES {
            let Some(at) = base else {
                break;
            };
            line.push(at);
            base = project.types.get(&at).and_then(|facts| facts.base);
        }
        let at = format!("{ty}");
        let mut above: Vec<TypeKey> = line.iter().skip(1).copied().collect();
        above.extend(facts.interfaces.iter().copied());
        for ancestor in above {
            let theirs = project.types.get(&ancestor).map(|facts| facts.home);
            if theirs.is_none_or(|home| home == facts.home) || ancestor.builtin().is_some() {
                continue;
            }
            if !project.type_named_outside(ancestor) {
                let why = format!(
                    "derives from {ancestor}, which the project says no other program names"
                );
                found.wrong("references the project denies", &at, &why);
            }
        }
        // ⚠ Down the line of bases only: an interface numbers its slots apart from its implementors'.
        for (slot, function) in &facts.slots {
            let callers = line
                .iter()
                .filter_map(|above| sites.get(&(*above, *slot)))
                .flatten();
            if callers
                .copied()
                .all(|program| program == function.program())
            {
                continue;
            }
            match project.reached_from_outside(*function) {
                true => found.count(
                    "functions a slot of another program's call may run, held",
                    1,
                ),
                false => {
                    let why = format!(
                        "fills slot {slot} with func_{:06X} of program {:08X}, which another program calls through and the project says no other program reaches",
                        function.at(),
                        function.program()
                    );
                    found.wrong("references the project denies", &at, &why);
                }
            }
        }
    }
}

#[test]
fn every_reference_to_another_program_is_one_the_project_says_another_program_makes() {
    let what = "the references across programs of a folder of lifted listings, against the project";
    let Some(paths) = listings(what) else {
        return;
    };
    let Some(project) = whole_project() else {
        or_test_support::skip_corpus(what, format!("set {PROJECT} to the project of the folder"));
        return;
    };
    let found = each(&paths, |path| {
        let mut found = Found::default();
        let mut sites: BTreeSet<((TypeKey, u32), u32)> = BTreeSet::new();
        let text = std::fs::read_to_string(path).expect("the listing is text");
        let stem = stem(path);
        let Ok(listing) = Listing::open(&text) else {
            found.wrong("listings refused", &stem, "does not open");
            return (found, sites);
        };
        for f in listing.functions() {
            let Ok(f) = f else {
                found.wrong("listings refused", &stem, "a function does not read");
                break;
            };
            let at = format!("{stem}: {}", f.head.name);
            if let Ok(lowered) = cfg::lower(f) {
                let program = lowered.head.program;
                for site in held_outside(&lowered, &project, &mut found, &at) {
                    sites.insert((site, program));
                }
            }
        }
        found.keep(SHOWN);
        (found, sites)
    });
    let mut by_site: BTreeMap<(TypeKey, u32), BTreeSet<u32>> = BTreeMap::new();
    let mut parts = Vec::with_capacity(found.len());
    for (part, sites) in found {
        parts.push(part);
        for (site, program) in sites {
            by_site.entry(site).or_default().insert(program);
        }
    }
    let mut found = Found::all(parts);
    lines_outside(&project, &by_site, &mut found);
    found.keep(SHOWN);
    eprintln!("OUTSIDE: {} listing(s)", paths.len());
    found.report("OUTSIDE");
    assert!(found.wrong.is_empty());
}

/// The parameter cells `f` assigns, or takes the address of, and every cell from the lowest whose address it takes on: none holds for certain what a call handed.
fn changed(f: &cfg::Function) -> BTreeSet<u32> {
    let mut changed = BTreeSet::new();
    let mut lowest: Option<u32> = None;
    let mut note = |e: &Expr| {
        if let Expr::AddrOf {
            var: Var::Param(n), ..
        } = e
        {
            changed.insert(*n);
            lowest = Some(lowest.map_or(*n, |low| low.min(*n)));
        }
    };
    let mut assigned = BTreeSet::new();
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            for target in stmt.targets() {
                if let Var::Param(n) = target {
                    assigned.insert(*n);
                }
            }
            stmt.each_expr(&mut |top| top.walk(&mut note));
        }
        if let Some(e) = block.term.expr() {
            e.walk(&mut note);
        }
    }
    changed.extend(assigned);
    if let Some(low) = lowest {
        changed.extend(low..f.head.params.max(low));
    }
    changed
}

/// What [`Handed::fits`] finds of an object and a type.
enum Fit {
    Held,
    /// The code proves no more than a type some objects under which are of it.
    Open,
    Not,
}

/// Whether `e`, under the readings that hand on its whole cell, is an object made there, of its own type and no other.
fn exact(e: &Expr) -> bool {
    let mut at = e;
    for _ in 0..16 {
        match at {
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => at = &**inner,
            Expr::NewObject(_) => return true,
            _ => return false,
        }
    }
    false
}

/// The bits of a constant `e` is, under the readings that hand on its whole cell.
fn constant(e: &Expr) -> Option<u64> {
    let mut at = e;
    for _ in 0..16 {
        match at {
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => at = &**inner,
            Expr::Const(c) => return Some(c.bits),
            _ => return None,
        }
    }
    None
}

/// The base an address is moved from by constants, and the offset that makes with `offset`; `None` where it is moved by what is no constant.
fn folded(addr: &Expr, offset: u32) -> Option<(&Expr, u32)> {
    let (mut addr, mut offset) = (addr, offset);
    for _ in 0..16 {
        let Expr::ByteOffset {
            addr: inner,
            offset: by,
        } = addr
        else {
            return Some((addr, offset));
        };
        let Expr::Const(c) = &**by else {
            return None;
        };
        offset = offset.checked_add(u32::try_from(c.bits).ok()?)?;
        addr = &**inner;
    }
    None
}

/// Whether `kind` is one the rounds type a cell or a result with by what every way in hands it.
fn plain_kind(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Bool
            | Kind::I8
            | Kind::U8
            | Kind::I16
            | Kind::U16
            | Kind::I32
            | Kind::U32
            | Kind::Hash
            | Kind::F32
    )
}

/// Whether a cell of these bits is one a value of `kind` widens to.
fn bits_fit(bits: u64, kind: &Kind) -> bool {
    let signed = bits as i64;
    let within = |least: i64, most: i64| least <= signed && signed <= most;
    match kind {
        Kind::Bool => bits <= 1,
        Kind::I8 => within(i8::MIN.into(), i8::MAX.into()),
        Kind::U8 => bits <= u8::MAX.into(),
        Kind::I16 => within(i16::MIN.into(), i16::MAX.into()),
        Kind::U16 => bits <= u16::MAX.into(),
        Kind::I32 => within(i32::MIN.into(), i32::MAX.into()),
        Kind::U32 | Kind::Hash | Kind::F32 => bits <= u32::MAX.into(),
        _ => true,
    }
}

/// The parameter cells a project types by what every call hands them, and the ways the code of the listings shows into each such function.
// ⚠ Read off the code apart from the proof: what the check takes an argument to be is only what
// makes it, a few forms, so a cell it cannot say of is passed over, never held.
struct Handed<'a> {
    project: &'a Project,
    /// What a call through a slot runs, as the compiled programs' own tables say; `None` where no folder of them is named.
    dispatch: Option<&'a Dispatch>,
    /// The offsets reference stores through a base the check types nothing of write at.
    unresolved: Mutex<BTreeSet<u32>>,
}

impl Handed<'_> {
    /// The object type the parameter cell `cell` of `key` is, where the project types it by the calls.
    fn typed(&self, key: &FunctionKey, cell: u32) -> Option<TypeKey> {
        if !self.project.handed.get(key)?.contains(&cell) {
            return None;
        }
        let held = self.project.signatures.get(key)?;
        let param = held
            .params
            .get(project::signatures::param_at(held, cell)?)?;
        match &param.kind {
            Kind::Object(name) => TypeKey::of_name(name),
            _ => None,
        }
    }

    /// The plain kind the parameter cell `cell` of `key` is, where the project types it so by the calls, and not on a natives list's word.
    fn plain(&self, key: &FunctionKey, cell: u32) -> Option<Kind> {
        if !self.project.handed.get(key)?.contains(&cell) {
            return None;
        }
        let stated = self.project.stated.cells.get(key);
        let held = self.project.signatures.get(key)?;
        let param = held
            .params
            .get(project::signatures::param_at(held, cell)?)?;
        let listed = stated.is_some_and(|cells| cells.contains(&cell));
        (plain_kind(&param.kind) && !listed).then(|| param.kind.clone())
    }

    /// What shows that `e`, a value `f` hands or hands back where the project says `want`, is of another kind: `None` where its form is of it, or says nothing.
    // ⚠ Read off the form apart from the proof, a few forms: one it cannot say of is passed over.
    fn unlike(
        &self,
        f: &cfg::Function,
        changed: &BTreeSet<u32>,
        e: &Expr,
        want: &Kind,
    ) -> Option<String> {
        let mut e = e;
        while let Expr::Sugar { e: inner, .. }
        | Expr::Cast {
            to: Scalar::I64 | Scalar::U64,
            e: inner,
        } = e
        {
            e = inner;
        }
        let kind = match e {
            Expr::Const(c) => {
                return (!bits_fit(c.bits, want)).then(|| format!("the constant {:#X}", c.bits))
            }
            Expr::Truth(_) => Kind::Bool,
            Expr::Binary { op, .. } if op.is_logical() => Kind::Bool,
            Expr::Binary { at, .. } => at.clone(),
            Expr::Load {
                ty: Scalar::I64 | Scalar::U64,
                ..
            } => return Some("a whole cell loaded".to_owned()),
            Expr::Load { ty, .. } | Expr::Cast { to: ty, .. } => {
                let wide = ty.kind();
                let fits = wide == *want || passes::types::widens(&wide, want);
                return (!fits).then(|| format!("a cell widened as {wide:?}"));
            }
            Expr::Var(Var::Param(n)) if changed.contains(n) => {
                return Some("a parameter its function changes".to_owned())
            }
            Expr::Var(Var::Param(n)) => {
                let own = FunctionKey::new(f.head.program, f.head.at);
                let widened =
                    (self.project.widened.get(&own)).is_some_and(|cells| cells.contains(n));
                match self.plain(&own, *n) {
                    Some(kind) => kind,
                    None if widened && *want == Kind::I32 => return None,
                    None => return Some(format!("its parameter {n}, which nothing types plain")),
                }
            }
            Expr::Call {
                callee,
                returns: None | Some(1),
                ..
            } => {
                let key = project::signatures::key_of(f.head.program, callee)?;
                let held = self.project.signatures.get(&key);
                let listed = self.project.stated.results.contains(&key);
                match held.filter(|held| held.returns == 1 && !listed) {
                    Some(held) if plain_kind(&held.result) => held.result.clone(),
                    _ => {
                        return Some(format!(
                            "the result of func_{:06X}, which nothing types plain",
                            key.at()
                        ))
                    }
                }
            }
            _ => return None,
        };
        (kind != *want).then(|| format!("a value of {kind:?}"))
    }

    fn any(&self, key: &FunctionKey) -> bool {
        self.project
            .handed
            .get(key)
            .is_some_and(|cells| !cells.is_empty())
    }

    /// The script object type `kind` names, where the project holds it.
    fn object(&self, kind: &Kind) -> Option<TypeKey> {
        let Kind::Object(name) = kind else {
            return None;
        };
        TypeKey::of_name(name).filter(|ty| self.project.types.contains_key(ty))
    }

    /// The type of the object `e` is by what makes it, in `f`, whose parameters in `changed` may hold another than was handed.
    fn made(
        &self,
        f: &cfg::Function,
        changed: &BTreeSet<u32>,
        e: &Expr,
        depth: u32,
    ) -> Option<TypeKey> {
        if depth > 16 {
            return None;
        }
        let project = self.project;
        match e {
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => self.made(f, changed, inner, depth + 1),
            Expr::NewObject(ty) => TypeKey::of(ty).filter(|ty| project.types.contains_key(ty)),
            Expr::Var(Var::Param(n)) if !changed.contains(n) => {
                let own = FunctionKey::new(f.head.program, f.head.at);
                let member = project.members.get(&own).filter(|member| !member.is_static);
                if let (0, Some(member)) = (*n, member) {
                    return Some(member.owner);
                }
                let held = project.signatures.get(&own)?;
                let param = held.params.get(project::signatures::param_at(held, *n)?)?;
                self.object(&param.kind)
            }
            Expr::Load {
                ty: Scalar::U64,
                addr,
                offset,
            } => {
                let base = self.made(f, changed, addr, depth + 1)?;
                let field = project
                    .field(base, *offset)
                    .filter(|field| field.bytes == 8)?;
                self.object(&field.kind)
            }
            Expr::Call {
                callee,
                returns: Some(1),
                ..
            } => match (project::signatures::key_of(f.head.program, callee), callee) {
                (Some(key), _) => {
                    let held = project
                        .signatures
                        .get(&key)
                        .filter(|held| held.returns == 1)?;
                    self.object(&held.result)
                }
                (None, Callee::Virtual { ty, slot, .. }) => {
                    self.object(project.slot_result(TypeKey::of_name(ty)?, *slot)?)
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Holds each argument `f`'s calls hand a cell the project types by the calls, and each way `f` shows into a function so typed: by name, through a slot, by a reference or a delegate.
    fn held(&self, f: &cfg::Function, found: &mut Found, at: &str) {
        self.reached(f, true, found, at);
    }

    /// The object types the project says the one cell `key` hands back is of: by its signature, and by the line of a slot that holds it.
    fn result_types(&self, key: &FunctionKey) -> Vec<TypeKey> {
        let held = self
            .project
            .signatures
            .get(key)
            .filter(|held| held.returns == 1);
        let own = held.and_then(|held| self.object(&held.result));
        let line = (self.project.slot_results.get(key)).and_then(|kind| self.object(kind));
        own.into_iter().chain(line).collect()
    }

    /// Holds every `return` of `f` to the plain kind the rounds type its result, where they do and not on a natives list's word.
    fn plain_returns(&self, f: &cfg::Function, found: &mut Found, at: &str) {
        let own = FunctionKey::new(f.head.program, f.head.at);
        let project = self.project;
        let held = project
            .signatures
            .get(&own)
            .filter(|held| held.returns == 1);
        let rounds = project.returned.contains(&own) && !project.stated.results.contains(&own);
        let Some(want) = held
            .map(|held| &held.result)
            .filter(|kind| rounds && plain_kind(kind))
        else {
            return;
        };
        let changed = changed(f);
        for block in &f.cfg.blocks {
            let Terminator::Return(value) = &block.term else {
                continue;
            };
            found.count("returns of results the rounds type a plain kind", 1);
            let why = match value {
                None => Some("returns no value".to_owned()),
                Some(value) => self.unlike(f, &changed, value, want),
            };
            if let Some(why) = why {
                let why = format!("{why}, where the project types its result {want:?}");
                found.wrong(
                    "values of another kind handed back as results the rounds type a plain kind",
                    at,
                    &why,
                );
            }
        }
    }

    /// Holds every `return` of `f` to each type the project says its result is: a constant other than null, or an object the code proves of another type, fails.
    fn returns(&self, f: &cfg::Function, found: &mut Found, at: &str) {
        self.plain_returns(f, found, at);
        let own = FunctionKey::new(f.head.program, f.head.at);
        let wants = self.result_types(&own);
        if wants.is_empty() {
            return;
        }
        found.count("functions whose result the project types an object", 1);
        let changed = changed(f);
        for block in &f.cfg.blocks {
            let Terminator::Return(value) = &block.term else {
                continue;
            };
            found.count("returns of results the project types", 1);
            let Some(value) = value else {
                found.wrong(
                    "results the project types, handed back another way",
                    at,
                    "returns no value",
                );
                continue;
            };
            if let Some(bits) = constant(value).filter(|bits| *bits != 0) {
                let why = format!("returns {bits:#X}, where the project types its result");
                found.wrong(
                    "constants handed back as results the project types",
                    at,
                    &why,
                );
                continue;
            }
            let Some(made) = self.made(f, &changed, value, 0) else {
                continue;
            };
            for want in &wants {
                match self.fits(made, exact(value), *want) {
                    Fit::Held => {
                        found.count("objects handed back as results the project types, held", 1)
                    }
                    Fit::Open => found.count(
                        "objects handed back as results the project types, of a type some objects under which are of it",
                        1,
                    ),
                    Fit::Not => {
                        let why = format!("returns an object of {made}, where the project types its result {want}");
                        found.wrong(
                            "objects of another type handed back as results the project types",
                            at,
                            &why,
                        );
                    }
                }
            }
        }
    }

    /// Holds each call through a slot whose line the project types the result of: every function the tables say the call may run hands back an object of that type, and the runtime's own runs none.
    fn slot_calls(&self, f: &cfg::Function, found: &mut Found, at: &str) {
        let project = self.project;
        let mut note = |e: &Expr| {
            let Expr::Call {
                callee: Callee::Virtual { ty, slot, .. },
                returns: None | Some(1),
                ..
            } = e
            else {
                return;
            };
            let Some(ty) = TypeKey::of_name(ty) else {
                return;
            };
            let Some(want) = project
                .slot_result(ty, *slot)
                .and_then(|kind| self.object(kind))
            else {
                return;
            };
            found.count(
                "calls through a slot whose line's result the project types",
                1,
            );
            let Some(dispatch) = self.dispatch else {
                found.wrong(
                    "calls through a slot whose line's result the project types, unheld",
                    at,
                    "no compiled programs say what the call may run",
                );
                return;
            };
            for entry in dispatch.entries(ty, *slot) {
                let why = match entry {
                    // No object is of a type whose table leaves the slot empty.
                    Entry::Empty => continue,
                    Entry::Runtime(of) => {
                        format!("through slot {slot} of {ty}, which may run a method of the runtime's type {of}")
                    }
                    Entry::Function(g) => {
                        let types = self.result_types(&g);
                        if types.iter().any(|held| project.is_a(*held, want)) {
                            found.count("functions a call through such a slot may run, held", 1);
                            continue;
                        }
                        format!("through slot {slot} of {ty}, which may run func_{:06X} of program {:08X}, whose result the project does not type {want}", g.at(), g.program())
                    }
                };
                found.wrong(
                    "calls through a slot whose line's result the project types that may run another",
                    at,
                    &why,
                );
            }
        };
        for block in &f.cfg.blocks {
            for stmt in &block.stmts {
                stmt.each_expr(&mut |top| top.walk(&mut note));
            }
            if let Some(e) = block.term.expr() {
                e.walk(&mut note);
            }
        }
    }

    /// Holds each store of a reference through a base the check types to the type the project says the field it lands in holds; counts those through a base it types nothing of.
    fn stores(&self, f: &cfg::Function, found: &mut Found, at: &str) {
        let project = self.project;
        let changed = changed(f);
        for stmt in f.cfg.blocks.iter().flat_map(|block| &block.stmts) {
            let Stmt::Store {
                kind: StoreKind::Ref,
                addr,
                offset,
                value,
            } = stmt
            else {
                continue;
            };
            found.count("reference stores", 1);
            let Some((base, offset)) = folded(addr, *offset) else {
                found.count(
                    "reference stores through an address moved by what is no constant",
                    1,
                );
                continue;
            };
            let Some(ty) = self.made(f, &changed, base, 0) else {
                found.count(
                    "reference stores through a base the check types nothing of",
                    1,
                );
                if let Ok(mut offsets) = self.unresolved.lock() {
                    offsets.insert(offset);
                }
                continue;
            };
            found.count("reference stores through a base the check types", 1);
            let field = project.field(ty, offset).filter(|field| field.bytes == 8);
            let Some(want) = field.and_then(|field| self.object(&field.kind)) else {
                continue;
            };
            found.count("reference stores to a field the project types", 1);
            if let Some(bits) = constant(value).filter(|bits| *bits != 0) {
                let why = format!(
                    "stores {bits:#X} at {offset:#X} of {ty}, a field the project types {want}"
                );
                found.wrong("constants stored to fields the project types", at, &why);
                continue;
            }
            let Some(made) = self.made(f, &changed, value, 0) else {
                continue;
            };
            match self.fits(made, exact(value), want) {
                Fit::Held => found.count("objects stored to fields the project types, held", 1),
                Fit::Open => found.count(
                    "objects stored to fields the project types, of a type some objects under which are of it",
                    1,
                ),
                Fit::Not => {
                    let why = format!("stores an object of {made} at {offset:#X} of {ty}, a field the project types {want}");
                    found.wrong(
                        "objects of another type stored to fields the project types",
                        at,
                        &why,
                    );
                }
            }
        }
    }

    /// Whether an object the code proves of `made` is of `want`: held where `made` is one; where the code proves only that it is of `made` or a type under it, open where a type under `made` may be one, being under a class `want` is under or `want` being an interface.
    fn fits(&self, made: TypeKey, exact: bool, want: TypeKey) -> Fit {
        if self.project.is_a(made, want) {
            return Fit::Held;
        }
        let interface = (self.project.types.get(&want)).is_some_and(|facts| facts.base.is_none());
        match !exact && (interface || self.project.is_a(want, made)) {
            true => Fit::Open,
            false => Fit::Not,
        }
    }

    /// Counts the reference fields the project holds, and those at an offset some reference store through a base the check types nothing of writes.
    fn fields_census(&self, found: &mut Found) {
        let offsets = match self.unresolved.lock() {
            Ok(offsets) => offsets.clone(),
            Err(_) => return,
        };
        for field in self.project.fields.values().flatten() {
            if field.bytes != 8 {
                continue;
            }
            let hit = offsets.contains(&field.offset);
            match (&field.kind, hit) {
                (Kind::Pointer, false) => found.count("fields of no type of reference", 1),
                (Kind::Pointer, true) => found.count("fields of no type of reference, at an offset a store through an untyped base writes", 1),
                (Kind::Object(_), false) => found.count("fields typed an object", 1),
                (Kind::Object(_), true) => found.count("fields typed an object, at an offset a store through an untyped base writes", 1),
                _ => {}
            }
        }
        found.count(
            "offsets reference stores through an untyped base write at",
            offsets.len() as u64,
        );
    }

    /// [`Handed::held`], of the calls too where `calls`.
    fn reached(&self, f: &cfg::Function, calls: bool, found: &mut Found, at: &str) {
        let program = f.head.program;
        let changed = changed(f);
        let mut note = |e: &Expr| match e {
            Expr::FunctionRef { program, at: to } => {
                let key = FunctionKey::new(*program, *to);
                if self.any(&key) {
                    let why = format!("takes a reference to func_{to:06X}, a parameter of which the project types by its calls");
                    found.wrong("parameters the calls type, reached another way", at, &why);
                }
            }
            Expr::VirtualFunctionRef { ty, slot, .. } => {
                for key in self.runs(TypeKey::of(ty), *slot, found) {
                    let why = format!("takes a delegate of slot {slot}, which may run func_{:06X}, a parameter of which the project types by its calls", key.at());
                    found.wrong("parameters the calls type, reached another way", at, &why);
                }
            }
            Expr::Call { callee, args, .. } if calls => {
                let keys = match (project::signatures::key_of(program, callee), callee) {
                    (Some(key), _) => vec![key],
                    (None, Callee::Virtual { ty, slot, .. }) => {
                        let runs = self.runs(TypeKey::of_name(ty), *slot, found);
                        if !runs.is_empty() {
                            found.count(
                                "calls through a slot that may run a function the calls type",
                                1,
                            );
                        }
                        runs
                    }
                    _ => return,
                };
                for key in keys.into_iter().filter(|key| self.any(key)) {
                    self.call(f, &changed, key, args, found, at);
                }
            }
            _ => {}
        };
        for block in &f.cfg.blocks {
            for stmt in &block.stmts {
                stmt.each_expr(&mut |top| top.walk(&mut note));
            }
            if let Some(e) = block.term.expr() {
                e.walk(&mut note);
            }
        }
    }

    /// Holds every function of the compiled program at `path` as the index reads it: lifted, and taken through the first two passes where no fault leads to a handler; one that does not lift by what its instructions name.
    fn compiled(&self, path: &Path) -> Found {
        let mut found = Found::default();
        let bytes = std::fs::read(path).expect("the file reads");
        if !bytes.starts_with(&[0; 4]) {
            found.count("files that are no program", 1);
            return found;
        }
        let stem = stem(path);
        let Some(Ok(program)) = caught(|| lift::read(&bytes, self.project)) else {
            found.wrong("programs refused", &stem, "does not read");
            return found;
        };
        let own = |at: u32| FunctionKey::new(program.program, at);
        let engine = program.entries.iter().map(|entry| entry.at);
        for at in engine.chain(program.main).chain(program.initialize) {
            if self.any(&own(at)) {
                let why = format!("the engine runs func_{at:06X}");
                found.wrong(
                    "parameters the calls type, reached another way",
                    &stem,
                    &why,
                );
            }
        }
        let Some(lifted) = caught(|| lift::program_in(&program, self.project)) else {
            found.wrong("panics", &stem, "the lifter panicked");
            return found;
        };
        let names = Names::default();
        let cx = Context::baseline(&names);
        for (row, one) in program.functions.iter().zip(lifted) {
            let at = format!("{stem}: func_{:06X}", row.at);
            let Ok(one) = one else {
                found.count("functions not lifted", 1);
                self.unlifted(&program, row, &mut found, &at);
                continue;
            };
            // ⚠ A reference a pass takes off as dead was still taken by the code as it is.
            self.reached(&one.function, false, &mut found, &at);
            let mut f = one.function;
            if one.regions.is_empty() {
                let mut stats = Stats::default();
                passes::values::run_in(&mut f, &cx, &mut stats);
                passes::types::run_in(&mut f, &cx, &mut stats);
            }
            found.count("functions lifted", 1);
            self.held(&f, &mut found, &at);
            self.returns(&f, &mut found, &at);
            self.slot_calls(&f, &mut found, &at);
            self.stores(&f, &mut found, &at);
        }
        found.keep(SHOWN);
        found
    }

    /// Holds a function that does not lift by what its instructions name: a function the calls type, or a slot that may run one, is reached by what no call read shows.
    fn unlifted(&self, program: &Program, row: &FunctionRow, found: &mut Found, at: &str) {
        let own = FunctionKey::new(program.program, row.at);
        if !self.result_types(&own).is_empty() {
            found.wrong(
                "results the project types, handed back another way",
                at,
                "does not lift",
            );
        }
        let what = "parameters the calls type, reached another way";
        let Ok(insns) = decode::function_in(program, self.project, row) else {
            let mut programs: Vec<u32> = program
                .imports
                .iter()
                .map(|import| import.program)
                .collect();
            programs.push(program.program);
            if self
                .project
                .handed
                .keys()
                .any(|key| programs.contains(&key.program()))
            {
                found.wrong(
                    what,
                    at,
                    "does not decode, and may call a function the calls type",
                );
            }
            return;
        };
        let mut named: Vec<FunctionKey> = Vec::new();
        let node = |e: &Expr, named: &mut Vec<FunctionKey>, found: &mut Found| match e {
            Expr::FunctionRef { program, at } => named.push(FunctionKey::new(*program, *at)),
            Expr::VirtualFunctionRef { ty, slot, .. } => {
                named.extend(self.runs(TypeKey::of(ty), *slot, found))
            }
            _ => {}
        };
        for op in insns.iter().flat_map(|insn| &insn.ops) {
            match op {
                Op::Call { callee, .. } | Op::Unsized { callee, .. } => {
                    named.extend(project::signatures::key_of(program.program, callee));
                    if let Callee::Virtual { ty, slot, .. } = callee {
                        named.extend(self.runs(TypeKey::of_name(ty), *slot, found));
                    }
                }
                Op::VirtualFunctionRef { ty, slot } => {
                    named.extend(self.runs(TypeKey::of(ty), *slot, found))
                }
                Op::Push { e, .. } => e.walk(&mut |e| node(e, &mut named, found)),
                _ => {}
            }
        }
        if let Some(key) = named.into_iter().find(|key| self.any(key)) {
            let why = format!("does not lift, and names func_{:06X}, a parameter of which the project types by its calls", key.at());
            found.wrong(what, at, &why);
        }
    }

    /// The functions a call through slot `slot` of `ty` may run that the project types a cell of by the calls; with no tables to say, a slot of a type the project holds is held as no way in.
    fn runs(&self, ty: Option<TypeKey>, slot: u32, found: &mut Found) -> Vec<FunctionKey> {
        match self.dispatch {
            Some(dispatch) => dispatch.runs(ty, slot),
            None => {
                let held = ty.and_then(|ty| self.project.slot(ty, slot));
                if held.is_some_and(|key| self.any(&key)) {
                    found.wrong(
                        "parameters the calls type, reached another way",
                        "a call through a slot",
                        "may run a function the calls type, and no compiled programs say what else",
                    );
                }
                Vec::new()
            }
        }
    }

    /// Holds the arguments of one call that may run `key`, a function the project types a cell of by the calls.
    fn call(
        &self,
        f: &cfg::Function,
        changed: &BTreeSet<u32>,
        key: FunctionKey,
        args: &[Expr],
        found: &mut Found,
        at: &str,
    ) {
        let mut cell = Some(0u32);
        for arg in args {
            let Some(start) = cell else {
                let why = format!(
                    "calls func_{:06X} with arguments whose cells are not said",
                    key.at()
                );
                found.wrong("parameters the calls type, reached another way", at, &why);
                break;
            };
            let width = print::cells_of(arg, &f.head);
            cell = width.and_then(|width| start.checked_add(width));
            if width != Some(1) {
                let parts = start..start.saturating_add(width.unwrap_or(0));
                if parts.clone().any(|part| self.typed(&key, part).is_some()) {
                    let why = format!(
                        "hands func_{:06X} part of a value of several cells",
                        key.at()
                    );
                    found.wrong("arguments the calls type a cell of no type", at, &why);
                }
                continue;
            }
            let Some(want) = self.typed(&key, start) else {
                if let Some(want) = self.plain(&key, start) {
                    found.count(
                        "arguments handed to parameters the calls type a plain kind",
                        1,
                    );
                    if let Some(why) = self.unlike(f, changed, arg, &want) {
                        let why = format!(
                            "hands func_{:06X} cell {start} {why}, where the project types it {want:?}",
                            key.at()
                        );
                        found.wrong(
                            "values of another kind handed to parameters the calls type a plain kind",
                            at,
                            &why,
                        );
                    }
                }
                continue;
            };
            found.count("arguments handed to parameters the calls type", 1);
            let refused = match arg {
                Expr::Const(c) if c.bits != 0 => Some("a constant"),
                Expr::Var(Var::Param(n)) if changed.contains(n) => {
                    Some("a parameter its function changes")
                }
                _ => None,
            };
            if let Some(what) = refused {
                let why = format!("hands func_{:06X} cell {start} {what}", key.at());
                found.wrong("arguments the calls type a cell of no type", at, &why);
                continue;
            }
            let Some(made) = self.made(f, changed, arg, 0) else {
                continue;
            };
            match self.project.is_a(made, want) {
                true => found.count("objects handed to parameters the calls type, held", 1),
                false => {
                    let why = format!("hands func_{:06X} cell {start} an object of {made}, which the project types {want}", key.at());
                    found.wrong(
                        "objects of another type handed to parameters the calls type",
                        at,
                        &why,
                    );
                }
            }
        }
        let given = cell.unwrap_or(u32::MAX);
        let mut cells = self.project.handed.get(&key).into_iter().flatten();
        if let Some(left) = cells.find(|n| **n >= given) {
            let why = format!("calls func_{:06X} with {given} cell(s), and the project types cell {left} by its calls", key.at());
            found.wrong("parameters the calls type, reached another way", at, &why);
        }
    }

    /// Holds each function a type's table holds in a slot that the project types a cell of by the calls: only in a slot the runtime itself never calls.
    // ⚠ The runtime calls a slot through a type of its own: any of its object type's, any of a
    // class of its own a line runs up through, and an interface's. Read off the tables apart from
    // the proof: the object type's slots are those any table holds one of the runtime's own
    // methods of the object type in.
    fn slots(&self, found: &mut Found) {
        let Some(dispatch) = self.dispatch else {
            for (ty, facts) in &self.project.types {
                for (slot, function) in &facts.slots {
                    if self.any(function) {
                        let why = format!("fills slot {slot} with func_{:06X}, a parameter of which the project types by its calls, and no compiled programs say how the runtime reaches it", function.at());
                        found.wrong(
                            "parameters the calls type, reached another way",
                            &format!("{ty}"),
                            &why,
                        );
                    }
                }
            }
            return;
        };
        found.count(
            "slots of the runtime's object type, by its tables",
            u64::from(dispatch.object_slots),
        );
        for rows in dispatch.rows.values() {
            for row in rows {
                for (slot, held) in (0u32..).zip(&row.vtable) {
                    let Entry::Function(function) = held else {
                        continue;
                    };
                    if !self.any(function) {
                        continue;
                    }
                    found.count("slots holding a function the calls type", 1);
                    let place = format!("{}", row.key);
                    let why = match dispatch.reaches(row, slot) {
                        Some(how) => how,
                        None => continue,
                    };
                    let why = format!("holds func_{:06X} in slot {slot}, {why}", function.at());
                    found.wrong(
                        "parameters the calls type, reached by the runtime",
                        &place,
                        &why,
                    );
                }
            }
        }
    }
}

/// What one table of a compiled program holds in a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Entry {
    Empty,
    Function(FunctionKey),
    /// A method of the runtime's own type of this index.
    Runtime(u32),
}

/// One type as a compiled program's table states it, every id resolved.
#[derive(Clone, Debug)]
struct Row {
    key: TypeKey,
    /// Whether a value of it is held in place.
    value: bool,
    /// `None` where it states none; a key no table or the runtime holds stays as stated.
    base: Option<TypeKey>,
    /// Each type its base list states past its base, with the slot its methods begin at.
    listed: Vec<(TypeKey, u32)>,
    vtable: Vec<Entry>,
}

/// What a call through a slot runs, as the runtime finds it in the compiled programs' own tables: by the table of the object's type.
// ⚠ Apart from the project's proof: every table of every program, each home of a name its own.
struct Dispatch {
    rows: BTreeMap<TypeKey, Vec<Row>>,
    /// The slots of the runtime's object type: past the last slot any table holds one of its methods in.
    object_slots: u32,
    /// The tables, by key and place, that hold a function some cell of which the project types by the calls, under each type their object is: a call through it runs the slot of its number.
    by_class: BTreeMap<TypeKey, Vec<(TypeKey, usize)>>,
    /// The same, under each interface their type or an ancestor lists, with the slots its methods take.
    by_interface: BTreeMap<TypeKey, Vec<Landing>>,
    /// The same whose line no table states whole: a call through any type may run any slot of them.
    unknown: Vec<(TypeKey, usize)>,
    /// The same whose line runs up to a type of the runtime that may be of, or implement, any other of the runtime's: a call through such a type may run any slot of them.
    open: Vec<(TypeKey, usize)>,
    /// The functions some cell of which the project types by the calls.
    typed: BTreeSet<FunctionKey>,
    /// Every table, by key and place, under each type its object is, whatever it holds.
    every_by_class: BTreeMap<TypeKey, Vec<(TypeKey, usize)>>,
    /// Every table whose line no table states whole.
    every_unknown: Vec<(TypeKey, usize)>,
}

/// A table, by key and place, and the slots of it an interface's methods take.
type Landing = ((TypeKey, usize), std::ops::Range<u32>);

/// The runtime's object type and its value type, whose lines are known: the enum type may implement the runtime's interfaces.
const RUNTIME_ROOTS: [TypeKey; 2] = [TypeKey(0x8000_0000), TypeKey(0x8000_0001)];

impl Dispatch {
    /// The tables of every compiled program of the folder [`PROGRAMS`] names, the types of `project` naming what each imports.
    fn of(paths: &[PathBuf], project: &Project, handed: &Handed<'_>) -> Dispatch {
        use crate::gta6::script::program::SlotRow;
        let mut rows: BTreeMap<TypeKey, Vec<Row>> = BTreeMap::new();
        let mut object_slots = 0u32;
        for path in paths {
            let bytes = std::fs::read(path).expect("a compiled program reads");
            let Ok(program) = Program::read(&bytes) else {
                continue;
            };
            let key_of = |id: u32| -> Option<TypeKey> {
                if id & 0x8000_0000 != 0 {
                    return Some(TypeKey(u64::from(id)));
                }
                let own = program
                    .imports
                    .iter()
                    .all(|import| !import.types.contains(&id));
                match own {
                    true => program.types.get(id as usize).map(|row| TypeKey(row.name)),
                    false => project.type_key(program.program, id),
                }
            };
            for row in &program.types {
                let vtable = row.vtable.iter().map(|slot| match slot {
                    SlotRow::Empty => Entry::Empty,
                    SlotRow::Function { import, at, .. } => match program.imported(*import) {
                        Some(of) => Entry::Function(FunctionKey::new(of, *at)),
                        None => Entry::Empty,
                    },
                    SlotRow::Builtin { ty, .. } => Entry::Runtime(*ty),
                });
                let vtable: Vec<Entry> = vtable.collect();
                for (slot, entry) in (1u32..).zip(&vtable) {
                    if *entry == Entry::Runtime(0) {
                        object_slots = object_slots.max(slot);
                    }
                }
                // A base or a listed type no table resolves is one nothing is known of.
                let unknown = TypeKey(u64::MAX);
                let base = row.base.map(|id| key_of(id).unwrap_or(unknown));
                let listed = (row.interfaces.iter().zip(&row.first_slots))
                    .map(|(id, first)| (key_of(*id).unwrap_or(unknown), *first));
                let read = Row {
                    key: TypeKey(row.name),
                    value: row.flags & 0x1C != 0,
                    base,
                    listed: listed.collect(),
                    vtable,
                };
                rows.entry(read.key).or_default().push(read);
            }
        }
        let mut dispatch = Dispatch {
            rows,
            object_slots,
            by_class: BTreeMap::new(),
            by_interface: BTreeMap::new(),
            unknown: Vec::new(),
            open: Vec::new(),
            typed: handed.project.handed.keys().copied().collect(),
            every_by_class: BTreeMap::new(),
            every_unknown: Vec::new(),
        };
        let mut every_by_class: BTreeMap<TypeKey, Vec<(TypeKey, usize)>> = BTreeMap::new();
        let mut every_unknown = Vec::new();
        for (key, held) in &dispatch.rows {
            for (n, row) in held.iter().enumerate() {
                match dispatch.line(row) {
                    Some(line) => {
                        for ty in line {
                            every_by_class.entry(ty).or_default().push((*key, n));
                        }
                    }
                    None => every_unknown.push((*key, n)),
                }
            }
        }
        dispatch.every_by_class = every_by_class;
        dispatch.every_unknown = every_unknown;
        let mut by_class: BTreeMap<TypeKey, Vec<(TypeKey, usize)>> = BTreeMap::new();
        let mut by_interface: BTreeMap<TypeKey, Vec<Landing>> = BTreeMap::new();
        let (mut unknown, mut open) = (Vec::new(), Vec::new());
        for (key, held) in &dispatch.rows {
            for (n, row) in held.iter().enumerate() {
                let typed = row.vtable.iter().any(|entry| match entry {
                    Entry::Function(function) => handed.any(function),
                    _ => false,
                });
                if !typed {
                    continue;
                }
                let at = (*key, n);
                let Some(line) = dispatch.line(row) else {
                    unknown.push(at);
                    continue;
                };
                // An interface's methods begin where the type's base list, or an ancestor's, says.
                let mut firsts: BTreeMap<TypeKey, u32> = BTreeMap::new();
                let above = line[1..].iter().filter_map(|key| dispatch.rows.get(key));
                for table in std::iter::once(row).chain(above.flatten()) {
                    for (listed, first) in &table.listed {
                        firsts.entry(*listed).or_insert(*first);
                    }
                }
                // An interface's methods run up to where the next one's begin, or the table ends.
                let mut starts: Vec<u32> = firsts.values().copied().collect();
                starts.push(row.vtable.len() as u32);
                for (listed, first) in firsts {
                    let end = starts.iter().copied().filter(|start| *start > first).min();
                    let run = first..end.unwrap_or(first);
                    by_interface.entry(listed).or_default().push((at, run));
                }
                let top = line.last().copied();
                if top.is_some_and(|top| top.builtin().is_some() && !RUNTIME_ROOTS.contains(&top)) {
                    open.push(at);
                }
                // A line that states no base at its top is still of the runtime's object type.
                if top.is_some_and(|top| top.builtin().is_none()) {
                    by_class.entry(TypeKey(0x8000_0000)).or_default().push(at);
                }
                // A value type's line is of the runtime's object type too, an enum's of its value type.
                let mut line = line;
                match top {
                    Some(TypeKey(0x8000_0001)) => line.push(TypeKey(0x8000_0000)),
                    Some(TypeKey(0x8000_0029)) => {
                        line.extend([TypeKey(0x8000_0001), TypeKey(0x8000_0000)]);
                    }
                    _ => {}
                }
                for ty in line {
                    by_class.entry(ty).or_default().push(at);
                }
            }
        }
        dispatch.by_class = by_class;
        dispatch.by_interface = by_interface;
        dispatch.unknown = unknown;
        dispatch.open = open;
        dispatch
    }

    fn row(&self, (key, n): (TypeKey, usize)) -> Option<&Row> {
        self.rows.get(&key)?.get(n)
    }

    /// The types an object of `row`'s type is, up to the runtime's type its line runs up to, that one included; `None` where some table of the line states it otherwise than another, or not at all.
    fn line(&self, row: &Row) -> Option<Vec<TypeKey>> {
        let mut line = vec![row.key];
        let mut base = row.base;
        for _ in 0..64 {
            let Some(at) = base else {
                return Some(line);
            };
            if line.contains(&at) {
                return None;
            }
            line.push(at);
            if at.builtin().is_some() {
                return Some(line);
            }
            let rows = self.rows.get(&at)?;
            let first = rows.first()?;
            if rows.iter().any(|other| other.base != first.base) {
                return None;
            }
            base = first.base;
        }
        None
    }

    /// The functions a call through slot `slot` of `ty` may run, of those some cell of which the project types by the calls; any slot's of any table where `ty` is not said.
    fn runs(&self, ty: Option<TypeKey>, slot: u32) -> Vec<FunctionKey> {
        let mut found: BTreeSet<FunctionKey> = BTreeSet::new();
        let mut take = |at: (TypeKey, usize), slot: Option<u32>| {
            let Some(row) = self.row(at) else {
                return;
            };
            let entries: Vec<&Entry> = match slot {
                Some(slot) => row.vtable.get(slot as usize).into_iter().collect(),
                None => row.vtable.iter().collect(),
            };
            for entry in entries {
                if let Entry::Function(function) = entry {
                    if self.typed.contains(function) {
                        found.insert(*function);
                    }
                }
            }
        };
        let Some(ty) = ty else {
            for at in self.by_class.values().flatten().chain(&self.unknown) {
                take(*at, None);
            }
            return found.into_iter().collect();
        };
        for at in self.by_class.get(&ty).into_iter().flatten() {
            take(*at, Some(slot));
        }
        for (at, run) in self.by_interface.get(&ty).into_iter().flatten() {
            let landed = run.start.saturating_add(slot);
            if run.contains(&landed) {
                take(*at, Some(landed));
            }
        }
        for at in &self.unknown {
            take(*at, None);
        }
        // A type of the runtime, or one no table states, may be one an open line is of.
        if ty.builtin().is_some() || !self.rows.contains_key(&ty) {
            for at in &self.open {
                take(*at, None);
            }
        }
        found.into_iter().collect()
    }

    /// What each table a call through slot `slot` of the class `ty` may run holds in the slot: every table under `ty`, and every one whose line no table states whole.
    fn entries(&self, ty: TypeKey, slot: u32) -> Vec<Entry> {
        let under = self.every_by_class.get(&ty).into_iter().flatten();
        let tables = under.chain(&self.every_unknown);
        let held = tables.filter_map(|at| self.row(*at)?.vtable.get(slot as usize).copied());
        let mut entries: Vec<Entry> = held.collect();
        entries.sort_unstable();
        entries.dedup();
        entries
    }

    /// Why the runtime itself may call what `row`'s table holds in `slot`; `None` where it never does.
    fn reaches(&self, row: &Row, slot: u32) -> Option<String> {
        let Some(line) = self.line(row) else {
            return Some("of a type whose line the tables do not state whole".to_owned());
        };
        if row.value || line.last() != Some(&TypeKey(0x8000_0000)) {
            return Some(format!("of a type whose line runs up to {:?}", line.last()));
        }
        if slot < self.object_slots {
            return Some("a slot of the runtime's object type".to_owned());
        }
        let mut starts: Vec<u32> = row.listed.iter().map(|(_, first)| *first).collect();
        starts.push(row.vtable.len() as u32);
        starts.sort_unstable();
        // The runtime calls through its own interfaces; a script's is called through by script code alone.
        for (listed, first) in &row.listed {
            let past = starts.iter().copied().find(|start| start > first);
            let runtime = listed.builtin().is_some() || !self.rows.contains_key(listed);
            if (*first..past.unwrap_or(u32::MAX)).contains(&slot) && runtime {
                return Some(format!(
                    "a slot of {listed}, an interface of the runtime the type implements"
                ));
            }
        }
        None
    }
}

#[test]
fn every_object_handed_to_a_parameter_the_calls_type_is_of_its_type_and_no_other_way_reaches_it() {
    let what = "the parameters a project types by their calls, against every call and reference of a folder of lifted listings";
    let Some(paths) = listings(what) else {
        return;
    };
    let Some(project) = whole_project() else {
        or_test_support::skip_corpus(what, format!("set {PROJECT} to the project of the folder"));
        return;
    };
    if project.handed.is_empty() {
        or_test_support::skip_corpus(
            what,
            "the project types no parameter by its calls".to_owned(),
        );
        return;
    }
    let unread = Handed {
        project: &project,
        dispatch: None,
        unresolved: Mutex::new(BTreeSet::new()),
    };
    // ⚠ Named or not, a slot a typed function fills is held: by the tables where they are named.
    let dispatch = std::env::var_os(PROGRAMS)
        .is_some()
        .then(|| programs(what))
        .flatten()
        .map(|paths| Dispatch::of(&paths, &project, &unread));
    let handed = Handed {
        project: &project,
        dispatch: dispatch.as_ref(),
        unresolved: Mutex::new(BTreeSet::new()),
    };
    // ⚠ Where the compiled programs are named, their own code is what is held: a listing names a
    // type of the runtime by a name and not by its number, so it does not say which a call goes
    // through.
    if dispatch.is_some() {
        let Some(paths) = programs(what) else {
            return;
        };
        let mut found = Found::all(each(&paths, |path| handed.compiled(path)));
        handed.slots(&mut found);
        handed.fields_census(&mut found);
        found.count("results the rounds type", project.returned.len() as u64);
        let cells = project.handed.values().map(|cells| cells.len() as u64);
        found.count("parameter cells the calls type", cells.sum());
        found.keep(SHOWN);
        eprintln!("HANDED: {} compiled program(s)", paths.len());
        found.report("HANDED");
        assert!(found.wrong.is_empty());
        return;
    }
    let compiled = project.types.values().any(|facts| !facts.slots.is_empty());
    let names = Names::default();
    let found = each(&paths, |path| {
        let mut found = Found::default();
        let text = std::fs::read_to_string(path).expect("the listing is text");
        let stem = stem(path);
        let Ok(listing) = Listing::open(&text) else {
            found.wrong("listings refused", &stem, "does not open");
            return found;
        };
        let imported: Vec<u32> = listing
            .imports
            .iter()
            .map(|import| import.program)
            .collect();
        let cx = Context::baseline(&names);
        for f in listing.functions() {
            let Ok(f) = f else {
                found.wrong("listings refused", &stem, "a function does not read");
                break;
            };
            let at = format!("{stem}: {}", f.head.name);
            let own = FunctionKey::new(f.head.program, f.head.at);
            if matches!(f.head.name.as_str(), "main" | "initialize") && handed.any(&own) {
                found.wrong(
                    "parameters the calls type, reached another way",
                    &at,
                    "the engine runs it",
                );
            }
            // Code no listing holds may call any function of its program and of those it imports,
            // unless the project read that code from the compiled programs, whose types state
            // their slots as no listing does: every function there lifted or had its calls
            // counted as code no part read, and no listing shows them here.
            if f.head.incomplete.is_some() && (compiled || project.calls.contains_key(&own)) {
                found.count(
                    "functions the listing holds no body for and the project read",
                    1,
                );
                continue;
            }
            if f.head.incomplete.is_some() {
                let programs: BTreeSet<u32> = std::iter::once(f.head.program)
                    .chain(imported.iter().copied())
                    .collect();
                let reached = project
                    .handed
                    .keys()
                    .filter(|key| programs.contains(&key.program()));
                if let Some(key) = reached.into_iter().next() {
                    let why = format!(
                        "holds no body, and may call func_{:06X} of program {:08X}",
                        key.at(),
                        key.program()
                    );
                    found.wrong("parameters the calls type, reached another way", &at, &why);
                }
                continue;
            }
            let Ok(mut lowered) = cfg::lower(f) else {
                continue;
            };
            // As the index reads it: values whole, and the cells of each known.
            let mut stats = Stats::default();
            passes::values::run_in(&mut lowered, &cx, &mut stats);
            passes::types::run_in(&mut lowered, &cx, &mut stats);
            handed.held(&lowered, &mut found, &at);
            handed.returns(&lowered, &mut found, &at);
            handed.stores(&lowered, &mut found, &at);
        }
        found.keep(SHOWN);
        found
    });
    let mut found = Found::all(found);
    handed.slots(&mut found);
    handed.fields_census(&mut found);
    found.count(
        "parameter cells the calls type",
        project
            .handed
            .values()
            .map(|cells| cells.len() as u64)
            .sum(),
    );
    found.keep(SHOWN);
    eprintln!("HANDED: {} listing(s)", paths.len());
    found.report("HANDED");
    assert!(found.wrong.is_empty());
}

#[test]
fn the_holds_of_plain_kinds_fail_where_the_code_hands_a_value_of_another() {
    use crate::gta6::script::project::signatures::tests::{function, listing};
    let functions = [
        function("void", 0x10, 1, "Native.DEMO.USE(p0); return;"),
        function(
            "VmValue",
            0x20,
            1,
            "if (((as_i32(p0) == 0))) { return load_u64(p0, 0x8); } return 4;",
        ),
        // An `int`, and a byte widened with zeroes, which reads as the same `int`.
        function(
            "void",
            0x100,
            1,
            "func_000010(((as_i32(p0) + as_i32(1)))); func_000010(load_u8(p0, 0x8)); return;",
        ),
        // A whole cell, a float and a constant no `int` widens to.
        function(
            "void",
            0x110,
            1,
            "func_000010(load_u64(p0, 0x8)); func_000010(((as_f32(p0) * as_f32(2.5f)))); func_000010(0x100000000); return;",
        ),
    ];
    let text = listing(1, &functions);
    let check = |kind: Kind| -> Vec<String> {
        let mut project = Project::default();
        let cell = |kind: Kind| Param { kind, cells: 1 };
        let takes = Signature {
            params: vec![cell(kind.clone())],
            returns: 0,
            result: Kind::Unknown,
        };
        let gives = Signature {
            params: vec![cell(Kind::Unknown)],
            returns: 1,
            result: kind,
        };
        project.signatures.insert(FunctionKey::new(1, 0x10), takes);
        project.signatures.insert(FunctionKey::new(1, 0x20), gives);
        project
            .handed
            .insert(FunctionKey::new(1, 0x10), BTreeSet::from([0]));
        project.returned.insert(FunctionKey::new(1, 0x20));
        let handed = Handed {
            project: &project,
            dispatch: None,
            unresolved: Mutex::new(BTreeSet::new()),
        };
        let mut found = Found::default();
        let names = Names::default();
        let cx = Context::baseline(&names);
        let listing = Listing::open(&text).expect("the listing opens");
        for f in listing.functions() {
            let mut f = cfg::lower(f.expect("the function reads")).expect("it lowers");
            let mut stats = Stats::default();
            passes::values::run_in(&mut f, &cx, &mut stats);
            passes::types::run_in(&mut f, &cx, &mut stats);
            let at = format!("func_{:06X}", f.head.at);
            handed.held(&f, &mut found, &at);
            handed.returns(&f, &mut found, &at);
        }
        found.wrong
    };
    let wrong = check(Kind::I32);
    assert_eq!(wrong.len(), 4, "{wrong:#?}");
    assert!(
        wrong.iter().all(|why| !why.contains("func_000100")),
        "{wrong:#?}"
    );
    // Typed a float, the `int` and the byte are of another kind.
    let wrong = check(Kind::F32);
    assert!(
        wrong
            .iter()
            .filter(|why| why.contains("func_000100"))
            .count()
            == 2,
        "{wrong:#?}"
    );
}

#[test]
fn the_holds_of_results_slot_lines_and_fields_fail_where_the_code_shows_another_type() {
    use crate::gta6::script::project::signatures::tests::{function, listing};
    use crate::gta6::script::project::{FieldFacts, TypeFacts};
    let ty = |n: u64| TypeKey(0x0000_0001_0000_0000 | n);
    let new = |n: u64| format!("Vm.NewObject(new VmType(\"{}\"))", ty(n));
    let object = |n: u64| Kind::Object(ty(n).to_string());
    let stored = format!("store_ref({}, 0x10, {}); return;", new(0xC1), new(0xB1));
    let functions = [
        function("VmValue", 0x10, 0, &format!("return {};", new(0xB1))),
        function("VmValue", 0x20, 0, "return 5;"),
        function("void", 0x30, 0, &stored),
        function(
            "VmValue",
            0x40,
            2,
            "return Virtual.type_00000001000000C1.Method_6(p0, p1);",
        ),
    ];
    let text = listing(1, &functions);
    let typed = |base: Option<TypeKey>| {
        let mut project = Project::default();
        for (n, base) in [(0xA1, None), (0xB1, base), (0xC1, None)] {
            let facts = TypeFacts {
                base,
                slots: BTreeMap::from([(6, FunctionKey::new(1, 0x10))]),
                ..TypeFacts::default()
            };
            project.types.insert(ty(n), facts);
        }
        for at in [0x10, 0x20] {
            let signature = Signature {
                params: Vec::new(),
                returns: 1,
                result: object(0xA1),
            };
            project
                .signatures
                .insert(FunctionKey::new(1, at), signature);
        }
        project
            .slot_results
            .insert(FunctionKey::new(1, 0x10), object(0xA1));
        let field = FieldFacts {
            offset: 0x10,
            bytes: 8,
            kind: object(0xA1),
        };
        project.fields.insert(ty(0xC1), vec![field]);
        project
    };
    let check = |project: &Project| -> BTreeSet<String> {
        let handed = Handed {
            project,
            dispatch: None,
            unresolved: Mutex::new(BTreeSet::new()),
        };
        let mut found = Found::default();
        let names = Names::default();
        let cx = Context::baseline(&names);
        let listing = Listing::open(&text).expect("the listing opens");
        for f in listing.functions() {
            let mut f = cfg::lower(f.expect("the function reads")).expect("it lowers");
            let mut stats = Stats::default();
            passes::values::run_in(&mut f, &cx, &mut stats);
            passes::types::run_in(&mut f, &cx, &mut stats);
            handed.returns(&f, &mut found, "f");
            handed.slot_calls(&f, &mut found, "f");
            handed.stores(&f, &mut found, "f");
        }
        let what = |line: &String| line.split(": ").next().unwrap_or_default().to_owned();
        found.wrong.iter().map(what).collect()
    };
    let unrelated = check(&typed(None));
    for what in [
        "objects of another type handed back as results the project types",
        "constants handed back as results the project types",
        "objects of another type stored to fields the project types",
        "calls through a slot whose line's result the project types, unheld",
    ] {
        assert!(unrelated.contains(what), "{what}: {unrelated:?}");
    }
    // An object of a type under the one said stands for it; a constant and a call no table
    // says the targets of never do.
    let under = check(&typed(Some(ty(0xA1))));
    let expected = BTreeSet::from([
        "constants handed back as results the project types".to_owned(),
        "calls through a slot whose line's result the project types, unheld".to_owned(),
    ]);
    assert_eq!(under, expected);
    // An object a parameter's type bounds may be of an interface, or of a class under its own.
    let bounded = function(
        "void",
        0x50,
        1,
        &format!("store_ref({}, 0x10, p0); return;", new(0xC1)),
    );
    let text = listing(1, &[bounded]);
    let held = |base: Option<TypeKey>, of: u64| -> bool {
        let mut project = typed(None);
        if let Some(facts) = project.types.get_mut(&ty(0xA1)) {
            facts.base = base;
        }
        let param = Param {
            kind: object(of),
            cells: 1,
        };
        let signature = Signature {
            params: vec![param],
            returns: 0,
            result: Kind::Unknown,
        };
        project
            .signatures
            .insert(FunctionKey::new(1, 0x50), signature);
        let handed = Handed {
            project: &project,
            dispatch: None,
            unresolved: Mutex::new(BTreeSet::new()),
        };
        let mut found = Found::default();
        let listing = Listing::open(&text).expect("the listing opens");
        for f in listing.functions() {
            let f = cfg::lower(f.expect("the function reads")).expect("it lowers");
            handed.stores(&f, &mut found, "f");
        }
        found.wrong.is_empty()
    };
    let class = Some(TypeKey(0x8000_0000));
    assert!(held(None, 0xB1));
    assert!(!held(class, 0xB1));
    // A class above the field's type bounds one some objects under which are of it.
    assert!(held(Some(ty(0xB1)), 0xB1));
}

#[test]
#[ignore = "counts why each parameter cell the calls may type is typed or not, over the listings; run by name"]
fn counts_why_the_calls_type_a_parameter_or_not() {
    let what = "the census of parameters typed by their calls";
    // The compiled programs where they are named, else the listings.
    let named = std::env::var_os(PROGRAMS).is_some();
    let Some(paths) = (if named {
        programs(what)
    } else {
        listings(what)
    }) else {
        return;
    };
    let parts: Vec<Project> = index::parts(&paths)
        .into_iter()
        .filter_map(Result::ok)
        .collect();
    let mut project = index::merge(parts);
    project::signatures::by_calls(&mut project);
    for (what, n) in project::signatures::census(&project) {
        eprintln!("CENSUS: {what}: {n}");
    }
}

/// Takes `f` through the passes `cx` asks, writes it in the readable form and reads that back; `None` where it does not lower.
// ⚠ The text read back is the readable form of no names list.
fn reread(f: tree::Function, cx: &Context<'_>) -> Option<Result<(), ReparseError>> {
    let done = function_in(f, cx, &mut Stats::default()).ok()?;
    let mut source = String::new();
    print::function(&mut source, &done, cx.names);
    Some(reparse::agrees(&done, &source))
}

/// Reads back of a function the passes `cx` asks are done with both what the readable form writes of it with each construct as what it holds, and what the source level writes of it as its own text.
// ⚠ Both texts are of no names list. The first sees of a construct the statements it holds, as
// the before/after check does; the second how the source level spells the construct, read with
// the project the printer had: what it decides of a boxed value is held as the printer decided it.
fn reread_done(
    done: tree::Function,
    cx: &Context<'_>,
) -> (Result<(), ReparseError>, Result<(), ReparseError>) {
    let mut own = String::new();
    print::function_in(&mut own, &done, cx);
    let sharp = reparse::agrees_source_named(&done, &own, cx.options, cx.project, cx.names);
    let tree::Function { head, body } = done;
    let lowered = tree::Function {
        head,
        body: tree::desugar(body),
    };
    // ⚠ The readable form of old is read back with no names list, so it is written with none.
    let mut source = String::new();
    print::function(&mut source, &lowered, &Names::default());
    (reparse::agrees(&lowered, &source), sharp)
}

/// Reads back the free functions of a listing's unit from the file the export writes of it: each one written as its tree is, with no lambda in place, which [`read_bound`] reads.
fn read_file(
    stem: &str,
    listing: &Listing<'_>,
    finished: Vec<tree::Function>,
    cx: &Context<'_>,
    found: &mut Found,
) {
    let (functions, steps) = passes::async_await::joined_steps(finished, cx);
    let mut unit = passes::classes::unit(listing.program, listing.imports.clone(), functions, cx);
    crate::gta6::script::machines_hidden(&mut unit, &steps, cx);
    let lambdas = crate::gta6::script::emit::in_place(&unit, cx);
    let hidden = print::Hidden::of(&unit, &lambdas, cx);
    let files = crate::gta6::script::emit::unit(&unit, cx, &Stats::default());
    let Some(file) = files.first() else {
        return;
    };
    let read: Vec<&tree::Function> = (unit.functions.iter())
        .filter(|method| method.role != class::Role::Lambda && !method.is_async)
        .filter(|method| !hidden.rewrites(method.function.head.at))
        .map(|method| &method.function)
        .filter(|f| print::bound_in_place(f, &lambdas, cx).is_empty())
        .collect();
    let results = reparse::agrees_file(&file.text, cx.names, &read, cx.options, cx.project);
    let results = match results {
        Ok(results) => results,
        Err(why) => return found.wrong("files that do not read", stem, &why.to_string()),
    };
    for (f, result) in read.iter().zip(results) {
        let at = format!("{stem}: {}", f.head.name);
        match result {
            Ok(()) => found.count("functions of a file that read back", 1),
            Err(ReparseError::TooLarge { .. }) => {
                found.count("functions of a file too large to read back", 1);
            }
            Err(ReparseError::Unread { .. }) => {
                found.count("functions of a file with a form not read back yet", 1);
            }
            Err(why) => found.wrong("functions of a file read as another", &at, &why.to_string()),
        }
    }
}

/// Reads back each function of a listing's unit that binds a lambda in place as the export writes it: with the body of each written where it binds it, read as the lambda's parameters and body against the body's own tree.
// ⚠ Not as the export writes a function that makes the object of a closure class it writes
// nowhere: there its object is read away first, which the check does not see. Nor an `async`
// method, whose head and returns the export writes as the method's.
fn read_bound(
    stem: &str,
    listing: &Listing<'_>,
    finished: Vec<tree::Function>,
    cx: &Context<'_>,
    found: &mut Found,
) {
    let (functions, steps) = passes::async_await::joined_steps(finished, cx);
    let mut unit = passes::classes::unit(listing.program, listing.imports.clone(), functions, cx);
    crate::gta6::script::machines_hidden(&mut unit, &steps, cx);
    let lambdas = crate::gta6::script::emit::in_place(&unit, cx);
    if lambdas.is_empty() {
        return;
    }
    let mut methods: Vec<&class::Method> = unit.functions.iter().collect();
    let mut open: Vec<&class::Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        methods.extend(&class.methods);
        open.extend(&class.nested);
    }
    for method in methods {
        let f = &method.function;
        if method.is_async || f.head.incomplete.is_some() {
            continue;
        }
        let sited = print::bound_in_place(f, &lambdas, cx);
        if sited.is_empty() {
            continue;
        }
        found.count("functions that bind a lambda in place", 1);
        found.count("lambdas written in place", sited.len() as u64);
        let at = format!("{stem}: {}", f.head.name);
        let read = caught(|| {
            let mut text = String::new();
            print::method_in(&mut text, method, None, 0, cx, &lambdas);
            let names = cx.names;
            reparse::agrees_source_binding(
                f, &text, cx.options, cx.project, &lambdas, &sited, names,
            )
        });
        found.read_back(&at, read.map(Some));
    }
}

#[test]
fn every_function_written_reads_back_as_the_function() {
    let what = "the readable source of a folder of lifted listings, read back";
    let Some(paths) = listings(what) else {
        return;
    };
    // The names lists too: what a text writes only under a list (an enum's member, a hash's text) is read back.
    let mut names = listed_names();
    names.natives = natives_named().natives;
    let none = Names::default();
    let whole = whole_project();
    let found = each(&paths, |path| {
        let (mut first, mut every) = (Found::default(), Found::default());
        let (mut third, mut fourth) = (Found::default(), Found::default());
        let text = std::fs::read_to_string(path).expect("the listing is text");
        let stem = stem(path);
        let Ok(listing) = Listing::open(&text) else {
            first.wrong("listings refused", &stem, "does not open");
            return (first, every, third, fourth);
        };
        // What the passes of the source level know of the program: the project named, else its own part of one.
        let own = match &whole {
            Some(_) => None,
            None => {
                let part = index::of_listing(&text).map(|part| index::merge(vec![part]));
                if part.is_err() {
                    every.count("listings with no project", 1);
                }
                Some(part.unwrap_or_default())
            }
        };
        let project = whole.as_ref().or(own.as_ref()).unwrap_or(Project::empty());
        let four = Context::baseline(&none);
        let all = Context::new(&names, project, Options::default());
        let exact = Options::default().profiled(crate::gta6::script::Profile::Exact);
        let exact = Context::new(&names, project, exact);
        // The functions the passes are done with, which the export writes as a unit.
        let mut finished = Vec::new();
        // A function at a time: what one came to is counts, and the words of the first differences.
        for (n, f) in listing.functions().enumerate() {
            let Ok(f) = f else {
                first.wrong("listings refused", &stem, "a function does not read");
                break;
            };
            let at = format!("{stem}: {}", f.head.name);
            // ⚠ One function in [`EXACT_EVERY`] is also written and read back under `--profile exact`.
            if n % EXACT_EVERY == 0 {
                let f = f.clone();
                let read = caught(|| function_in(f, &exact, &mut Stats::default()).ok());
                let read = read.map(|done| done.map(|done| reread_done(done, &exact).1));
                third.read_back(&format!("{at} (exact)"), read);
            }
            let again = f.clone();
            first.read_back(&at, caught(|| reread(f, &four)));
            let done = caught(|| function_in(again, &all, &mut Stats::default()).ok());
            let read = match done {
                Some(Some(done)) => {
                    finished.push(done.clone());
                    caught(|| Some(reread_done(done, &all)))
                }
                Some(None) => Some(None),
                None => None,
            };
            let (lowered, sharp) = match read {
                Some(Some((lowered, sharp))) => (Some(Some(lowered)), Some(Some(sharp))),
                Some(None) => (Some(None), Some(None)),
                None => (None, None),
            };
            every.read_back(&at, lowered);
            third.read_back(&at, sharp);
            first.keep(SHOWN);
            every.keep(SHOWN);
            third.keep(SHOWN);
        }
        let imports = listing.imports.clone();
        written::read_back(
            &stem,
            listing.program,
            imports,
            &finished,
            (&all, all.names),
            &mut third,
        );
        let bound = caught(|| {
            let mut found = Found::default();
            read_file(&stem, &listing, finished.clone(), &all, &mut found);
            read_bound(&stem, &listing, finished, &all, &mut found);
            members::read_named(&stem, &listing, project, &mut found);
            found
        });
        match bound {
            Some(found) => fourth = found,
            None => fourth.wrong(
                "panics",
                &stem,
                "the unit, the printer or the reader panicked",
            ),
        }
        fourth.keep(SHOWN);
        (first, every, third, fourth)
    });
    let (mut firsts, mut everys) = (Vec::new(), Vec::new());
    let (mut owns, mut bounds) = (Vec::new(), Vec::new());
    for (first, every, own, bound) in found {
        firsts.push(first);
        everys.push(every);
        owns.push(own);
        bounds.push(bound);
    }
    let (mut first, mut every) = (Found::all(firsts), Found::all(everys));
    let (mut own, mut bound) = (Found::all(owns), Found::all(bounds));
    first.keep(SHOWN);
    every.keep(SHOWN);
    own.keep(SHOWN);
    bound.keep(SHOWN);
    first.report("REREAD, the four first passes");
    every.report("REREAD, every pass, each construct as what it holds");
    // ⚠ A form the reader does not hold yet is counted by its name under "parts at", and compared
    // no further than it: the count says how much of the text is held, and is no failure.
    own.report("REREAD, every pass, the source level's own text");
    bound.report("REREAD, every pass, a function with the lambdas it binds written in place, and the program's file");
    let none = |found: &Found| found.wrong.is_empty();
    assert!(none(&first) && none(&every) && none(&own) && none(&bound));
}

#[test]
fn two_runs_write_the_same_bytes() {
    let what = "a folder of lifted listings decompiled twice";
    let Some(paths) = listings(what) else {
        return;
    };
    let names = Names::default();
    let found = each(&paths, |path| {
        let mut found = Found::default();
        let text = std::fs::read_to_string(path).expect("the listing is text");
        let written = || decompile(&text, &names).map(|done| done.text).ok();
        match (written(), written()) {
            (Some(one), Some(other)) if one == other => found.count("listings written the same", 1),
            (Some(_), Some(_)) => found.wrong("listings written otherwise", &stem(path), ""),
            _ => found.wrong("listings refused", &stem(path), "does not decompile"),
        }
        found
    });
    let found = Found::all(found);
    found.report("SAME BYTES");
    assert!(found.wrong.is_empty());
}

/// The opcodes that no test written by hand holds to a meaning: this suite is their check.
const CHECKED: [u16; 3] = [168, 349, 352];

/// The tallies of the sites of each of [`CHECKED`], by what holding its function against its listing came to.
const SITES: [[&str; 4]; 3] = [
    [
        "sites of opcode 168 where every block of both forms ran the same",
        "sites of opcode 168 in functions that run the same where a seed went",
        "sites of opcode 168 in functions that run otherwise",
        "sites of opcode 168 in functions not run",
    ],
    [
        "sites of opcode 349 where every block of both forms ran the same",
        "sites of opcode 349 in functions that run the same where a seed went",
        "sites of opcode 349 in functions that run otherwise",
        "sites of opcode 349 in functions not run",
    ],
    [
        "sites of opcode 352 where every block of both forms ran the same",
        "sites of opcode 352 in functions that run the same where a seed went",
        "sites of opcode 352 in functions that run otherwise",
        "sites of opcode 352 in functions not run",
    ],
];

/// How many instructions of each of [`CHECKED`] the function at `at` holds.
fn sites(program: &Program, project: &Project, at: u32) -> [u64; 3] {
    let mut sites = [0; 3];
    let insns = program
        .function(at)
        .and_then(|row| decode::function_in(program, project, row).ok());
    for insn in insns.into_iter().flatten() {
        if let Some(n) = CHECKED.iter().position(|opcode| *opcode == insn.opcode) {
            sites[n] += 1;
        }
    }
    sites
}

#[test]
fn every_compiled_program_reads_and_lifts_to_what_its_listing_does() {
    let what = "a folder of compiled programs read, lifted and held against their listings";
    let Some(all) = programs(what) else {
        return;
    };
    // A function that names another program's type or function lifts only with what that program
    // states: the project named, else that of every program of the folder, a run narrowed or not.
    let project = whole_project().unwrap_or_else(|| {
        let parts = index::parts(&all).into_iter().filter_map(Result::ok);
        index::merge(parts.collect())
    });
    let project = &project;
    let paths = ordered(all);
    // The listing of each program, where a folder of listings is named too.
    // ⚠ By the program each states, never by a file's name: a listing may go by its program's name and the compiled file by a hash.
    let listed: BTreeMap<u32, PathBuf> = match std::env::var_os(LISTINGS) {
        Some(dir) => {
            let found = entries(LISTINGS, Path::new(&dir), is_listing);
            let stated = |path: PathBuf| Some((program_of(&path)?, path));
            found.into_iter().filter_map(stated).collect()
        }
        None => BTreeMap::new(),
    };
    let names = listed_names();
    let cx = Context::new(&names, project, Options::default());
    let found = each(&paths, |path| {
        let mut found = Found::default();
        let bytes = std::fs::read(path).expect("the file reads");
        // The folder holds other things too: a compiled program starts with four zero bytes.
        if !bytes.starts_with(&[0; 4]) {
            found.count("files that are no program", 1);
            return found;
        }
        let stem = stem(path);
        let program = match caught(|| lift::read(&bytes, project)) {
            Some(Ok(program)) => program,
            Some(Err(why)) => {
                found.wrong("programs refused", &stem, &why.to_string());
                return found;
            }
            None => {
                found.wrong("panics", &stem, "the reader panicked");
                return found;
            }
        };
        found.count("programs read", 1);
        // Lifted as the decompiler lifts a program, slot counts one function learns given to the rest;
        // a function at a time where that panics.
        let whole = caught(|| lift::program_in(&program, project));
        let lifted = |at: u32| {
            let row = program.function(at)?;
            match &whole {
                Some(all) => {
                    let place = program.functions.iter().position(|of| of.at == row.at)?;
                    all.get(place).cloned()
                }
                None => caught(|| lift::function_in(&program, project, row)),
            }
        };
        for row in &program.functions {
            let at = format!("{stem}: func_{:06X}", row.at);
            match lifted(row.at) {
                Some(Ok(lifted)) if lifted.regions.is_empty() => {
                    found.count("functions lifted", 1);
                    let run = || check_blocks(&lifted.function, &cx, Limits::CORPUS);
                    found.checked(&at, caught(run));
                }
                Some(Ok(_)) => found.count("functions with regions, not run", 1),
                Some(Err(why)) => {
                    found.count("functions not lifted", 1);
                    let why = refused(&program, project, row, &why);
                    *found.causes.entry(why).or_default() += 1;
                }
                None => found.wrong("panics", &at, "the lifter panicked"),
            }
        }
        // The units the export writes: each method written as an `async` method held to what it was written from.
        if let Some(all) = &whole {
            written::compiled(&stem, &program, all, &cx, &mut found);
        }

        let text = listed
            .get(&program.program)
            .and_then(|path| std::fs::read_to_string(path).ok());
        let Some(listing) = text.as_deref().and_then(|text| Listing::open(text).ok()) else {
            found.count("programs with no listing", 1);
            return found;
        };
        // A function at a time: a listing is not held as trees.
        for f in listing.functions() {
            let Ok(f) = f else {
                found.wrong("listed functions that do not read", &stem, "");
                continue;
            };
            if f.head.incomplete.is_some() {
                continue;
            }
            let at = format!("{stem}: {}", f.head.name);
            let (Some(Ok(lifted)), Ok(mut read)) = (lifted(f.head.at), cfg::lower(f)) else {
                found.count("listed functions with no lifted form", 1);
                continue;
            };
            let mut lifted = lifted.function;
            // The types a lifted program's instructions name are what no listing states.
            lifted.head.value_types.clear();
            by_address(&mut lifted);
            by_address(&mut read);
            found.count("functions in both", 1);
            found.count("heads equal", u64::from(lifted.head == read.head));
            found.count("blocks equal", u64::from(lifted.cfg == read.cfg));
            if lifted == read {
                continue;
            }
            // A structured listing lowers to other blocks: only a flat one's are the lifter's to equal.
            if read.cfg.blocks.iter().any(|block| block.at.is_some()) {
                found.count("flat functions that differ", 1);
                *found.causes.entry(cause(&lifted, &read)).or_default() += 1;
                let (turned, held) = turned(&lifted, &read);
                found.count("branches held against the listing's", held);
                for block in turned {
                    let why = format!("the block at {block:06X} ends in the opposite test");
                    found.wrong("branches turned", &at, &why);
                }
            }
            let agreed = caught(|| agree(&lifted, &read, Limits::CORPUS, project));
            let outcome = match &agreed {
                Some(Ok(done)) if done.skipped => 3,
                Some(Ok(done)) if done.whole => 0,
                Some(Ok(_)) => 1,
                _ => 2,
            };
            for (n, counted) in sites(&program, project, read.head.at)
                .into_iter()
                .enumerate()
            {
                found.count(SITES[n][outcome], counted);
            }
            match agreed {
                Some(Ok(done)) if done.skipped => found.count("functions not run", 1),
                Some(Ok(done)) if done.whole => {
                    found.count("functions that run the same, every block entered", 1);
                }
                Some(Ok(_)) => found.count("functions that run the same where a seed went", 1),
                Some(Err(why)) => {
                    // How the events part is what `same` writes between the event's number and its cells.
                    let how = why
                        .split_once(", ")
                        .and_then(|(_, rest)| rest.split_once(": "));
                    let how = how.map_or("more or fewer events", |(how, _)| how);
                    *found
                        .causes
                        .entry(format!("runs otherwise: {how}"))
                        .or_default() += 1;
                    found.wrong("functions that run otherwise", &at, &why);
                }
                None => found.wrong("panics", &at, "the oracle panicked"),
            }
        }
        found
    });
    let found = Found::all(found);
    eprintln!(
        "COMPILED: {} file(s), {} listing(s) to pair",
        paths.len(),
        listed.len()
    );
    found.report("COMPILED");
    assert!(found.as_expected("COMPILED"));
}

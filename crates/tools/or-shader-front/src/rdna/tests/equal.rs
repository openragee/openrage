//! A module as lowered and the same module after the optimiser, each run whole on the same
//! inputs: what the entry point returns, every texel stored, the memory outside the threads
//! and the discard must be the same, bit for bit. Registers are not compared: they are what a
//! pass removes.
//!
//! Nothing of a build is in the tree. `OPENRAGE_RDNA_SAMPLE` names a folder of modules kept as
//! the translation cache keeps one, each in a file named `.module`; without it the test of
//! `sample` is a skip in the ledger. `OPENRAGE_RDNA_SEEDS` is how many seeds each is run on.
//! With a folder named the test takes minutes, so its module is of the slow tier, which
//! `--profile all` runs.

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::path::Path;

use super::*;
use crate::rdna::opt;

/// The most expressions a thread of a whole run computes before it is stopped.
const MOST: u64 = 3_000_000;

/// What one thread of a whole run leaves.
#[derive(Debug, PartialEq, Eq)]
struct Left {
    /// What the entry point returned, dword by dword.
    returned: Vec<u32>,
    discarded: bool,
    /// Each texel stored, in order: the texture's number, the place, the texel.
    stored: Vec<[Vec<u32>; 3]>,
}

/// What a whole run leaves that a pass must keep.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    threads: Vec<Left>,
    /// The memory the group shares and the buffers stored to, at the end.
    memory: Vec<(String, Vec<u32>)>,
}

/// A whole run of `module` on `seed`: its outcome, how many expressions it computed and which
/// of the module's it reached. It stops, by a panic, where the interpreter does.
fn whole(module: &naga::Module, seed: u64) -> (Outcome, u64, HashSet<(usize, usize)>) {
    let ran = interp::run_whole(module, seed, MOST);
    let mut reached = HashSet::new();
    let (mut computed, mut threads) = (0, Vec::new());
    for thread in ran.threads {
        let mut returned = Vec::new();
        if let Some(result) = &thread.result {
            result.words(&mut returned);
        }
        threads.push(Left {
            returned,
            discarded: thread.killed,
            stored: thread.stores,
        });
        computed += thread.computed;
        reached.extend(thread.reached);
    }
    let memory = ran.memory;
    (Outcome { threads, memory }, computed, reached)
}

/// How two modules compared over some seeds.
#[derive(Debug, Default)]
pub(super) struct Compared {
    /// The seeds both ran to their end on, with the same outcome.
    pub(super) equal: u32,
    /// Of those, the seeds a thread was discarded on.
    discarded: u32,
    /// The expressions each computed.
    computed: [u64; 2],
    /// The expressions of the module as lowered that a seed reached.
    reached: HashSet<(usize, usize)>,
}

/// Where two outcomes first differ.
fn difference(lowered: &Outcome, passed: &Outcome) -> String {
    for (thread, (a, b)) in lowered.threads.iter().zip(&passed.threads).enumerate() {
        let what = match () {
            () if a.discarded != b.discarded => {
                format!("discarded {}, not {}", b.discarded, a.discarded)
            }
            () if a.returned != b.returned => {
                format!("returned {:08X?}, not {:08X?}", b.returned, a.returned)
            }
            () if a.stored != b.stored => {
                format!("stored the texels {:08X?}, not {:08X?}", b.stored, a.stored)
            }
            () => continue,
        };
        return format!("thread {thread} {what}");
    }
    for (a, b) in lowered.memory.iter().zip(&passed.memory) {
        if let Some(at) = (0..a.1.len().max(b.1.len())).find(|&at| a.1.get(at) != b.1.get(at)) {
            let (was, is) = (a.1.get(at), b.1.get(at));
            return format!("dword {at} of {} is {is:08X?}, not {was:08X?}", a.0);
        }
    }
    "not the same threads or the same memory".to_owned()
}

/// Runs `lowered` and `passed` whole on each seed; `Err` is the first seed whose outcomes
/// differ. `between` is called with a seed once the first has run it to its end.
fn compare_noting(
    lowered: &naga::Module,
    passed: &naga::Module,
    seeds: Range<u64>,
    between: &mut dyn FnMut(u64),
) -> Result<Compared, String> {
    let mut compared = Compared::default();
    for seed in seeds {
        let (first, computed, reached) = whole(lowered, seed);
        between(seed);
        let (second, fewer, _) = whole(passed, seed);
        if first != second {
            return Err(format!("seed {seed}: {}", difference(&first, &second)));
        }
        compared.equal += 1;
        compared.discarded += u32::from(first.threads.iter().any(|thread| thread.discarded));
        compared.computed[0] += computed;
        compared.computed[1] += fewer;
        compared.reached.extend(reached);
    }
    Ok(compared)
}

pub(super) fn compare(
    lowered: &naga::Module,
    passed: &naga::Module,
    seeds: Range<u64>,
) -> Result<Compared, String> {
    compare_noting(lowered, passed, seeds, &mut |_| {})
}

pub(super) const SEEDS: Range<u64> = 0..24;

/// One kept module, as a process of its own runs it: the panic that stops a whole run ends the
/// process, and a test of this crate does not catch one. A line is printed at each step, for
/// the process that started this one to read: that the validator takes the module as lowered,
/// what it is once it takes it after the passes too, then each seed as it starts, once it has
/// run as lowered, and as it is found equal or not.
fn one_kept_module(file: &Path, seeds: Range<u64>) {
    let name = file.file_stem().unwrap().to_string_lossy();
    // The harness has not ended the line of the test's name.
    println!();
    let kept = crate::rdna_cache::decode(&std::fs::read(file).unwrap());
    let Some(crate::rdna_cache::Cached::Translated(kept)) = kept else {
        panic!("{name}: not a module this build kept");
    };
    let lowered = kept.module;
    check(&lowered).unwrap_or_else(|why| panic!("{name} as lowered: {why}"));
    println!("valid");
    let mut passed = lowered.clone();
    let started = std::time::Instant::now();
    let changed = opt::optimise(&mut passed, &[]);
    let took = started.elapsed();
    check(&passed).unwrap_or_else(|why| panic!("{name} after the passes: {why}"));
    // A second run finds nothing left to do.
    let again = opt::optimise(&mut passed.clone(), &[]);
    assert_eq!(again, opt::Changed::default(), "{name}: a second run");
    let entry = &lowered.entry_points[0];
    println!(
        "module {:?} of {:?} threads, {} expressions, {} after the passes in {took:?}, \
         {} of {} guarded writes left, {changed:?}",
        entry.stage,
        entry.workgroup_size,
        opt::emitted(&lowered),
        opt::emitted(&passed),
        opt::guarded(&passed),
        opt::guarded(&lowered)
    );
    let mut reached = HashSet::new();
    for seed in seeds {
        println!("seed {seed}");
        let mut as_lowered = |seed| println!("as-lowered {seed}");
        match compare_noting(&lowered, &passed, seed..seed + 1, &mut as_lowered) {
            Err(why) => println!("differs {why}"),
            Ok(compared) => {
                reached.extend(compared.reached);
                println!(
                    "equal {seed} {} {} {} {}",
                    compared.discarded,
                    compared.computed[0],
                    compared.computed[1],
                    reached.len()
                );
            }
        }
    }
}

/// What the processes that ran one kept module said of it.
#[derive(Debug, Default)]
struct Kept {
    /// The first process's line of what the module is.
    module: String,
    /// Seeds equal, and of those the seeds with a discard.
    equal: [u32; 2],
    /// The expressions computed as lowered and after the passes, over the equal seeds.
    computed: [u64; 2],
    /// The most expressions of the module that one process reached over its seeds.
    reached: u64,
    /// What stopped the module as lowered, each with its seeds.
    stopped: BTreeMap<String, Vec<u64>>,
    /// What must not be: a seed that differs, or that only the module after the passes stops on.
    wrong: Vec<String>,
}

/// Runs this test again as a process of its own for each stretch of seeds a kept module runs
/// without stopping, and gathers what they print.
fn kept_module(file: &Path, seeds: u64) -> Kept {
    let mut kept = Kept::default();
    let mut from = 0;
    while from < seeds {
        let this = std::env::current_exe().unwrap();
        let test = "rdna::tests::equal::sample::the_kept_sample_computes_the_same_after_the_passes";
        let ran = (std::process::Command::new(this))
            .args([test, "--exact", "--nocapture", "--test-threads=1"])
            .env("OPENRAGE_RDNA_ONE", file)
            .env("OPENRAGE_RDNA_FROM", from.to_string())
            .output()
            .unwrap();
        let (said, panic) = (
            String::from_utf8_lossy(&ran.stdout),
            String::from_utf8_lossy(&ran.stderr),
        );
        // The seed a process stopped on is the one after the last it found equal or not.
        let (mut next, mut as_lowered) = (from, None);
        let (mut valid, mut passes_valid) = (false, false);
        for line in said.lines() {
            let mut words = line.split(' ');
            let mut number = || words.next().and_then(|word| word.parse::<u64>().ok());
            match line.split(' ').next() {
                Some("valid") => valid = true,
                Some("module") => {
                    passes_valid = true;
                    if kept.module.is_empty() {
                        line.clone_into(&mut kept.module);
                    }
                }
                Some("as-lowered") => as_lowered = line[11..].parse::<u64>().ok(),
                Some("differs") => {
                    kept.wrong.push(line.to_owned());
                    next += 1;
                }
                Some("equal") => {
                    let read = [(); 6].map(|()| number().unwrap_or(0));
                    kept.equal[0] += 1;
                    kept.equal[1] += read[2] as u32;
                    kept.computed[0] += read[3];
                    kept.computed[1] += read[4];
                    kept.reached = kept.reached.max(read[5]);
                    next = read[1] + 1;
                }
                _ => {}
            }
        }
        if !ran.status.success() {
            let mut lines = panic
                .lines()
                .skip_while(|line| !line.contains("panicked at"));
            // The place of an expression differs from seed to seed; what it is does not.
            let why: String = lines
                .nth(1)
                .unwrap_or("no panic")
                .chars()
                .take(72)
                .collect();
            match as_lowered {
                // Not a module to compare anything with, on any seed.
                _ if !valid => {
                    kept.stopped.entry(why).or_default().extend(next..seeds);
                    next = seeds;
                }
                _ if !passes_valid => {
                    kept.wrong.push(format!("after the passes: {why}"));
                    next = seeds;
                }
                Some(seed) if seed == next => {
                    let wrong = format!("seed {seed}: as lowered it ran; after the passes: {why}");
                    kept.wrong.push(wrong);
                }
                _ => kept.stopped.entry(why).or_default().push(next),
            }
            next += 1;
        }
        from = next.max(from + 1);
    }
    kept
}

/// A module of its own, which the slow tier names: with a folder of kept modules it takes minutes.
mod sample {
    #[test]
    fn the_kept_sample_computes_the_same_after_the_passes() {
        super::kept_sample();
    }
}

fn kept_sample() {
    let seeds = std::env::var("OPENRAGE_RDNA_SEEDS").map_or(12, |seeds| seeds.parse().unwrap());
    if let Some(file) = std::env::var_os("OPENRAGE_RDNA_ONE") {
        let from = std::env::var("OPENRAGE_RDNA_FROM")
            .unwrap()
            .parse()
            .unwrap();
        // A module of a large program nests deeper than a test's own stack holds.
        let run = move || one_kept_module(Path::new(&file), from..seeds);
        let ran = (std::thread::Builder::new().stack_size(1 << 30)).spawn(run);
        assert!(ran.unwrap().join().is_ok());
        return;
    }
    let Some(folder) = std::env::var_os("OPENRAGE_RDNA_SAMPLE") else {
        or_test_support::skip_corpus(
            "kept GTA VI modules computing the same after the optimiser",
            "OPENRAGE_RDNA_SAMPLE names no folder of kept modules",
        );
        return;
    };
    let mut files: Vec<_> = (std::fs::read_dir(&folder).expect("the folder of kept modules"))
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "module")
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no kept module in {folder:?}");
    let (mut ran, mut wrong) = (0, Vec::new());
    for file in &files {
        let name = file.file_stem().unwrap().to_string_lossy();
        let kept = kept_module(file, seeds);
        ran += usize::from(kept.equal[0] > 0);
        println!(
            "{name}: {}; equal on {} of {seeds} seeds ({} with a discard), computing {} for {}, \
             at least {} expressions reached; stopped by {:?}",
            kept.module,
            kept.equal[0],
            kept.equal[1],
            kept.computed[1],
            kept.computed[0],
            kept.reached,
            kept.stopped
        );
        wrong.extend(kept.wrong.iter().map(|wrong| format!("{name}: {wrong}")));
    }
    println!(
        "{ran} of {} modules ran to their end on a seed",
        files.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

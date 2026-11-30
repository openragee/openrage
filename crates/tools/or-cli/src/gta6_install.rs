//! `rpf scan-install`: every GTA VI archive under a folder scanned in turn as one cancellable job,
//! each tallied by the kinds `rpf scan` names, then the folder's totals; counts, and with
//! `--sample` a few offsets of each kind that `rpf scan-open` takes.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use or_io::container::rpf::{Rpf9Family, Rpf9NamesByCount, Rpf9Scan, Rpf9ScanFind};
use or_job::{Cancel, Step};
use or_title::install::gta6_files::{MOST_ARCHIVES, MOST_FOLDERS};

use crate::project::Failure::{self, Run, Usage};
use crate::rpf::{is_rpf9, scan_row, split_value};

/// The most offsets `--sample` prints of a kind, and the most of a kind an archive keeps.
const MOST_SAMPLE: usize = 10_000;
const MOST_KEPT: usize = 1 << 22;

/// How many bodies of each kind, by the row `rpf scan` tallies them under.
type Tally = BTreeMap<String, u64>;
/// The offsets of the bodies of each kind, in scan order, at most [`MOST_KEPT`] a kind.
type Kept = BTreeMap<String, Vec<u64>>;

pub(crate) fn cmd_scan_install(args: &[String]) -> Result<(), Failure> {
    let (kind, args) = split_value(args, "--kind").map_err(Usage)?;
    let (sample, args) = split_value(&args, "--sample").map_err(Usage)?;
    let sample = match sample {
        None => None,
        Some(n) => Some(
            (n.parse::<usize>().ok())
                .filter(|n| (1..=MOST_SAMPLE).contains(n))
                .ok_or_else(|| Usage(format!("--sample takes 1 to {MOST_SAMPLE}, not {n}")))?,
        ),
    };
    let [folder] = args.as_slice() else {
        return Err(Usage(
            "usage: rpf scan-install <folder> [--kind <kind>] [--sample <n>]".to_string(),
        ));
    };
    let root = Path::new(folder);
    if !root.is_dir() {
        return Err(Usage(format!("{folder} is not a folder")));
    }
    let (archives, cut) = archives_under(root);
    if archives.is_empty() {
        return Err(Run(format!("no GTA VI archive (RPF9) under {folder}")));
    }
    println!("  scan          {}", Rpf9ScanFind::ORIGIN);
    if cut {
        println!(
            "  cut           the walk stops at {MOST_FOLDERS} folders and {MOST_ARCHIVES} archives: those past them are not scanned"
        );
    }
    if let Some(kind) = &kind {
        println!("  kind          {kind}: only the bodies of that kind or family");
    }
    if let Some(n) = sample {
        println!(
            "  sample        at most {n} offsets of each kind an archive holds, evenly spaced"
        );
    }
    let admits = |find: &Rpf9ScanFind| admitted(kind.as_deref(), find);
    let cancel = super::jobs::on_interrupt();
    let progress = or_job::Progress::new();
    let mut ticker = super::jobs::Ticker::new(&progress);
    let mut totals = Tally::new();
    let report = or_job::run(archives, &cancel, &progress, |path| {
        ticker.tick();
        let label = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        progress.now_on(label.clone());
        let (tally, kept, ended) = tally_archive(&path, &cancel, &admits, sample.is_some());
        println!("archive: {label}");
        print_tally(&tally);
        if let Some(n) = sample {
            print_sample(&tally, &kept, n);
        }
        for (row, count) in &tally {
            *totals.entry(row.clone()).or_default() += count;
        }
        match ended {
            Ok(()) => Step::Done(0),
            Err(why) => {
                println!("  stopped       {why}: the counts above are of the bodies before it");
                Step::Failed(format!("{label}: {why}"))
            }
        }
    });
    ticker.finish(&report);
    println!(
        "every archive ({} of {} scanned)",
        report.counts.attempted, report.counts.total
    );
    print_tally(&totals);
    match (report.cancelled, report.failures.first()) {
        (true, _) => Err(Run("cancelled".to_string())),
        (false, Some(_)) => Err(Run(report.failures.join("; "))),
        (false, None) => Ok(()),
    }
}

/// Whether `kind`, a row `rpf scan` tallies or a family `rpf list --kind` names, admits `find`.
fn admitted(kind: Option<&str>, find: &Rpf9ScanFind) -> bool {
    kind.is_none_or(|k| k == scan_row(find) || Rpf9Family::parse(k) == Some(Rpf9Family::of(find)))
}

/// Every archive listed under `root` whose head is RPF9's, in the order listed, and whether the
/// walk stopped at a limit before it found them all.
fn archives_under(root: &Path) -> (Vec<PathBuf>, bool) {
    let listed = or_title::install::gta6_files::list(root);
    let named = listed.archives.into_iter().map(|archive| archive.path);
    let archives = named.filter(|path| is_rpf9(path)).collect();
    (archives, listed.truncated)
}

/// The bodies `admits` takes of the archive at `path`, by row, and their offsets where `keep`;
/// `Err` says why the scan stopped before the archive's end, the tally then being of what it
/// found before.
fn tally_archive(
    path: &Path,
    cancel: &Cancel,
    admits: &dyn Fn(&Rpf9ScanFind) -> bool,
    keep: bool,
) -> (Tally, Kept, Result<(), String>) {
    let (mut tally, mut kept) = (Tally::new(), Kept::new());
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) => return (tally, kept, Err(format!("open: {e}"))),
    };
    let scan = match Rpf9Scan::new(&file, 0..u64::MAX) {
        Ok(scan) => scan,
        Err(e) => return (tally, kept, Err(e.to_string())),
    };
    let mut by_count = Rpf9NamesByCount::default();
    for find in scan {
        if cancel.is_set() {
            return (tally, kept, Err("cancelled".to_string()));
        }
        match find {
            Ok(find) => {
                by_count.push(&find);
                if admits(&find) {
                    count(&mut tally, &mut kept, &find, keep);
                }
            }
            Err(e) => return (tally, kept, Err(e.to_string())),
        }
    }
    // The names placed by counting their header's entries, as `rpf scan` lists them.
    match by_count.place(&file) {
        Ok(placed) => (placed.iter())
            .filter(|names| admits(names))
            .for_each(|names| count(&mut tally, &mut kept, names, keep)),
        Err(e) => return (tally, kept, Err(e.to_string())),
    }
    (tally, kept, Ok(()))
}

/// Count `find` under its row, and keep its offset where `keep`.
fn count(tally: &mut Tally, kept: &mut Kept, find: &Rpf9ScanFind, keep: bool) {
    let row = scan_row(find);
    if keep {
        let offsets = kept.entry(row.clone()).or_default();
        if offsets.len() < MOST_KEPT {
            offsets.push(find.offset);
        }
    }
    *tally.entry(row).or_default() += 1;
}

fn print_tally(tally: &Tally) {
    println!("    {:<24}  {:>9}", "kind", "count");
    for (row, count) in tally {
        println!("    {row:<24}  {count:>9}");
    }
}

/// At most `n` offsets of each kind `kept` holds, evenly spaced, and where a kind held more
/// bodies than were kept, how many the offsets were drawn from.
fn print_sample(tally: &Tally, kept: &Kept, n: usize) {
    println!("    {:<24}  offsets", "sample");
    for (row, offsets) in kept {
        let picked: Vec<String> = (evenly(offsets, n).iter())
            .map(|at| format!("{at:#X}"))
            .collect();
        println!("    {row:<24}  {}", picked.join(" "));
        if tally
            .get(row)
            .is_some_and(|&count| count > offsets.len() as u64)
        {
            println!("    {:<24}  drawn from the first {}", "", offsets.len());
        }
    }
}

/// At most `n` of `all`, evenly spaced from the first.
fn evenly(all: &[u64], n: usize) -> Vec<u64> {
    match all.len() <= n {
        true => all.to_vec(),
        false => (0..n).map(|i| all[i * all.len() / n]).collect(),
    }
}

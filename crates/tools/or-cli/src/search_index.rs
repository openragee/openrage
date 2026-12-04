//! `index build|update|status` and `search --index`: the search index of an install kept in the
//! configuration folder, built once and asked without reading the install again.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use or_title::install::search_index::{
    self, BuildOptions, BuildProgress, Kind, Query, SearchIndex,
};

use super::keys::resolve_crypto;
use super::usage_error;

const USAGE: &str = "\
Usage: openrage-cli index build|update|status --install DIR [--metadata] [--keys FILE] [--json]
       openrage-cli search --index QUERY --install DIR [--kind KINDS] [--lang LANG] [--limit N] [--json]

  build     walk the whole install and write its index
  update    reopen only the files on disk whose size or time changed
  status    say whether the install is indexed, when, and how large the index is
  --metadata  also write each binary metadata file (PSO, RBF) as XML and index it
  --kind      names,hashes,text,game-text,metadata (default: every kind)
  --lang      keep game text whose language contains LANG
  A QUERY that spells a hash (0x1234ABCD, sixteen hex digits, a decimal signed or not) also
  finds the names and text keys that hash to it.";

/// How many hits a query prints unless `--limit` says otherwise.
const DEFAULT_LIMIT: usize = 200;

struct Args {
    install: Option<PathBuf>,
    keys: Option<PathBuf>,
    metadata: bool,
    kinds: Vec<Kind>,
    lang: Option<String>,
    limit: usize,
    json: bool,
    words: Vec<String>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args {
        install: None,
        keys: None,
        metadata: false,
        kinds: Vec::new(),
        lang: None,
        limit: DEFAULT_LIMIT,
        json: false,
        words: Vec::new(),
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |flag: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match arg.as_str() {
            "--install" | "--game" => parsed.install = Some(PathBuf::from(value(arg)?)),
            "--keys" => parsed.keys = Some(PathBuf::from(value(arg)?)),
            "--metadata" => parsed.metadata = true,
            "--json" => parsed.json = true,
            "--index" => {}
            "--lang" => parsed.lang = Some(value(arg)?),
            "--limit" => {
                let raw = value(arg)?;
                parsed.limit = raw
                    .parse()
                    .map_err(|_| format!("--limit {raw} is no number"))?;
            }
            "--kind" => {
                for word in value(arg)?
                    .split(',')
                    .map(str::trim)
                    .filter(|w| !w.is_empty())
                {
                    let kind =
                        Kind::from_word(word).ok_or_else(|| format!("--kind {word} is no kind"))?;
                    parsed.kinds.push(kind);
                }
            }
            "-h" | "--help" => return Err(String::new()),
            flag if flag.starts_with("--") => return Err(format!("unknown flag {flag}")),
            word => parsed.words.push(word.to_owned()),
        }
    }
    Ok(parsed)
}

fn usage(msg: &str) -> ExitCode {
    if msg.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    eprintln!("{USAGE}");
    usage_error(msg)
}

/// The install and its index file, or why there are none.
fn located(args: &Args) -> Result<(PathBuf, PathBuf), String> {
    let root = args.install.clone().ok_or("--install DIR is needed")?;
    if !root.is_dir() {
        return Err(format!("{} is no folder", root.display()));
    }
    let config = or_title::config::config_dir().ok_or("there is no configuration folder")?;
    let out = search_index::index_path(&config, &root);
    Ok((root, out))
}

/// `index build|update|status`.
pub fn run(args: &[String]) -> ExitCode {
    let Some((verb, rest)) = args.split_first() else {
        return usage("give build, update or status");
    };
    let parsed = match parse(rest) {
        Ok(parsed) => parsed,
        Err(msg) => return usage(&msg),
    };
    let (root, out) = match located(&parsed) {
        Ok(found) => found,
        Err(msg) => return usage(&msg),
    };
    let done = match verb.as_str() {
        "build" => build(&root, &out, &parsed, false),
        "update" => build(&root, &out, &parsed, true),
        "status" => status(&out, parsed.json),
        other => return usage(&format!("unknown verb {other}")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn build(root: &Path, out: &Path, args: &Args, update: bool) -> Result<(), String> {
    let previous = match update {
        true => match SearchIndex::open(out) {
            Ok(index) => Some(index),
            Err(e) => {
                eprintln!("no index to update ({e}); building it whole");
                None
            }
        },
        false => None,
    };
    let metadata = args.metadata || previous.as_ref().is_some_and(|p| p.info.metadata);
    // An index built with the other metadata choice is built again whole.
    let previous = previous.filter(|p| p.info.metadata == metadata);
    if metadata {
        crate::meta::schema();
    }
    let resolved = resolve_crypto(root, args.keys.as_deref());
    for note in &resolved.notes {
        eprintln!("{note}");
    }
    let options = BuildOptions { metadata };
    let progress = BuildProgress::default();
    let stop = AtomicBool::new(false);
    let finished = AtomicBool::new(false);
    let began = Instant::now();
    let built = std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut said = Instant::now();
            while !finished.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(200));
                if said.elapsed() >= Duration::from_secs(5) {
                    said = Instant::now();
                    eprintln!(
                        "{} of {} file(s) on disk, {} record(s), {} carried",
                        progress.done.load(Ordering::Relaxed),
                        progress.total.load(Ordering::Relaxed),
                        progress.records.load(Ordering::Relaxed),
                        progress.carried.load(Ordering::Relaxed),
                    );
                }
            }
        });
        let built = search_index::build(
            root,
            out,
            resolved.provider,
            options,
            previous.as_ref(),
            &progress,
            &stop,
        );
        finished.store(true, Ordering::Relaxed);
        built
    });
    let summary = built.map_err(|e| e.to_string())?;
    if args.json {
        let json = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
        println!("{json}");
    } else {
        println!(
            "{} record(s) from {} file(s) on disk, {} carried unchanged, {} bytes, in {:.1} s",
            summary.records,
            summary.sources,
            summary.carried,
            summary.bytes,
            began.elapsed().as_secs_f64()
        );
        if summary.ciphered_text > 0 {
            println!(
                "{} ciphered text table(s) named but not read",
                summary.ciphered_text
            );
        }
        for warning in &summary.warnings {
            eprintln!("warning: {warning}");
        }
        println!("{}", out.display());
    }
    Ok(())
}

fn status(out: &Path, json: bool) -> Result<(), String> {
    let index = match SearchIndex::open(out) {
        Ok(index) => index,
        Err(e) if !out.exists() => return Err(format!("the install has no index yet ({e})")),
        Err(e) => return Err(e.to_string()),
    };
    let info = &index.info;
    if json {
        let value = serde_json::json!({
            "root": info.root,
            "built": info.built,
            "metadata": info.metadata,
            "bytes": info.bytes,
            "records": index.records(),
            "sources": index.sources().len(),
            "languages": index.languages(),
            "file": out,
        });
        println!("{value:#}");
    } else {
        println!("install    {}", info.root.display());
        println!("built      {} (Unix seconds)", info.built);
        println!("records    {}", index.records());
        println!("files      {}", index.sources().len());
        println!("metadata   {}", if info.metadata { "yes" } else { "no" });
        println!("languages  {}", index.languages().join(", "));
        println!("size       {} bytes", info.bytes);
        println!("file       {}", out.display());
    }
    Ok(())
}

/// `search --index QUERY`.
pub fn run_search(args: &[String]) -> ExitCode {
    let parsed = match parse(args) {
        Ok(parsed) => parsed,
        Err(msg) => return usage(&msg),
    };
    let (root, out) = match located(&parsed) {
        Ok(found) => found,
        Err(msg) => return usage(&msg),
    };
    let text = parsed.words.join(" ");
    if text.trim().is_empty() {
        return usage("give the words, the name or the hash to find");
    }
    let index = match SearchIndex::open(&out) {
        Ok(index) => index,
        Err(e) => {
            eprintln!(
                "Error: no index of {} ({e}); run `openrage-cli index build --install {}` first",
                root.display(),
                root.display()
            );
            return ExitCode::FAILURE;
        }
    };
    let query = Query {
        text: &text,
        kinds: &parsed.kinds,
        lang: parsed.lang.as_deref(),
        limit: parsed.limit,
    };
    let hits = match index.search(&query) {
        Ok(hits) => hits,
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::FAILURE;
        }
    };
    if parsed.json {
        match serde_json::to_string_pretty(&hits) {
            Ok(json) => println!("{json}"),
            Err(e) => {
                eprintln!("Error: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        for hit in &hits {
            let offsets: Vec<String> = hit.offsets.iter().map(u32::to_string).collect();
            println!(
                "{}\t{}\t{}\t{}",
                hit.kind.word(),
                hit.tree_path(),
                offsets.join(","),
                hit.snippet
            );
        }
        eprintln!("{} hit(s)", hits.len());
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_search_line_reads_its_query_kinds_and_flags() {
        let args: Vec<String> = [
            "--index",
            "railgun",
            "--kind",
            "text,game-text",
            "--json",
            "--install",
            "x",
        ]
        .map(String::from)
        .to_vec();
        let parsed = super::parse(&args).expect("it parses");
        assert_eq!(parsed.words, vec!["railgun".to_owned()]);
        assert_eq!(parsed.kinds, vec![super::Kind::Text, super::Kind::GameText]);
        assert!(parsed.json);
        assert!(super::parse(&["--kind".to_owned(), "colour".to_owned()]).is_err());
    }
}

//! `openrage-cli awc decode-check`: every GTA VI stream of a container decoded in memory, and only
//! whether it decoded, its samples and its peak printed; no audio is written, and a refusal fails.

use std::process::ExitCode;

use or_io::awc::{AwcFile, AwcKey};
use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind};

pub fn run(args: &[String]) -> ExitCode {
    let (limit, args) = match super::rpf::split_limit(args) {
        Ok(split) => split,
        Err(e) => return usage(&e),
    };
    let bytes = match args.as_slice() {
        [path] => std::fs::read(path).map_err(|e| format!("read {path}: {e}")),
        [path, offset] => match super::rpf::parse_offset(offset) {
            Ok(offset) => body(path, offset, limit),
            Err(e) => return usage(&e),
        },
        _ => return usage("decode-check needs <file.awc>, or <archive.rpf> <offset>"),
    };
    let awc = bytes.and_then(|b| AwcFile::parse(&b, AwcKey::default()).map_err(|e| e.to_string()));
    match awc {
        Ok(awc) => {
            let lines = check(&awc);
            lines.iter().for_each(|line| println!("{line}"));
            if refused(&lines) {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage(why: &str) -> ExitCode {
    eprintln!("Error: {why}");
    eprintln!("usage: openrage-cli awc decode-check <file.awc>");
    eprintln!("       openrage-cli awc decode-check <archive.rpf> <offset> [--limit <bytes>]");
    ExitCode::from(2)
}

/// The audio container body at `offset` of the GTA VI archive at `path`, read to `limit` bytes.
fn body(path: &str, offset: u64, limit: u64) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("open {path}: {e}"))?;
    let (find, bytes) = read_rpf9_body(&file, offset, limit).map_err(|e| e.to_string())?;
    match find.kind {
        Rpf9BodyKind::Awc { .. } => Ok(bytes),
        _ => Err(format!("the body at {offset:#X} is no audio container")),
    }
}

/// A line per Opus stream of `awc`, or per channel of a multi-channel source: whether it decoded,
/// its samples per channel and its peak.
fn check(awc: &AwcFile) -> Vec<String> {
    let mut lines = Vec::new();
    for (at, stream) in awc.streams.iter().enumerate() {
        let groups = match or_media::awc::opus_groups(awc, at) {
            Ok(groups) => groups,
            Err(e) => {
                lines.push(format!("{:08X}  refused  {e}", stream.id));
                continue;
            }
        };
        if groups.is_empty() && stream.coded_format().is_ok_and(|f| f.is_some()) {
            lines.push(match coded(awc, at) {
                Ok(pcm) => format!(
                    "{:08X}  decoded  {} samples  peak {}",
                    stream.id,
                    pcm.len(),
                    peak(&pcm)
                ),
                Err(e) => format!("{:08X}  refused  {e}", stream.id),
            });
            continue;
        }
        for group in groups {
            lines.push(match or_media::opus::decode(&group) {
                Ok(pcm) => format!(
                    "{:08X}  decoded  {} samples  peak {}",
                    group.id,
                    pcm.len() / usize::from(group.channels.max(1)),
                    peak(&pcm)
                ),
                Err(e) => format!("{:08X}  refused  {e}", group.id),
            });
        }
    }
    if lines.is_empty() {
        lines.push("no Opus stream".to_string());
    }
    lines
}

/// Whether a line [`check`] printed says it refused a stream.
fn refused(lines: &[String]) -> bool {
    lines.iter().any(|line| line.contains("  refused  "))
}

/// A mono PCM16, XMA or codec-2 stream decoded through the table, as the app plays it.
fn coded(awc: &AwcFile, at: usize) -> Result<Vec<i16>, or_media::MediaError> {
    let source = or_media::awc::open(awc, AwcKey::default(), at)?;
    source.audio(&or_media::Decoders::new())?.read_all_i16()
}

/// The peak of `pcm` in the scale a container states one: min(2·|s|, 65,535) over every channel.
fn peak(pcm: &[i16]) -> u32 {
    let doubled = pcm.iter().map(|s| 2 * u32::from(s.unsigned_abs()));
    doubled.max().unwrap_or(0).min(u32::from(u16::MAX))
}

/// A container of one mono Opus stream `id` stating `samples`: its format record, its packets in
/// one 2,048-byte packet, a peak chunk and a seek table.
#[cfg(test)]
pub(crate) fn opus_container(id: u32, packets: &[Vec<u8>], samples: u32) -> Vec<u8> {
    let mut data = Vec::new();
    for p in packets {
        data.extend((p.len() as u16).to_le_bytes());
        data.extend(p);
    }
    assert!(data.len() <= 2048, "the packets fill one 2,048-byte packet");
    data.resize(2048, 0);
    let mut record = vec![0u8; 32];
    record[0x00..0x04].copy_from_slice(&samples.to_le_bytes());
    record[0x04..0x08].copy_from_slice(&(-1i32).to_le_bytes());
    record[0x08..0x0A].copy_from_slice(&48_000u16.to_le_bytes());
    record[0x0C..0x10].copy_from_slice(&samples.to_le_bytes());
    (record[0x1C], record[0x1D]) = (11, 1);
    let last = 960 * (packets.len() as u32 - 1);
    let seek: Vec<u8> = [0u32, last].iter().flat_map(|w| w.to_le_bytes()).collect();
    let chunks = [
        (0x76u64, record),
        (0x55, data),
        (0xA3, seek),
        (0x36, vec![0; 4]),
    ];
    single(id, &chunks)
}

/// A container of one stream `id` holding `chunks`, flag bit 1 set.
#[cfg(test)]
fn single(id: u32, chunks: &[(u64, Vec<u8>)]) -> Vec<u8> {
    let tables = 16 + 4 + chunks.len() * 8;
    let mut out = b"ADAT".to_vec();
    let words = [
        0xFF02_0001u32,
        1,
        tables as u32,
        (chunks.len() as u32) << 29 | id,
    ];
    words.iter().for_each(|w| out.extend(w.to_le_bytes()));
    let mut at = tables;
    for (kind, payload) in chunks {
        out.extend((kind << 56 | (payload.len() as u64) << 28 | at as u64).to_le_bytes());
        at += payload.len();
    }
    chunks.iter().for_each(|(_, payload)| out.extend(payload));
    out
}

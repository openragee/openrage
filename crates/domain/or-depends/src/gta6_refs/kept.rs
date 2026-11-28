//! An install's reference index as it is kept on disk, an archive at a time: an archive whose size,
//! table hash and count of known names are what is kept is not read again.
//!
//! ⚠ What is kept is read from the user's install, so it is written only under the user's
//! configuration or a path the user gives, never into the repository.

use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use super::{Expect, Facts, Key, Place, Stated};

const MAGIC: &[u8; 8] = b"ORG6REFS";
/// The version of the layout below: a change to it takes another.
const VERSION: u32 = 1;

/// What was read of one archive or loose texture pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// Its path under the install, `/`-separated.
    pub file: String,
    pub size: u64,
    /// The hash of its decrypted table; a loose pack's modification time in seconds.
    pub table: u64,
    /// How many names the resolver knew when it was read, which its paths were named with.
    pub names: u64,
    pub facts: Vec<Facts>,
}

/// Every archive read of an install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Kept {
    pub archives: Vec<Archive>,
}

impl Kept {
    /// What is kept of `file`, where it was read at this `size`, `table` and count of `names`.
    pub fn archive(&self, file: &str, size: u64, table: u64, names: u64) -> Option<&Archive> {
        (self.archives.iter())
            .find(|a| a.file == file && a.size == size && a.table == table && a.names == names)
    }

    /// Every file's facts, archive after archive.
    pub fn facts(&self) -> Vec<Facts> {
        (self.archives.iter())
            .flat_map(|archive| archive.facts.iter().cloned())
            .collect()
    }
}

/// What is kept at `path`; nothing where none is kept, and an error where what is kept does not read.
pub fn load(path: &Path) -> io::Result<Kept> {
    match fs::read(path) {
        Ok(bytes) => decode(&bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Kept::default()),
        Err(e) => Err(e),
    }
}

/// Keeps `kept` at `path`, through a file beside it renamed over it.
pub fn save(path: &Path, kept: &Kept) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let partial = path.with_extension("partial");
    {
        let mut out = BufWriter::new(fs::File::create(&partial)?);
        out.write_all(&encode(kept))?;
        out.flush()?;
    }
    fs::rename(&partial, path)
}

pub fn encode(kept: &Kept) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&VERSION.to_le_bytes());
    count(&mut out, kept.archives.len());
    for archive in &kept.archives {
        text(&mut out, &archive.file);
        for word in [archive.size, archive.table, archive.names] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        count(&mut out, archive.facts.len());
        for facts in &archive.facts {
            text(&mut out, &facts.place.file);
            count(&mut out, facts.place.inner.len());
            for part in &facts.place.inner {
                text(&mut out, part);
            }
            text(&mut out, &facts.kind);
            count(&mut out, facts.provides.len());
            for (expect, key) in &facts.provides {
                named(&mut out, *expect, *key);
            }
            count(&mut out, facts.states.len());
            for stated in &facts.states {
                named(&mut out, stated.expect, stated.key);
            }
        }
    }
    out
}

pub fn decode(bytes: &[u8]) -> io::Result<Kept> {
    let mut at = Reader { bytes, at: 0 };
    if at.take(MAGIC.len())? != MAGIC {
        return Err(bad("it is no kept reference index"));
    }
    if at.u32()? != VERSION {
        return Err(bad("it is a kept reference index of another version"));
    }
    let mut archives = Vec::new();
    for _ in 0..at.count(8)? {
        let file = at.text()?;
        let (size, table, names) = (at.u64()?, at.u64()?, at.u64()?);
        let mut facts = Vec::new();
        for _ in 0..at.count(16)? {
            let place_file = at.text()?;
            let inner = (0..at.count(4)?)
                .map(|_| at.text())
                .collect::<io::Result<_>>()?;
            let kind = at.text()?;
            let provides = (0..at.count(10)?)
                .map(|_| at.named())
                .collect::<io::Result<_>>()?;
            let states = (0..at.count(10)?)
                .map(|_| at.named().map(|(expect, key)| Stated { expect, key }))
                .collect::<io::Result<_>>()?;
            facts.push(Facts {
                place: Place {
                    file: place_file,
                    inner,
                },
                kind,
                provides,
                states,
            });
        }
        archives.push(Archive {
            file,
            size,
            table,
            names,
            facts,
        });
    }
    if at.at != bytes.len() {
        return Err(bad("bytes follow the last archive"));
    }
    Ok(Kept { archives })
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

fn count(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&(n as u32).to_le_bytes());
}

fn text(out: &mut Vec<u8>, text: &str) {
    count(out, text.len());
    out.extend_from_slice(text.as_bytes());
}

/// A kind's code, a key's width as 4 or 8, and the key in 8 bytes.
fn named(out: &mut Vec<u8>, expect: Expect, key: Key) {
    let (width, value) = match key {
        Key::H32(hash) => (4u8, u64::from(hash)),
        Key::H64(hash) => (8u8, hash),
    };
    out.extend_from_slice(&[expect.code(), width]);
    out.extend_from_slice(&value.to_le_bytes());
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> io::Result<&[u8]> {
        let end = (self.at.checked_add(n))
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| bad("it ends inside a record"))?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    fn u32(&mut self) -> io::Result<u32> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn u64(&mut self) -> io::Result<u64> {
        let mut word = [0u8; 8];
        word.copy_from_slice(self.take(8)?);
        Ok(u64::from_le_bytes(word))
    }

    /// A count of records of at least `least` bytes each, refused where the bytes left cannot hold them.
    fn count(&mut self, least: usize) -> io::Result<usize> {
        let n = self.u32()? as usize;
        if n.saturating_mul(least) > self.bytes.len() - self.at {
            return Err(bad("a count runs past the end"));
        }
        Ok(n)
    }

    fn text(&mut self) -> io::Result<String> {
        let n = self.count(1)?;
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| bad("a path is not UTF-8"))
    }

    fn named(&mut self) -> io::Result<(Expect, Key)> {
        let head = self.take(2)?;
        let (code, width) = (head[0], head[1]);
        let expect = Expect::from_code(code).ok_or_else(|| bad("a kind of name no code names"))?;
        let value = self.u64()?;
        let key = match width {
            4 => Key::H32(u32::try_from(value).map_err(|_| bad("a 32-bit name is wider"))?),
            8 => Key::H64(value),
            _ => return Err(bad("a name is neither 4 nor 8 bytes wide")),
        };
        Ok((expect, key))
    }
}

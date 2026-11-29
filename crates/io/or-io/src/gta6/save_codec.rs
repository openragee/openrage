//! The story save's payload codec: the LZ4 block stream the ASAV payload holds between its
//! PKCS#7-style pad and its 32-byte MAC, measured on the Xbox build and on real saves.
//!
//! A story save's file `0` is `[ASAV header][encrypted body][tag]`. The body, after the
//! [`SaveCipher`] XOR, is `[LZ4 stream][pad]`: the LZ4 block format (tokens of a literal count and
//! a match length, little-endian 16-bit match offsets, `0xFF` length extensions) and a pad of the
//! pad's own length, 1..=16 bytes. The 32-byte tag is clear: an HMAC-SHA-256 over the header and
//! the encrypted body, see [`save_tag`]. The decompressed stream is the `JSAV` container [`Jsav`]
//! reads. [`StorySave`] opens and saves the whole file, and [`story_meta`] rewrites file `1`.
//!
//! The codec was measured two ways: the game's own decompressor at `0x142220A50` in
//! `game_scarlett_master.exe`, driven on the decrypted payload of a real save, returns the same
//! bytes this module does, byte for byte; and a stream this module compresses, written back
//! through the whole payload pipeline, decodes to the same `JSAV` through that same game code.
//! The game's own compressor at `0x142220330` declines inputs of 64KiB and more, so the real
//! saves' streams were made by a sibling encoder; any valid LZ4 block stream loads, because the
//! decompressor is the standard one.

use crate::gta6::save::{
    asav_checksum, rage_joaat_signed, AsavHeader, Block, Jsav, SaveError, ASAV_HEADER,
};
use crate::gta6::save_crypto::SaveCipher;
use crate::gta6::save_stats::{ProgressDone, Stats, STATS_BLOCK};

/// Why a payload is not decoded, or not encoded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodecError {
    #[error("the story save's header: {0}")]
    Header(SaveError),
    #[error("the ASAV header states kind {kind}, not the 1 of a story save")]
    NotStory { kind: u32 },
    #[error(
        "the header states the file ends at {end} bytes, which is past its {len} bytes or leaves \
         no whole 16-byte blocks and 32-byte tag after the header"
    )]
    End { end: u64, len: usize },
    #[error("the 32-byte tag is not the HMAC of the header and the encrypted body; the game refuses the file")]
    Tag,
    #[error("file `1` is {len} bytes, short of the {META} it states")]
    MetaTruncated { len: usize },
    #[error("file `1` states checksum {found:#010x} at 0x0C, its fields hash to {computed:#010x}")]
    MetaChecksum { found: u32, computed: u32 },
    #[error("the LZ4 stream is malformed: {why} at {at}")]
    Malformed { why: &'static str, at: usize },
    #[error("the LZ4 stream decodes to {decoded} bytes, which is past the {cap} byte limit")]
    TooLarge { decoded: usize, cap: usize },
    #[error("the pad at the payload's end is {found}, which is not 1..=16, or its bytes are not the pad")]
    BadPad { found: u8 },
    #[error(
        "the payload's body ends at {len} bytes, before a pad and a 32-byte MAC could end there"
    )]
    TooShort { len: usize },
    #[error("the decompressed stream is not a JSAV: {0}")]
    NotJsav(#[from] crate::gta6::save::SaveError),
}

/// The 32-byte MAC the security singleton verifies at the payload's end.
pub const MAC: usize = 32;

/// The size a decompressed story save is refused past: the game's container buffers are sized
/// in megabytes, and every real save decodes to under one and a half.
pub const DECOMPRESS_CAP: usize = 1 << 24;

/// Decode the LZ4 block format as the game's `LZ4_decompress_safe` at `0x142220A50` does, with
/// the one deviation that build allows: a match offset of zero fills the match with the zeroed
/// bytes the destination was cleared to before the decode.
pub fn lz4_decompress(src: &[u8], cap: usize) -> Result<Vec<u8>, CodecError> {
    let malformed = |why: &'static str, at: usize| CodecError::Malformed { why, at };
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let token = src[i];
        i += 1;
        let mut literals = token as usize >> 4;
        if literals >= 15 {
            loop {
                let more = *src
                    .get(i)
                    .ok_or(malformed("a literal length runs past the stream", i))?;
                i += 1;
                literals += more as usize;
                if more != 0xFF {
                    break;
                }
            }
        }
        let end = i
            .checked_add(literals)
            .filter(|end| *end <= src.len())
            .ok_or(malformed("the literals run past the stream", i))?;
        if out.len() + literals > cap {
            return Err(CodecError::TooLarge {
                decoded: out.len() + literals,
                cap,
            });
        }
        out.extend_from_slice(&src[i..end]);
        i = end;
        if i == src.len() {
            return Ok(out); // the last sequence: literals alone, no match
        }
        let offset = u16::from_le_bytes(std::array::from_fn(|k| {
            *src.get(i + k)
                .ok_or(malformed("a match offset runs past the stream", i + k))
                .unwrap()
        })) as usize;
        i += 2;
        let mut matchlen = (token & 0xF) as usize + 4;
        if token & 0xF == 15 {
            loop {
                let more = *src
                    .get(i)
                    .ok_or(malformed("a match length runs past the stream", i))?;
                i += 1;
                matchlen += more as usize;
                if more != 0xFF {
                    break;
                }
            }
        }
        if offset > out.len() {
            return Err(malformed(
                "a match offset reaches before the output's start",
                i - 2,
            ));
        }
        let out_end = out.len() + matchlen;
        if out_end > cap {
            return Err(CodecError::TooLarge {
                decoded: out_end,
                cap,
            });
        }
        if offset == 0 {
            out.resize(out_end, 0);
        } else {
            let start = out_end - matchlen;
            out.resize(out_end, 0);
            for k in 0..matchlen {
                let byte = out[start + k - offset];
                out[start + k] = byte;
            }
        }
    }
    Ok(out)
}

/// The LZ4 block format's shortest match, and the longest offset a 16-bit field can state.
const MIN_MATCH: usize = 4;
const MAX_OFFSET: usize = 0xFFFF;

/// Compress `bytes` to the LZ4 block format the game's decompressor reads: a greedy hash match
/// over a 64KiB window, the shape the reference encoder produces. The output is a valid stream
/// for the game, though not the byte-for-byte stream the game's own encoder would have made;
/// any valid stream decodes.
pub fn lz4_compress(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() / 2 + 16);
    // The hash table holds the position of the last 4 bytes that hashed to each slot.
    let mut table = vec![usize::MAX; 1 << 12];
    let hash = |at: usize| {
        let word = u32::from_le_bytes(std::array::from_fn(|k| {
            bytes.get(at + k).copied().unwrap_or(0)
        }));
        (word.wrapping_mul(2654435761) >> 20) as usize & ((1 << 12) - 1)
    };
    // A length of 15 or more takes extension bytes after the token's nibble, ending on one below 255.
    let extend = |out: &mut Vec<u8>, n: usize| {
        if n >= 15 {
            let mut rest = n - 15;
            while rest >= 255 {
                out.push(255);
                rest -= 255;
            }
            out.push(rest as u8);
        }
    };
    // The reference decoder's end rules: no match starts in the last 12 bytes, and the last 5 are literals.
    let match_end = bytes.len().saturating_sub(LAST_LITERALS);
    let mut literals_start = 0usize;
    let mut at = 0usize;
    while at + MATCH_START_LIMIT <= bytes.len() {
        let h = hash(at);
        let candidate = table[h];
        table[h] = at;
        let matches = candidate != usize::MAX
            && at - candidate <= MAX_OFFSET
            && bytes[candidate..candidate + MIN_MATCH] == bytes[at..at + MIN_MATCH];
        if !matches {
            at += 1;
            continue;
        }
        // The pending literals, then this match.
        let literals = at - literals_start;
        let mut matchlen = MIN_MATCH;
        while at + matchlen < match_end && bytes[candidate + matchlen] == bytes[at + matchlen] {
            matchlen += 1;
        }
        let coded = matchlen - MIN_MATCH;
        out.push(((literals.min(15) as u8) << 4) | coded.min(15) as u8);
        extend(&mut out, literals);
        out.extend_from_slice(&bytes[literals_start..at]);
        out.extend_from_slice(&((at - candidate) as u16).to_le_bytes());
        extend(&mut out, coded);
        at += matchlen;
        literals_start = at;
    }
    // The last literals, with no match after them.
    let literals = bytes.len() - literals_start;
    if literals > 0 {
        out.push((literals.min(15) as u8) << 4);
        extend(&mut out, literals);
        out.extend_from_slice(&bytes[literals_start..]);
    }
    out
}

/// The LZ4 block format's end rules: the bytes at the end no match may start in, and that are always literals.
const MATCH_START_LIMIT: usize = 12;
const LAST_LITERALS: usize = 5;

/// The payload of a story save as the cipher leaves it: `body` is the payload without its
/// 32-byte MAC, holding `[LZ4 stream][pad]`. Returns the decompressed `JSAV`.
pub fn decode(body: &[u8]) -> Result<Jsav, CodecError> {
    let pad = match body.len().checked_sub(1).filter(|at| *at >= MAC) {
        Some(at) => body[at],
        None => {
            return Err(CodecError::TooShort {
                len: body.len() + MAC,
            })
        }
    };
    if !(1..=16).contains(&pad) || body[body.len() - pad as usize..] != vec![pad; pad as usize] {
        return Err(CodecError::BadPad { found: pad });
    }
    let stream = &body[..body.len() - pad as usize];
    let jsav = lz4_decompress(stream, DECOMPRESS_CAP)?;
    Jsav::open(&jsav).map_err(CodecError::NotJsav)
}

/// The payload as the cipher takes it back: `jsav` compressed, padded to the cipher's 16-byte
/// block with the pad's own length, and `mac` — the 32 bytes the save carried, or zeros — after.
pub fn encode(jsav: &[u8], mac: [u8; MAC]) -> Vec<u8> {
    let stream = lz4_compress(jsav);
    let pad = 16 - stream.len() % 16;
    let mut payload = stream;
    payload.extend(std::iter::repeat_n(pad as u8, pad));
    payload.extend_from_slice(&mac);
    payload
}

/// The SHA-256 state after the tag key's inner pad block, read from the Xbox build 1.0.2.1.
const TAG_INNER: [u32; 8] = [
    0x4710_EAAA,
    0x037C_CC2C,
    0x6F09_51E4,
    0xF47E_5CAB,
    0x4336_B48A,
    0xD406_CCBD,
    0xFFB0_6142,
    0x3AB1_2B69,
];
/// The SHA-256 state after the tag key's outer pad block, read from the Xbox build 1.0.2.1.
const TAG_OUTER: [u32; 8] = [
    0x249F_1D72,
    0x38AF_7FB4,
    0xFB75_1A8B,
    0x18CC_9974,
    0x1983_CA88,
    0x9600_194A,
    0x1F42_3665,
    0x81B1_7751,
];

/// SHA-256 carried on from `state`, which has already absorbed one 64-byte block, over `message`.
fn sha256_resume(mut state: [u32; 8], message: &[u8]) -> [u8; 32] {
    use sha2::digest::generic_array::GenericArray;
    let bits = (64 + message.len() as u64) * 8;
    let mut padded = message.to_vec();
    padded.push(0x80);
    padded.resize((padded.len() + 8).next_multiple_of(64) - 8, 0);
    padded.extend_from_slice(&bits.to_be_bytes());
    let blocks: Vec<_> = (padded.as_chunks::<64>().0.iter())
        .map(|block| GenericArray::clone_from_slice(block))
        .collect();
    sha2::compress256(&mut state, &blocks);
    let mut digest = [0u8; 32];
    for (out, word) in digest.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *out = word.to_be_bytes();
    }
    digest
}

/// The 32-byte tag a story save's file `0` ends with: the HMAC-SHA-256 of the bytes before it.
pub fn save_tag(covered: &[u8]) -> [u8; MAC] {
    sha256_resume(TAG_OUTER, &sha256_resume(TAG_INNER, covered))
}

/// A GTA VI story save's file `0`: its ASAV header and the `JSAV` its encrypted body holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorySave {
    header: AsavHeader,
    /// The header's bytes: the slot field holds live data after its terminator that
    /// [`AsavHeader`] does not carry, so a save restates only the sizes and the checksum.
    head: [u8; ASAV_HEADER],
    pub jsav: Jsav,
}

impl StorySave {
    /// The story save `file` holds, its header checksum and its tag verified.
    pub fn open(file: &[u8], cipher: &SaveCipher) -> Result<Self, CodecError> {
        let header = AsavHeader::read(file).map_err(CodecError::Header)?;
        if header.kind != 1 {
            return Err(CodecError::NotStory { kind: header.kind });
        }
        // The file's logical end is stated at 0x168; the encrypted body is whole cipher blocks.
        let end = (usize::try_from(header.size_again).ok())
            .filter(|end| *end <= file.len())
            .filter(|end| {
                (end.checked_sub(ASAV_HEADER + MAC)).is_some_and(|body| body > 0 && body % 16 == 0)
            })
            .ok_or(CodecError::End {
                end: header.size_again,
                len: file.len(),
            })?;
        let (covered, tag) = file[..end].split_at(end - MAC);
        if save_tag(covered) != tag {
            return Err(CodecError::Tag);
        }
        let jsav = decode(&cipher.crypt(&covered[ASAV_HEADER..]))?;
        let mut head = [0u8; ASAV_HEADER];
        head.copy_from_slice(&file[..ASAV_HEADER]);
        Ok(Self { header, head, jsav })
    }

    /// The header as the file states it.
    pub fn header(&self) -> &AsavHeader {
        &self.header
    }

    /// The file: the `JSAV` compressed, padded and encrypted after a header restated for it, then the tag.
    pub fn save(&self, cipher: &SaveCipher) -> Result<Vec<u8>, CodecError> {
        let jsav = self.jsav.save()?;
        let mut body = lz4_compress(&jsav);
        let stream = body.len();
        let pad = 16 - stream % 16;
        body.resize(stream + pad, pad as u8);
        let word = |n: usize| u32::try_from(n).map_err(|_| CodecError::Header(SaveError::TooLarge));
        let mut head = self.head;
        let mut put =
            |at: usize, value: u32| head[at..at + 4].copy_from_slice(&value.to_le_bytes());
        put(0x18, word(ASAV_HEADER + stream)?);
        // The game states the unpacked size as the end it would have after the header, as at 0x18.
        put(0x1C, word(ASAV_HEADER + jsav.len())?);
        put(0x168, word(ASAV_HEADER + body.len() + MAC)?);
        let checksum = asav_checksum(&head);
        head[0x160..0x164].copy_from_slice(&checksum.to_le_bytes());
        let mut out = head.to_vec();
        out.extend_from_slice(&cipher.crypt(&body));
        let tag = save_tag(&out);
        out.extend_from_slice(&tag);
        Ok(out)
    }

    fn stats_block(&mut self) -> Result<&mut Block, SaveError> {
        (self.jsav.code.iter_mut().chain(&mut self.jsav.script))
            .find(|block| block.hash == STATS_BLOCK)
            .ok_or(SaveError::NoValue {
                path: format!("the statistics block {STATS_BLOCK:#010x}"),
            })
    }

    /// The statistics block's stats, each found by its key.
    pub fn stats(&self) -> Result<Stats, SaveError> {
        let block = (self.jsav.blocks().find(|block| block.hash == STATS_BLOCK)).ok_or(
            SaveError::NoValue {
                path: format!("the statistics block {STATS_BLOCK:#010x}"),
            },
        )?;
        Stats::read(block)
    }

    /// Write the values `stats` changed into the statistics block; every other byte is kept.
    pub fn write_stats(&mut self, stats: &Stats) -> Result<(), SaveError> {
        stats.write(self.stats_block()?)
    }

    /// Every completion counter at zero set to one, the others kept; how many changed.
    pub fn complete_all_missions(&mut self) -> Result<usize, SaveError> {
        let mut stats = self.stats()?;
        let changed = stats.complete_missions();
        self.write_stats(&stats)?;
        Ok(changed)
    }

    /// Every progress category at 100 and every requirement counter raised to its target.
    pub fn complete_progress(&mut self) -> Result<ProgressDone, SaveError> {
        let mut stats = self.stats()?;
        let done = stats.complete_progress();
        self.write_stats(&stats)?;
        Ok(done)
    }
}

/// The bytes of a story save's file `1` its checksum covers.
pub const META: usize = 0x124;

/// The checksum a story save's file `1` states at 0x0C: the joaat of its fields, chained in the game's order.
pub fn meta_checksum(meta: &[u8; META]) -> u32 {
    [
        0x10..0x18,
        0x24..0x124,
        0x18..0x1C,
        0x1C..0x20,
        0x20..0x24,
        0x08..0x0C,
    ]
    .into_iter()
    .fold(0, |h, range| rage_joaat_signed(&meta[range], h))
}

/// File `1` restated for the file `0` it describes: its length, joaat, sizes and own checksum.
pub fn story_meta(meta: &[u8], file0: &[u8]) -> Result<Vec<u8>, CodecError> {
    let head: &[u8; META] = (meta.get(..META))
        .and_then(|head| head.try_into().ok())
        .ok_or(CodecError::MetaTruncated { len: meta.len() })?;
    let (found, computed) = (u32_at(meta, 0x0C), meta_checksum(head));
    if found != computed {
        return Err(CodecError::MetaChecksum { found, computed });
    }
    let header = AsavHeader::read(file0).map_err(CodecError::Header)?;
    let word = |n: usize| u32::try_from(n).map_err(|_| CodecError::Header(SaveError::TooLarge));
    let mut out = meta.to_vec();
    let mut put = |at: usize, value: u32| out[at..at + 4].copy_from_slice(&value.to_le_bytes());
    put(0x04, word(file0.len())?);
    put(0x08, rage_joaat_signed(file0, 0));
    put(0x1C, header.stored_size);
    // The game refuses a file `1` whose unpacked size is stale.
    put(0x20, header.size);
    let checksum = meta_checksum(out[..META].try_into().expect("META bytes"));
    out[0x0C..0x10].copy_from_slice(&checksum.to_le_bytes());
    Ok(out)
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(std::array::from_fn(|k| bytes[at + k]))
}

#[cfg(test)]
#[path = "save_codec_tests.rs"]
mod tests;

//! A GTA VI XMA stream replaced as Opus, the codec the game also plays a stream in: mono at
//! 48 kHz, its bit rate lowered in steps, when held to its own length, until it lies where the XMA
//! was.

use or_io::awc::replace::{NotInExtent, XmaMarkers, XMA_POSITIONED};
use or_io::awc::{AwcChunkKind, AwcFile, AwcStream};

use super::{refuse, Fitted, Length, Replaced, Target, OPUS_SCALES, XMA_LEFT};
use crate::opus::{self, Settings, Watch};
use crate::{Codec, MediaError};

/// The rate an Opus stream decodes and encodes at.
const RATE: u32 = 48_000;

/// The share of the XMA's own bit rate its Opus is first encoded at: each Opus frame takes two
/// bytes more for its length, and each 2,048-byte packet ends in bytes no frame fills.
const XMA_SHARE: f64 = 0.9;

/// Bytes of one marker record.
const MARKER_RECORD: usize = 16;

/// What XMA stream `s`, of `frames` samples heard at `rate`, is replaced as: mono Opus of the same
/// length at 48 kHz.
pub(super) fn target(s: &AwcStream, rate: u32, frames: u64) -> Result<Target, MediaError> {
    if s.chunk(AwcChunkKind::OpusFormat).is_none() {
        return refuse(XMA_LEFT.to_string());
    }
    if rate == 0 {
        return refuse("this XMA stream states a rate of 0 Hz".to_string());
    }
    let rate = u64::from(rate);
    Ok(Target {
        codec: Codec::Opus,
        rate: RATE,
        channels: 1,
        samples: (frames * u64::from(RATE) + rate / 2) / rate,
        gta6: true,
        from: Codec::Xma,
    })
}

/// `file` with XMA stream `stream` stored as Opus encoded from mono 48 kHz `pcm`, at `length`, its
/// granular and marker chunks as `markers` says.
pub(super) fn replaced(
    file: &AwcFile,
    stream: usize,
    pcm: &[i16],
    target: Target,
    (length, markers): (Length, XmaMarkers),
    mut fitted: Vec<Fitted>,
    watch: Watch<'_>,
) -> Result<Replaced, MediaError> {
    let Some(s) = file.streams.get(stream) else {
        return refuse(format!("there is no stream {stream}"));
    };
    let data = s
        .chunk(AwcChunkKind::Data)
        .map_or(0, |c| c.payload.len() as u64);
    // The XMA's bits per second over the samples it is heard for.
    let own = data * 8 * u64::from(RATE) / target.samples.max(1);
    let base = Settings {
        bitrate: u32::try_from(own).unwrap_or(u32::MAX),
        voice: false,
    }
    .scaled(XMA_SHARE);
    type Encoded = (AwcFile, usize, Result<(), NotInExtent>);
    let encode = |settings: Settings| -> Result<Encoded, MediaError> {
        let (new, peaks) = opus::encoded_mono(s.id, pcm, settings, watch)?;
        let (edited, clamped) = (file.with_xma_as_opus(stream, &new, &peaks, markers))
            .map_err(|e| MediaError::Encode(e.to_string()))?;
        let extent = file.in_extent(&edited).map(|_| ());
        Ok((edited, clamped, extent))
    };
    let first = encode(base)?;
    // ⚠ A dropped chunk changes the chunk shape, which no lower rate lays in extent.
    let grows = matches!(first.2, Err(NotInExtent::DoesNotFit { .. }));
    let mut chosen = (first, base);
    if length == Length::Own && grows {
        let mut last = base.bitrate;
        for scale in &OPUS_SCALES[1..] {
            // A scale the encoder's lowest rate clamps to the last one's would encode the same.
            let settings = base.scaled(*scale);
            if settings.bitrate == last {
                continue;
            }
            last = settings.bitrate;
            let tried = encode(settings)?;
            if tried.2.is_ok() {
                chosen = (tried, settings);
                break;
            }
        }
    }
    let ((edited, clamped, extent), settings) = chosen;
    let has = |kinds: &[AwcChunkKind]| kinds.iter().any(|kind| s.chunk(*kind).is_some());
    let grains = [AwcChunkKind::GranularGrains, AwcChunkKind::GranularLoops];
    fitted.push(Fitted::Recoded {
        from: Codec::Xma,
        to: Codec::Opus,
        granular: match markers {
            XmaMarkers::Keep => has(&XMA_POSITIONED),
            XmaMarkers::Rescale => has(&grains),
            XmaMarkers::Drop => false,
        },
    });
    match markers {
        XmaMarkers::Keep => {}
        XmaMarkers::Rescale => {
            if let Some(chunk) = s.chunk(AwcChunkKind::Markers) {
                fitted.push(Fitted::Rescaled {
                    markers: (chunk.payload.len() / MARKER_RECORD) as u64,
                    clamped: clamped as u64,
                });
            }
        }
        XmaMarkers::Drop => {
            let chunks = (XMA_POSITIONED.iter()).filter(|kind| s.chunk(**kind).is_some());
            let chunks = chunks.count() as u64;
            if chunks > 0 {
                fitted.push(Fitted::Dropped { chunks });
            }
        }
    }
    let percent = (100 * u64::from(settings.bitrate) + own / 2) / own.max(1);
    fitted.push(Fitted::Bitrate {
        percent: u32::try_from(percent).unwrap_or(u32::MAX),
    });
    Ok(Replaced {
        file: edited,
        target,
        fitted,
        extent: extent.map_err(|e| e.to_string()),
    })
}

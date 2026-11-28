//! A WAV's samples fitted to a stream: its channels mixed to the stream's, its rate changed by a
//! Kaiser-windowed sinc, and its samples rounded to PCM16.

use std::f64::consts::PI;

/// Zero crossings of the sinc on each side of the instant it is evaluated at, at the lower rate.
pub const ZERO_CROSSINGS: usize = 64;

/// The Kaiser window's beta: a stopband about 86 dB down.
pub const KAISER_BETA: f64 = 8.6;

/// The sinc's cutoff, where its gain is half, as a fraction of the lower rate's Nyquist frequency.
// ⚠ With 64 zero crossings and beta 8.6 the transition is 8 % of that frequency wide, so the
// stopband starts at it and the passband ends at 91 % of it.
pub const CUTOFF: f64 = 0.957;

/// Kernel values tabulated per input sample, read between by straight lines.
const STEPS: usize = 512;

/// Outputs made between two calls of a resample's `going`.
const BETWEEN_CALLS: usize = 8192;

/// How many samples `len` samples at `from` Hz become at `to` Hz: one per output instant inside them.
pub fn resampled_len(len: usize, from: u32, to: u32) -> usize {
    (len as u64 * u64::from(to)).div_ceil(u64::from(from.max(1))) as usize
}

/// `x`, sampled at `from` Hz, at `to` Hz; `None` once `going`, told every 8,192 outputs how many are made, says stop.
pub fn resample(x: &[f64], from: u32, to: u32, going: &dyn Fn(u64) -> bool) -> Option<Vec<f64>> {
    if from == to || x.is_empty() || from == 0 || to == 0 {
        return Some(x.to_vec());
    }
    // In cycles per input sample; on the way down the output's Nyquist frequency bounds it.
    let fc = 0.5 * CUTOFF * (f64::from(to) / f64::from(from)).min(1.0);
    let half = ZERO_CROSSINGS as f64 / (2.0 * fc);
    let table = kernel(fc, half);
    let n = resampled_len(x.len(), from, to);
    let (from, to) = (u64::from(from), f64::from(to));
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i % BETWEEN_CALLS == 0 && !going(i as u64) {
            return None;
        }
        let t = (i as u64 * from) as f64 / to;
        let first = (t - half).ceil().max(0.0) as usize;
        let last = ((t + half).floor() as usize).min(x.len() - 1);
        let mut sum = 0.0;
        for (j, v) in x.iter().enumerate().take(last + 1).skip(first) {
            sum += v * tap(&table, (t - j as f64).abs());
        }
        out.push(sum);
    }
    Some(out)
}

/// `2·fc·sinc(2·fc·d)·w(d / half)` at `d` = 0, 1/512, 2/512 … and zero from `half` on, `w` the
/// Kaiser window.
fn kernel(fc: f64, half: f64) -> Vec<f64> {
    let len = (half * STEPS as f64).ceil() as usize + 2;
    let scale = bessel_i0(KAISER_BETA);
    (0..len)
        .map(|k| {
            let d = k as f64 / STEPS as f64;
            if d >= half {
                return 0.0;
            }
            let x = 2.0 * fc * d;
            let sinc = if x == 0.0 {
                1.0
            } else {
                (PI * x).sin() / (PI * x)
            };
            let r = d / half;
            let window = bessel_i0(KAISER_BETA * (1.0 - r * r).sqrt()) / scale;
            2.0 * fc * sinc * window
        })
        .collect()
}

/// The kernel at distance `d`, between the two tabulated values around it.
fn tap(table: &[f64], d: f64) -> f64 {
    let at = d * STEPS as f64;
    let k = at as usize;
    let (Some(a), Some(b)) = (table.get(k), table.get(k + 1)) else {
        return 0.0;
    };
    a + (b - a) * (at - k as f64)
}

/// The modified Bessel function of the first kind, order 0, by its power series.
fn bessel_i0(x: f64) -> f64 {
    let q = x * x / 4.0;
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..500u32 {
        term *= q / f64::from(k * k);
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// Interleaved `samples` of `channels` channels, one vector per channel.
pub fn deinterleave(samples: &[f64], channels: usize) -> Vec<Vec<f64>> {
    let channels = channels.max(1);
    (0..channels)
        .map(|c| samples.iter().skip(c).step_by(channels).copied().collect())
        .collect()
}

/// `channels` mixed to `to`: all to one by their mean, one copied to all, and otherwise output `c`
/// the mean of the inputs whose index is `c` modulo `to`, or with fewer inputs input `c` modulo
/// their count.
pub fn mix(channels: Vec<Vec<f64>>, to: usize) -> Vec<Vec<f64>> {
    let from = channels.len();
    if from == to || from == 0 || to == 0 {
        return channels;
    }
    let len = channels.iter().map(Vec::len).max().unwrap_or(0);
    (0..to)
        .map(|c| {
            if from < to {
                return channels[c % from].clone();
            }
            let inputs: Vec<&Vec<f64>> = channels.iter().skip(c).step_by(to).collect();
            let mean = |t: usize| {
                let sum: f64 = inputs
                    .iter()
                    .map(|i| i.get(t).copied().unwrap_or(0.0))
                    .sum();
                sum / inputs.len() as f64
            };
            (0..len).map(mean).collect()
        })
        .collect()
}

/// `channels`, each as long as the first, interleaved and rounded to PCM16, and how many samples
/// lay past its range and were clipped.
pub fn interleave(channels: &[Vec<f64>]) -> (Vec<i16>, u64) {
    let len = channels.first().map_or(0, Vec::len);
    let mut clipped = 0;
    let mut out = Vec::with_capacity(len * channels.len());
    for t in 0..len {
        for channel in channels {
            let v = channel.get(t).copied().unwrap_or(0.0).round();
            if !(-32_768.0..=32_767.0).contains(&v) {
                clipped += 1;
            }
            out.push(v.clamp(-32_768.0, 32_767.0) as i16);
        }
    }
    (out, clipped)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    fn tone(hz: f64, rate: u32, len: usize, amplitude: f64) -> Vec<f64> {
        (0..len)
            .map(|n| amplitude * (TAU * hz * n as f64 / f64::from(rate)).sin())
            .collect()
    }

    fn going(_: u64) -> bool {
        true
    }

    /// The largest difference between `a` and `b`, `edge` samples from either end left out.
    fn worst(a: &[f64], b: &[f64], edge: usize) -> f64 {
        let end = a.len().min(b.len()).saturating_sub(edge);
        (edge..end).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max)
    }

    #[test]
    fn equal_rates_return_the_samples_as_they_are() {
        let x = tone(440.0, 48_000, 1_000, 9_000.0);
        assert_eq!(resample(&x, 48_000, 48_000, &going), Some(x));
    }

    #[test]
    fn a_tone_in_the_passband_is_kept_on_the_way_up_and_down() {
        for (from, to) in [
            (44_100, 48_000),
            (48_000, 32_000),
            (22_050, 48_000),
            (48_000, 44_100),
        ] {
            let x = tone(1_000.0, from, 20_000, 10_000.0);
            let y = resample(&x, from, to, &going).expect("not stopped");
            assert_eq!(y.len(), resampled_len(x.len(), from, to));
            let want = tone(1_000.0, to, y.len(), 10_000.0);
            let off = worst(&y, &want, 200);
            assert!(off < 2.0, "{from} to {to} Hz: off by {off} of 10,000");
        }
        assert_eq!(resampled_len(300, 48_000, 32_000), 200);
        assert_eq!(resampled_len(301, 48_000, 32_000), 201);
    }

    #[test]
    fn a_tone_above_the_lower_nyquist_frequency_is_taken_out_on_the_way_down() {
        // 20 kHz is above 32 kHz's 16 kHz, and kept it would come back as 12 kHz.
        let x = tone(20_000.0, 48_000, 20_000, 10_000.0);
        let y = resample(&x, 48_000, 32_000, &going).expect("not stopped");
        let left = worst(&y, &vec![0.0; y.len()], 200);
        assert!(left < 3.0, "{left} of 10,000 left");
    }

    #[test]
    fn a_resample_stops_when_told() {
        let x = vec![1.0; 100_000];
        let told = std::cell::Cell::new(0);
        let going = |done: u64| {
            told.set(told.get() + 1);
            done < 8192
        };
        assert_eq!(resample(&x, 44_100, 48_000, &going), None);
        assert_eq!(told.get(), 2);
    }

    #[test]
    fn channels_mix_by_their_mean_and_one_is_copied_to_every_channel() {
        let (a, b) = (vec![1.0, 3.0], vec![3.0, 5.0]);
        assert_eq!(mix(vec![a.clone(), b.clone()], 1), [vec![2.0, 4.0]]);
        assert_eq!(mix(vec![a.clone()], 2), [a.clone(), a.clone()]);
        let four = vec![a.clone(), b.clone(), vec![5.0, 7.0], vec![7.0, 9.0]];
        assert_eq!(mix(four, 2), [vec![3.0, 5.0], vec![5.0, 7.0]]);
        assert_eq!(mix(vec![a.clone(), b.clone()], 2), [a, b]);
    }

    #[test]
    fn samples_round_to_pcm16_and_those_past_its_range_are_clipped_and_counted() {
        let channels = [vec![0.4, 40_000.0, -0.6], vec![-40_000.0, 1.5, 32_767.4]];
        let (pcm, clipped) = interleave(&channels);
        assert_eq!(pcm, [0, -32_768, 32_767, 2, -1, 32_767]);
        assert_eq!(clipped, 2);
        assert_eq!(
            deinterleave(&[1.0, 2.0, 3.0, 4.0], 2),
            [vec![1.0, 3.0], vec![2.0, 4.0]]
        );
    }
}

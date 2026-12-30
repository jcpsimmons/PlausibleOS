//! SONIC/SOUNDREC/FILE.C (ReadWaveFile, WriteWaveFile), WAVE.C
//! (format, time and size conversions), EDIT.C and WAVEDISP.C.
//! A frame includes both channels. Keep the source file's native integer
//! precision during edits. Eight-bit samples are stored as signed offsets
//! from 128, sixteen-bit samples use the full signed range.

use crate::kernel::read_file;
use std::path::Path;

const LIMIT: usize = 64 * 1024 * 1024;
const INVALID: &str = "This is not a valid RIFF WAVE file.";
const PCM_ONLY: &str =
    "Choose an uncompressed PCM WAV file with 8 or 16 bits and one or two channels.";
const TOO_BIG: &str = "This sound exceeds the 64 MB document limit.";

// MATH.ASM muldiv32, positive operands. The largest resample request
// on ARM64 is (64 MiB - 44) * 384000, safely below the usize limit.
// Validate the resulting frame count before allocating or converting.
pub(super) fn scale(value: usize, multiplier: usize, divisor: usize) -> usize {
    if divisor == 0 {
        0
    } else {
        (value * multiplier + divisor / 2) / divisor
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Wave {
    pub rate: usize,
    pub channels: usize,
    pub bits: usize,
    samples: Vec<i16>,
}

impl Default for Wave {
    fn default() -> Self {
        // WAVE.C CreateDefaultWaveFormat, first choice in wFormats[].
        Self {
            rate: 22050,
            channels: 1,
            bits: 16,
            samples: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Merge {
    Insert,
    Mix,
    Record,
}

impl Wave {
    pub(super) fn mono(samples: Vec<i16>, rate: usize) -> Self {
        Self {
            rate,
            samples,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn silent(seconds: usize) -> Self {
        let mut wave = Self::default();
        wave.resize(seconds * wave.rate).unwrap();
        wave
    }

    pub fn capacity_frames(&self) -> usize {
        (LIMIT - 44) / (self.bits / 8) / self.channels
    }
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }
    pub fn ms(&self, frame: usize) -> usize {
        scale(frame, 1000, self.rate)
    }
    pub fn at_ms(&self, ms: usize) -> usize {
        scale(ms, self.rate, 1000)
    }
    pub fn info(&self) -> String {
        let layout = if self.channels == 1 { "Mono" } else { "Stereo" };
        format!(
            "{layout} {}.{:03}kHz, {}-bit",
            self.rate / 1000,
            self.rate % 1000,
            self.bits
        )
    }
    pub fn read(path: &Path) -> Result<Self, String> {
        Self::decode(&read_file(path, LIMIT)?)
    }

    // FILE.C ReadWaveFile. Walk mmioDescend chunks, skip odd-byte padding
    // and unknown chunks. Validate all sizes before touching the sample data.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let le16 = |a: &[u8], i: usize| u16::from_le_bytes([a[i], a[i + 1]]) as usize;
        let le32 =
            |a: &[u8], i: usize| u32::from_le_bytes(a[i..i + 4].try_into().unwrap()) as usize;
        if bytes.len() > LIMIT {
            return Err(TOO_BIG.into());
        }
        if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return Err(INVALID.into());
        }
        let end = le32(bytes, 4).checked_add(8).ok_or(INVALID)?;
        if end > bytes.len() || end < 12 {
            return Err(INVALID.into());
        }
        let mut cursor = 12;
        let mut format = None;
        while cursor + 8 <= end {
            let size = le32(bytes, cursor + 4);
            let tag = &bytes[cursor..cursor + 4];
            cursor += 8;
            if size > end - cursor {
                return Err(INVALID.into());
            }
            let chunk = &bytes[cursor..cursor + size];
            if tag == b"fmt " && format.is_none() {
                if size < 16 {
                    return Err(INVALID.into());
                }
                let channels = le16(chunk, 2);
                let rate = le32(chunk, 4);
                let bits = le16(chunk, 14);
                // WAVE.C IsWaveFormatPCM. Do not silently reinterpret ADPCM
                // or floating point samples as fixed-point audio.
                // Some native writers use a WAVEFORMATEXTENSIBLE header
                // even for ordinary PCM. Accept only an exact integer PCM
                // subtype, without reducing a higher valid-bit precision.
                const PCM_GUID: [u8; 16] = [
                    1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71,
                ];
                let pcm = match le16(chunk, 0) {
                    1 => true,
                    0xfffe if size >= 40 => {
                        (22..=size - 18).contains(&le16(chunk, 16))
                            && le16(chunk, 18) == bits
                            && chunk[24..40] == PCM_GUID
                    }
                    _ => false,
                };
                if !pcm || !matches!(channels, 1 | 2) || !matches!(bits, 8 | 16) {
                    return Err(PCM_ONLY.into());
                }
                let align = channels * (bits / 8);
                if !(1..=384_000).contains(&rate)
                    || le16(chunk, 12) != align
                    || le32(chunk, 8) != rate * align
                {
                    return Err(INVALID.into());
                }
                format = Some((rate, channels, bits, align));
            } else if tag == b"data" {
                let (rate, channels, bits, align) = format.ok_or(INVALID)?;
                if size % align != 0 {
                    return Err("The last sample in this WAV file is incomplete.".into());
                }
                if size + 44 + (size & 1) > LIMIT {
                    return Err(TOO_BIG.into());
                }
                let samples = if bits == 8 {
                    chunk.iter().map(|&s| i16::from(s) - 128).collect()
                } else {
                    chunk
                        .chunks_exact(2)
                        .map(|s| i16::from_le_bytes([s[0], s[1]]))
                        .collect()
                };
                return Ok(Self {
                    rate,
                    channels,
                    bits,
                    samples,
                });
            }
            cursor += size + (size & 1);
        }
        Err(INVALID.into())
    }

    // FILE.C WriteWaveFile. Emit the canonical PCM fmt and data chunks,
    // including RIFF padding. Ancillary input metadata is not emitted.
    pub fn encode(&self) -> Vec<u8> {
        let align = self.channels * (self.bits / 8);
        let size = self.frames() * align;
        let end = 44 + size + (size & 1);
        let mut bytes = Vec::with_capacity(end);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&((end - 8) as u32).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0");
        bytes.extend_from_slice(&(self.channels as u16).to_le_bytes());
        bytes.extend_from_slice(&(self.rate as u32).to_le_bytes());
        bytes.extend_from_slice(&((self.rate * align) as u32).to_le_bytes());
        bytes.extend_from_slice(&(align as u16).to_le_bytes());
        bytes.extend_from_slice(&(self.bits as u16).to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(size as u32).to_le_bytes());
        if self.bits == 8 {
            bytes.extend(self.samples.iter().map(|&s| (s + 128) as u8));
        } else {
            bytes.extend(self.samples.iter().flat_map(|s| s.to_le_bytes()));
        }
        bytes.resize(end, 0);
        bytes
    }

    fn resize(&mut self, frames: usize) -> Result<(), String> {
        if frames > self.capacity_frames() {
            return Err(TOO_BIG.into());
        }
        let count = frames * self.channels;
        self.samples
            .try_reserve_exact(count.saturating_sub(self.samples.len()))
            .map_err(|_| TOO_BIG)?;
        self.samples.resize(count, 0);
        Ok(())
    }

    fn clamp_sample(bits: usize, x: i32) -> i16 {
        let sign = 1i32 << (bits - 1);
        x.clamp(-sign, sign - 1) as i16
    }

    // EDIT.C InsertFile and MixWithFile share a digital differential analyzer.
    // RecordWave / WaveInData overwrite beginning at the current frame and
    // extend the tail only when the input goes past the existing sound.
    pub fn merge(&mut self, incoming: &Wave, at: usize, op: Merge) -> Result<bool, String> {
        if incoming.frames() == 0 {
            return Ok(false);
        }
        if self.frames() == 0 && op != Merge::Record {
            *self = incoming.clone();
            return Ok(true);
        }
        let channels = self.channels;
        let prior = self.frames();
        let at = at.min(prior);
        let added = scale(incoming.frames(), self.rate, incoming.rate);
        if added == 0 {
            return Ok(false);
        }
        let end = at.checked_add(added).ok_or(TOO_BIG)?;
        if op == Merge::Insert {
            self.resize(prior.checked_add(added).ok_or(TOO_BIG)?)?;
            self.samples
                .copy_within(at * channels..prior * channels, end * channels);
        } else {
            self.resize(prior.max(end))?;
        }
        let mut source: usize = 0;
        let mut dda = 0;
        for dst in at..end {
            let base = source * incoming.channels;
            let left = i32::from(incoming.samples[base]);
            let right = i32::from(incoming.samples[base + incoming.channels - 1]);
            let mut pair = [left, right];
            if channels == 1 && incoming.channels == 2 {
                // Unsigned 8-bit arithmetic in the original truncates
                // toward zero before subtracting the silence bias.
                pair[0] = if incoming.bits == 8 {
                    (left + right + 256) / 2 - 128
                } else {
                    (left + right) / 2
                };
            }
            for (channel, &level) in pair.iter().take(channels).enumerate() {
                let converted = match (incoming.bits, self.bits) {
                    (8, 16) => level << 8,
                    (16, 8) => level >> 8,
                    _ => level,
                };
                let slot = &mut self.samples[dst * channels + channel];
                let level = if op == Merge::Mix {
                    i32::from(*slot) + converted
                } else {
                    converted
                };
                *slot = Self::clamp_sample(self.bits, level);
            }
            dda += incoming.rate;
            source += dda / self.rate;
            dda %= self.rate;
        }
        Ok(true)
    }

    // EDIT.C DeleteBefore, DeleteAfter, ChangeVolume, MakeFaster,
    // MakeSlower, AddEcho and Reverse. The return value controls gfDirty.
    pub fn effect(&mut self, command: &str, pos: &mut usize) -> Result<bool, String> {
        let frames = self.frames();
        if frames == 0 {
            return Ok(false);
        }
        *pos = (*pos).min(frames);
        let channels = self.channels;
        match command {
            "before" if *pos != 0 => {
                self.samples.drain(..*pos * channels);
                *pos = 0;
            }
            "after" if *pos != frames => self.samples.truncate(*pos * channels),
            "louder" | "quieter" => {
                let factor = if command == "louder" { 125 } else { 75 };
                for s in &mut self.samples {
                    *s = Self::clamp_sample(self.bits, i32::from(*s) * factor / 100);
                }
            }
            "faster" => {
                for frame in 0..frames / 2 {
                    let i = frame * channels;
                    self.samples.copy_within(i * 2..i * 2 + channels, i);
                }
                self.samples.truncate(frames / 2 * channels);
                *pos /= 2;
            }
            "slower" => {
                self.resize(frames * 2)?;
                let bias = if self.bits == 8 { 128 } else { 0 };
                for channel in 0..channels {
                    let mut next = i32::from(self.samples[(frames - 1) * channels + channel]);
                    for frame in (0..frames).rev() {
                        let value = i32::from(self.samples[frame * channels + channel]);
                        let dest = frame * 2 * channels + channel;
                        self.samples[dest] = value as i16;
                        self.samples[dest + channels] =
                            ((value + next + 2 * bias) / 2 - bias) as i16;
                        next = value;
                    }
                }
                *pos *= 2;
            }
            "echo" => {
                let delay = self.at_ms(150) * channels;
                if self.samples.len() <= delay || delay == 0 {
                    return Ok(false);
                }
                for i in (delay..self.samples.len()).rev() {
                    let sum =
                        i32::from(self.samples[i]) + i32::from(self.samples[i - delay]) * 25 / 100;
                    self.samples[i] = Self::clamp_sample(self.bits, sum);
                }
            }
            "reverse" => {
                for i in 0..frames / 2 {
                    for channel in 0..channels {
                        self.samples.swap(
                            i * channels + channel,
                            (frames - i - 1) * channels + channel,
                        );
                    }
                }
                *pos = frames - *pos;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    // WAVEDISP.C UpdateWaveDisplayString. Search the left channel for a
    // quiet-to-active edge, then quantize amplitude to pixel height.
    pub fn bars(&self, pos: usize, width: usize, running: bool) -> Vec<u8> {
        let trigger = if running { 200 } else { 0 };
        let start = pos.saturating_sub(width + trigger).min(self.frames());
        let mut src = self.samples[start * self.channels..]
            .chunks_exact(self.channels)
            .take(width + trigger)
            .peekable();
        let threshold = if self.bits == 8 { 8 } else { 1024 };
        let mut remaining = trigger;
        for quiet in [false, true] {
            while remaining > 0
                && src
                    .peek()
                    .is_some_and(|frame| (frame[0].unsigned_abs() < threshold) == quiet)
            {
                src.next();
                remaining -= 1;
            }
        }
        let divisor = if self.bits == 8 { 8 } else { 2048 };
        let mut bars: Vec<u8> = src
            .take(width)
            .map(|s| (s[0].unsigned_abs() / divisor) as u8)
            .collect();
        bars.resize(width, 0);
        bars
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mono8(samples: &[i16]) -> Wave {
        Wave {
            rate: 11025,
            bits: 8,
            channels: 1,
            samples: samples.to_vec(),
        }
    }

    #[test]
    fn riff_round_trip_all_original_edit_formats() {
        for channels in [1, 2] {
            for bits in [8, 16] {
                let span = if bits == 8 { 127 } else { 32767 };
                let input = Wave {
                    rate: 11025,
                    channels,
                    bits,
                    samples: [-span - 1, 0, span].repeat(channels),
                };
                let encoded = input.encode();
                assert!(encoded.len().is_multiple_of(2));
                assert_eq!(Wave::decode(&encoded).unwrap(), input);
                if channels == 1 && bits == 8 {
                    assert_eq!(&encoded[44..], &[0, 128, 255, 0]);
                }
            }
        }
    }
    #[test]
    fn skip_odd_riff_chunks_and_reject_partial_or_compressed_data() {
        let input = mono8(&[-8, 6, 42]);
        let mut b = input.encode();
        b.splice(36..36, *b"JUNK\x03\0\0\0abc\0");
        let len = (b.len() - 8) as u32;
        b[4..8].copy_from_slice(&len.to_le_bytes());
        assert_eq!(input, Wave::decode(&b).unwrap());
        for end in 0..b.len() {
            assert!(Wave::decode(&b[..end]).is_err());
        }
        b[20] = 3;
        assert_eq!(Wave::decode(&b).unwrap_err(), PCM_ONLY);
        b[20] = 1;
        b[24..28].fill(0);
        assert!(Wave::decode(&b).is_err());
        let mut b = Wave::default().encode();
        b[4..8].copy_from_slice(&38u32.to_le_bytes());
        b[40..44].copy_from_slice(&1u32.to_le_bytes());
        b.extend([0, 0]);
        assert!(Wave::decode(&b).is_err());
    }

    #[test]
    fn changes_are_quantized_in_the_original_sample_format() {
        let mut wave = mono8(&[-128, -3, 0, 5, 125]);
        let mut pos = 4;
        wave.effect("louder", &mut pos).unwrap();
        assert_eq!(wave.samples, [-128, -3, 0, 6, 127]);
        wave.effect("quieter", &mut pos).unwrap();
        assert_eq!(wave.samples, [-96, -2, 0, 4, 95]);
        wave.effect("slower", &mut pos).unwrap();
        assert_eq!(wave.samples, [-96, -49, -2, -1, 0, 2, 4, 49, 95, 95]);
        assert_eq!(pos, 8);
        wave.effect("faster", &mut pos).unwrap();
        assert_eq!(wave.samples, [-96, -2, 0, 4, 95]);
        assert_eq!(pos, 4);
        wave.effect("reverse", &mut pos).unwrap();
        assert_eq!(wave.samples, [95, 4, 0, -2, -96]);
        assert_eq!(pos, 1);
        wave.effect("before", &mut pos).unwrap();
        assert_eq!(wave.samples, [4, 0, -2, -96]);
        assert_eq!(pos, 0);
        assert!(!wave.effect("before", &mut pos).unwrap());
        pos = 2;
        wave.effect("after", &mut pos).unwrap();
        assert_eq!(wave.samples, [4, 0]);
        assert!(!wave.effect("after", &mut pos).unwrap());
    }

    #[test]
    fn stereo_slower_repeats_the_tail_and_preserves_channels() {
        let mut wave = Wave {
            channels: 2,
            samples: vec![12000, -21, 30000, 12, 13001, 94],
            ..Wave::default()
        };
        let original = wave.clone();
        let mut pos = 2;
        wave.effect("slower", &mut pos).unwrap();
        assert_eq!(
            wave.samples,
            [
                12000, -21, 21000, -4, 30000, 12, 21500, 53, 13001, 94, 13001, 94
            ]
        );
        wave.effect("faster", &mut pos).unwrap();
        assert_eq!(wave, original);
        wave.effect("reverse", &mut pos).unwrap();
        assert_eq!(wave.samples, [13001, 94, 30000, 12, 12000, -21]);
        assert_eq!(pos, 1);
    }

    #[test]
    fn echo_is_a_single_reverse_order_pass_at_150_ms() {
        let mut wave = Wave::default();
        let delay = wave.at_ms(150);
        assert_eq!(delay, 3308);
        wave.resize(delay * 2 + 3).unwrap();
        wave.samples[0] = 4000;
        wave.samples[1] = -5000;
        wave.samples[2] = 30000;
        wave.samples[delay + 2] = 30000;
        assert!(wave.effect("echo", &mut 0).unwrap());
        assert_eq!(&wave.samples[delay..delay + 3], &[1000, -1250, 32767]);
        assert_eq!(&wave.samples[delay * 2..], &[0, 0, 7500]);
        assert!(!mono8(&[1]).effect("echo", &mut 0).unwrap());
    }

    #[test]
    fn dda_rate_and_width_conversion_precedes_saturating_mix() {
        let input = mono8(&[-120, 100]);
        let mut wave = Wave {
            channels: 2,
            samples: vec![7, 8, 11, 12],
            ..Wave::default()
        };
        wave.merge(&input, 1, Merge::Insert).unwrap();
        assert_eq!(
            wave.samples,
            [
                7, 8, -30720, -30720, -30720, -30720, 25600, 25600, 25600, 25600, 11, 12
            ]
        );
        wave.merge(&input, 1, Merge::Mix).unwrap();
        assert_eq!(
            wave.samples,
            [
                7, 8, -32768, -32768, -32768, -32768, 32767, 32767, 32767, 32767, 11, 12
            ]
        );
        let mut dest = mono8(&[5, 10, 15]);
        dest.merge(&wave, 1, Merge::Mix).unwrap();
        assert_eq!(dest.samples, [5, 10, -113, 127]);
    }
    #[test]
    fn capture_overwrites_existing_frames_and_only_extends_when_necessary() {
        let mut wave = mono8(&[1, 2, 3, 4]);
        wave.merge(&mono8(&[8, 9]), 1, Merge::Record).unwrap();
        assert_eq!(wave.samples, [1, 8, 9, 4]);
        wave.merge(&mono8(&[20, 30, 40]), 3, Merge::Record).unwrap();
        assert_eq!(wave.samples, [1, 8, 9, 20, 30, 40]);
    }
    #[test]
    fn waveform_uses_left_channel_and_quiet_to_active_trigger() {
        let w = Wave {
            channels: 2,
            samples: vec![16384, 0, 100, 32767, 400, 32767, 4096, 32767, -32768, 0],
            ..Wave::default()
        };
        assert_eq!(w.bars(5, 4, true), [2, 16, 0, 0]);
        assert_eq!(w.bars(5, 4, false), [0, 0, 2, 16]);
        assert_eq!(w.bars(0, 4, false), [8, 0, 0, 2]);
        assert_eq!(mono8(&[0, 7, 8, 16]).bars(4, 4, true), [1, 2, 0, 0]);
    }
    #[test]
    fn invalid_oversized_merge_does_not_touch_original() {
        let mut w = Wave {
            rate: 384_000,
            samples: vec![1],
            ..Wave::default()
        };
        let input = Wave {
            rate: 1,
            samples: vec![1; 400],
            ..Wave::default()
        };
        for op in [Merge::Insert, Merge::Mix, Merge::Record] {
            assert_eq!(w.merge(&input, usize::MAX, op).unwrap_err(), TOO_BIG);
            assert_eq!(w.samples, [1]);
        }
        assert_eq!(w.resize(usize::MAX).unwrap_err(), TOO_BIG);
        assert_eq!(w.samples, [1]);
    }
    #[test]
    fn extensible_pcm_is_accepted_without_confusing_float_or_missing_bits() {
        let wave = Wave::silent(1);
        let mut bytes = wave.encode();
        bytes.splice(
            36..36,
            [
                22, 0, 16, 0, 4, 0, 0, 0, // size, valid bits, center channel
                1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71,
            ],
        );
        let size = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        bytes[16..20].copy_from_slice(&40u32.to_le_bytes());
        bytes[20..22].copy_from_slice(&0xfffeu16.to_le_bytes());
        assert_eq!(Wave::decode(&bytes).unwrap(), wave);
        bytes[44] = 3;
        assert_eq!(Wave::decode(&bytes).unwrap_err(), PCM_ONLY);
        bytes[44] = 1;
        bytes[38] = 12;
        assert_eq!(Wave::decode(&bytes).unwrap_err(), PCM_ONLY);
        bytes[38] = 16;
        bytes[36] = 23;
        assert_eq!(Wave::decode(&bytes).unwrap_err(), PCM_ONLY);
    }
    #[test]
    fn untrusted_riff_sizes_and_frame_format_cannot_wrap() {
        let original = mono8(&[-2, 7, 0, 1]).encode();
        for (start, len) in [
            (4, 4),
            (16, 4),
            (20, 2),
            (22, 2),
            (24, 4),
            (28, 4),
            (32, 2),
            (34, 2),
            (40, 4),
        ] {
            let mut bytes = original.clone();
            bytes[start..start + len].fill(0xff);
            assert!(Wave::decode(&bytes).is_err(), "invalid field {start}");
        }

        let mut junk = original;
        junk[36..40].copy_from_slice(b"JUNK");
        junk[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Wave::decode(&junk).is_err());
        // A chunk with declared size zero must still advance the cursor.
        junk[40..44].fill(0);
        assert!(Wave::decode(&junk).is_err());
    }

    #[test]
    fn oversized_sparse_input_is_rejected_before_reading_pcm() {
        let tmp = super::super::native::test_file();
        let f = std::fs::File::create(&*tmp).unwrap();
        f.set_len(u64::from(u32::MAX) + 8).unwrap();
        drop(f);
        assert!(Wave::read(&tmp).is_err());
    }

    #[test]
    fn fractional_rate_conversion_never_reads_a_frame_past_the_source() {
        for src_rate in [8000, 11025, 16000, 22050, 44100, 48000, 96000] {
            for dst_rate in [8000, 11025, 22050, 44100, 48000, 96000] {
                for count in 1..=20 {
                    let mut src = mono8(&(1..=count).collect::<Vec<_>>());
                    src.rate = src_rate;
                    let mut dst = mono8(&[-1]);
                    dst.rate = dst_rate;
                    dst.merge(&src, 0, Merge::Insert).unwrap();
                    let n = scale(src.frames(), dst_rate, src_rate);
                    assert_eq!(dst.frames(), n + 1);
                    assert_eq!(dst.samples[n], -1);
                    for k in 0..n {
                        assert_eq!(dst.samples[k], src.samples[k * src_rate / dst_rate]);
                    }
                }
            }
        }
    }
}

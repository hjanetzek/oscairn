// SPDX-License-Identifier: AGPL-3.0-or-later
//! A 32-bit float WAV file (core/engine/src/wav_file.cpp's, byte for byte).

use std::fs::File;
use std::io::{BufWriter, Error, ErrorKind, Result, Write};
use std::path::Path;

pub fn write(path: &Path, interleaved: &[f32], channels: u16, rate: u32) -> Result<()> {
    let header = header(interleaved.len(), channels, rate).ok_or_else(|| Error::new(ErrorKind::InvalidInput, "too long for a WAV file"))?;
    let mut file = BufWriter::new(File::create(path)?);
    file.write_all(&header)?;
    for sample in interleaved {
        file.write_all(&sample.to_le_bytes())?;
    }
    file.flush()
}

/// The RIFF header, format, fact and data chunks before `samples` samples. None: past the format's 32-bit sizes.
fn header(samples: usize, channels: u16, rate: u32) -> Option<Vec<u8>> {
    let data = u32::try_from(samples).ok()?.checked_mul(4)?;
    let frame = channels.checked_mul(4).filter(|&f| f > 0)?;
    let mut h = Vec::with_capacity(58);
    h.extend(b"RIFF");
    h.extend(data.checked_add(4 + 26 + 12 + 8)?.to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(18u32.to_le_bytes());
    h.extend(3u16.to_le_bytes()); // IEEE float
    h.extend(channels.to_le_bytes());
    h.extend(rate.to_le_bytes());
    h.extend(rate.checked_mul(u32::from(frame))?.to_le_bytes());
    h.extend(frame.to_le_bytes());
    h.extend(32u16.to_le_bytes());
    h.extend(0u16.to_le_bytes()); // no extension
    h.extend(b"fact");
    h.extend(4u32.to_le_bytes());
    h.extend((data / u32::from(frame)).to_le_bytes());
    h.extend(b"data");
    h.extend(data.to_le_bytes());
    Some(h)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_header_is_whole_and_bounded() {
        let h = header(8, 2, 48_000).unwrap();
        let at = |i: usize| h.get(i..i + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
        assert_eq!((h.len(), at(4), at(24), at(28), at(46), at(54)), (58, Some(82), Some(48_000), Some(384_000), Some(4), Some(32)));
        assert_eq!(header(usize::MAX, 2, 48_000), None);
        assert_eq!(header((u32::MAX / 4) as usize, 2, 48_000), None); // the data's size fits, the file's does not
        assert_eq!(header(8, 0, 48_000), None);
    }
}

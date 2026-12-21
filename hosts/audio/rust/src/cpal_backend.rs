// SPDX-License-Identifier: AGPL-3.0-or-later
//! The pure adapters in `hosts/audio/CpalBackend.cpp`: its fixed-size device
//! listing buffer and the conversion of `OscairnAudioCaps` to `AudioCaps`.
//! No C API, device, or unsafe code is needed here.

use crate::buffer_sizes::common_buffer_sizes;

/// The buffer `CpalBackend::list` gives the device library
/// (`hosts/audio/CpalBackend.cpp:74`). Larger inputs are cut at the same
/// boundary, as the library's write is bounded by this size.
pub const DEVICE_LIST_BUFFER_BYTES: usize = 64 * 1024;

/// `AudioBackend.h`'s capabilities after `CpalBackend::describe` converts them.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioCaps {
    pub channels: u32,
    pub rates: Vec<f64>,
    pub buffer_sizes: Vec<u32>,
}

/// The C table's capability record (`oscairn_audio_device.h`). Rates are
/// unsigned integers in the ABI and become doubles only in `AudioCaps`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpalCaps {
    pub max_channels: u32,
    pub default_rate: u32,
    pub rate_count: u32,
    pub rates: [u32; 16],
    pub buffer_min: u32,
    pub buffer_max: u32,
}

impl CpalCaps {
    /// `CpalBackend::describe` lines 85-90. A hostile `rate_count` is capped
    /// at the array's 16 entries; it can never index past the array.
    pub fn into_caps(self) -> AudioCaps {
        let count = self.rate_count.min(16) as usize;
        AudioCaps {
            channels: self.max_channels,
            rates: self.rates[..count].iter().map(|&rate| f64::from(rate)).collect(),
            buffer_sizes: common_buffer_sizes(self.buffer_min, self.buffer_max),
        }
    }
}

/// Parse the bytes `CpalBackend::list` reads from its NUL-terminated buffer.
/// A non-positive API count returns no names. Otherwise every nonempty line
/// present in the buffer is returned, including a final unterminated line;
/// the API count is not a line limit. Names remain bytes, so invalid UTF-8,
/// carriage returns, and embedded NUL truncation match the C++ string exactly.
pub fn parse_device_list(buffer: &[u8], count: i32) -> Vec<Vec<u8>> {
    if count <= 0 {
        return Vec::new();
    }
    let bounded = &buffer[..buffer.len().min(DEVICE_LIST_BUFFER_BYTES)];
    let end = bounded.iter().position(|&byte| byte == 0).unwrap_or(bounded.len());
    bounded[..end]
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{parse_device_list, CpalCaps};

    #[test]
    fn listing_matches_the_cpp_buffer_rules() {
        assert_eq!(parse_device_list(b"Studio\nHeadphones\n", 2), [b"Studio".to_vec(), b"Headphones".to_vec()]);
        assert_eq!(parse_device_list(b"Studio\n\nHeadphones", 1), [b"Studio".to_vec(), b"Headphones".to_vec()]);
        assert!(parse_device_list(b"Studio\n", 0).is_empty());
        assert!(parse_device_list(b"Studio\n", -1).is_empty());
        assert_eq!(parse_device_list(b"A\0B\n", 1), [b"A".to_vec()]);
        assert_eq!(parse_device_list(b"A\r\n", 1), [b"A\r".to_vec()]);
        assert_eq!(parse_device_list(&[0xff, b'\n'], 1), [vec![0xff]]);
    }

    #[test]
    fn capabilities_cap_rates_and_keep_buffer_rules() {
        let mut raw = CpalCaps {
            max_channels: 8,
            default_rate: 48000,
            rate_count: u32::MAX,
            rates: [44100, 48000, 96000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            buffer_min: 48,
            buffer_max: 600,
        };
        let caps = raw.clone().into_caps();
        assert_eq!(caps.channels, 8);
        assert_eq!(caps.rates.len(), 16);
        assert_eq!(caps.rates[..3], [44100.0, 48000.0, 96000.0]);
        assert_eq!(caps.buffer_sizes, [48, 64, 128, 256, 512, 600]);
        raw.rate_count = 0;
        assert!(raw.into_caps().rates.is_empty());
    }

    #[test]
    fn huge_listing_is_bounded_without_panicking() {
        let mut buffer = vec![b'x'; super::DEVICE_LIST_BUFFER_BYTES + 1];
        buffer.push(b'\n');
        let names = parse_device_list(&buffer, i32::MAX);
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].len(), super::DEVICE_LIST_BUFFER_BYTES);
    }
}

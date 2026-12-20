// SPDX-License-Identifier: AGPL-3.0-or-later
//! `hosts/audio/BufferSizes.h`: the block sizes offered for a device whose range is `[low, high]` frames.

/// The block sizes offered to choose from for a device whose range is `[low, high]` frames (`0, 0`: it cannot
/// say): the common ones, 32 to 2048 in powers of two, that the range takes, with what the device reports at
/// its ends (`BufferSizes.h`'s `commonBufferSizes`).
pub fn common_buffer_sizes(low: u32, high: u32) -> Vec<u32> {
    let mut sizes = Vec::new();
    let mut size = 32u32;
    while size <= 2048 {
        if high == 0 || (size >= low && size <= high) {
            sizes.push(size);
        }
        size *= 2;
    }
    if high != 0 {
        sizes.push(low);
        sizes.push(high);
    }
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

#[cfg(test)]
mod tests {
    use super::common_buffer_sizes;

    #[test]
    fn cpp_reference_cases() {
        // hosts/audio/cpal_library_test.cpp.
        assert_eq!(common_buffer_sizes(0, 0), [32, 64, 128, 256, 512, 1024, 2048]);
        assert_eq!(common_buffer_sizes(16, 4096), [16, 32, 64, 128, 256, 512, 1024, 2048, 4096]);
        assert_eq!(common_buffer_sizes(48, 600), [48, 64, 128, 256, 512, 600]);
    }

    #[test]
    fn boundaries_and_degenerate_ranges() {
        // Both ends equal to a common power: unique keeps one.
        assert_eq!(common_buffer_sizes(128, 128), [128]);
        // low and high outside the powers of two, including zero and the full u32 range.
        assert_eq!(common_buffer_sizes(0, 1), [0, 1]);
        assert_eq!(common_buffer_sizes(1, 31), [1, 31]);
        assert_eq!(common_buffer_sizes(1, 32), [1, 32]);
        assert_eq!(common_buffer_sizes(2048, 2048), [2048]);
        assert_eq!(common_buffer_sizes(2049, 4096), [2049, 4096]);
        assert_eq!(common_buffer_sizes(u32::MAX, u32::MAX), [u32::MAX]);
        // low > high: C++ pushes both ends and sorts them, without filtering the powers.
        assert_eq!(common_buffer_sizes(600, 48), [48, 600]);
        // high == 0 is the "device cannot say" sentinel: low is not appended.
        assert_eq!(common_buffer_sizes(0, 0), [32, 64, 128, 256, 512, 1024, 2048]);
        assert_eq!(common_buffer_sizes(1000, 0), [32, 64, 128, 256, 512, 1024, 2048]);
    }
}

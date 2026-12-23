// SPDX-License-Identifier: AGPL-3.0-or-later
// Two samples and a waveform of the first, as files: included by src/session/samples.rs's tests and by archives.rs.

const A: &str = "1e272d15841dbddadd5503dec6a3ac43020b40c9c0a730cc5cd2f66101301338";
const WAVE: &str = "9b91a40df0b7933e4ee2240501d9c9bcc1a8711e7cf21759ab303ecb470bffbe";
// samplepack 0.1.0 at the pinned commit: `pack --window 0` on the four-frame WAV in
// docs/waveform.md's worked example. Only nonzero runs are listed; the rest is zero padding.
const PACK_PARTS: &[(usize, &str)] = &[
    (0, "4f53504801"), (9, "10"), (16, "18"), (20, "c280f69d"),
    (4096, "4f53505201"), (4105, "20"), (4112, "88"), (4116, "7b5061ba"),
    (4121, "10"), (4128, "1e272d15841dbddadd5503dec6a3ac43020b40c9c0a730cc5cd2f66101301338b906be95a03c278cbacc60aa0349db9744ac"),
    (4180, "0110"), (4184, "04"), (4193, "04"), (4196, "01"), (4200, "10"),
    (4204, "10"), (4208, "10"), (4228, "10"), (8192, "fff86908"),
    (8197, "031410082041e1fff8dfd6"), (12288, "4f53504901"), (12297, "10"),
    (12304, "58"), (12308, "281ca3b001"),
    (12320, "1e272d15841dbddadd5503dec6a3ac43020b40c9c0a730cc5cd2f66101301338"),
    (12353, "10"), (12361, "20"), (12369, "10"), (16352, "4f535046"),
    (16361, "30"), (16369, "10"), (16380, "a016bb05"),
];
// samplepack `waveform from-wav` on that WAV and pack, independently of this reader.
const WAVE_BYTES: &str = "4f505746010000005c000000cda76485010001001e272d15841dbddadd5503dec6a3ac43020b40c9c0a730cc5cd2f66101301338007f017f3c0000000000000000000000000000000000000000000000000000000000000000000000";

/// Another sample, a pack made the same way of the samples 5, 6, 7 and 8.
const B: &str = "fd8236ccde8b55219ef13617c68b196c108c70872d2878567db4d0bf56b14d43";
const B_PARTS: &[(usize, &str)] = &[
    (0, "4f53504801"),
    (9, "10"),
    (16, "18"),
    (20, "c280f69d"),
    (4096, "4f53505201"),
    (4105, "20"),
    (4112, "88"),
    (4116, "ebb3b8450010"),
    (4128, "fd8236ccde8b55219ef13617c68b196c108c70872d2878567db4d0bf56b14d43342c7737f175e997eb7c9732ef3bc1fc80bb00000110000004"),
    (4193, "04000001"),
    (4200, "0e"),
    (4204, "0e"),
    (4208, "0e"),
    (4228, "0e"),
    (8192, "fff86a0800032e1000d4c710701b"),
    (12288, "4f53504901"),
    (12297, "10"),
    (12304, "58"),
    (12308, "4c87b1ee01"),
    (12320, "fd8236ccde8b55219ef13617c68b196c108c70872d2878567db4d0bf56b14d430010"),
    (12361, "20"),
    (12369, "10"),
    (16352, "4f535046"),
    (16361, "30"),
    (16369, "10"),
    (16380, "a016bb05"),
];

fn from_hex(text: &str) -> Vec<u8> {
    text.as_bytes().chunks_exact(2).filter_map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()).collect()
}
/// A whole pack of one record, of its nonzero runs.
fn pack_file(parts: &[(usize, &str)]) -> Vec<u8> {
    let mut out = vec![0; 16384];
    for &(at, hex) in parts {
        out.splice(at..at + hex.len() / 2, from_hex(hex));
    }
    out
}

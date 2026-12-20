// SPDX-License-Identifier: AGPL-3.0-or-later
//! `hosts/audio/ChannelMap.h` and the `AudioConfiguration` channel rules it uses.

/// `Graph::maxAudioChannels` (`core/engine/include/oscairn/graph.h`): the most channels either direction.
pub const MAX_AUDIO_CHANNELS: u32 = 256;

/// Why a channel list or audio configuration is refused (`AudioConfiguration::parseChannels` and `validate`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigError {
    /// Empty or incomplete channel list (an empty string, or a trailing comma), from `parseChannels`.
    EmptyOrIncomplete,
    /// A channel that is not a decimal index 0..=255, or a duplicate, from `parseChannels` and `validate`.
    InvalidOrDuplicateChannel,
    /// `validate`: the output list is empty.
    NoOutputs,
    /// `validate`: custom outputs without explicit selection.
    CustomOutputsWithoutExplicit,
    /// `validate`: a channel is at or beyond `deviceChannels`.
    ChannelBeyondDevice,
}

/// The `AudioConfiguration` fields `ChannelMap` reads (`hosts/audio/AudioConfiguration.h`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioConfiguration {
    pub inputs: Vec<u32>,
    pub outputs: Vec<u32>,
    pub explicit_outputs: bool,
    pub device_channels: u32,
}

impl Default for AudioConfiguration {
    fn default() -> Self {
        AudioConfiguration { inputs: Vec::new(), outputs: vec![0, 1], explicit_outputs: false, device_channels: 0 }
    }
}

impl AudioConfiguration {
    /// A channel list: `"none"` is empty; otherwise comma-separated unique zero-based indices 0..=255
    /// (`AudioConfiguration.h`'s `parseChannels`). Parsing matches `std::from_chars` for `uint32_t`: decimal
    /// digits only, no sign or whitespace, overflow rejected.
    pub fn parse_channels(text: &str) -> Result<Vec<u32>, ConfigError> {
        if text == "none" {
            return Ok(Vec::new());
        }
        let mut result = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let comma = rest.find(',');
            let item = match comma {
                Some(at) => &rest[..at],
                None => rest,
            };
            let n = parse_u32_digits(item).ok_or(ConfigError::InvalidOrDuplicateChannel)?;
            if n >= 256 || result.contains(&n) {
                return Err(ConfigError::InvalidOrDuplicateChannel);
            }
            result.push(n);
            match comma {
                None => return Ok(result),
                Some(at) => rest = &rest[at + 1..],
            }
        }
        Err(ConfigError::EmptyOrIncomplete)
    }

    /// Checks the channel lists and device channel count (`AudioConfiguration.h`'s `validate`, the checks
    /// `ChannelMap` and the audio options make).
    pub fn validate(&self) -> Result<(), ConfigError> {
        for list in [&self.inputs, &self.outputs] {
            let mut seen = [false; 256];
            for &c in list {
                if c >= 256 || seen[c as usize] {
                    return Err(ConfigError::InvalidOrDuplicateChannel);
                }
                seen[c as usize] = true;
            }
        }
        if self.outputs.is_empty() {
            return Err(ConfigError::NoOutputs);
        }
        if !self.explicit_outputs && self.outputs.as_slice() != [0, 1] {
            return Err(ConfigError::CustomOutputsWithoutExplicit);
        }
        for list in [&self.inputs, &self.outputs] {
            for &c in list {
                if self.device_channels != 0 && c >= self.device_channels {
                    return Err(ConfigError::ChannelBeyondDevice);
                }
            }
        }
        Ok(())
    }
}

/// `std::from_chars` for an unsigned decimal integer, as `parseChannels` uses it: digits only, no leading `+`
/// or whitespace, overflowing values rejected.
fn parse_u32_digits(item: &str) -> Option<u32> {
    if item.is_empty() {
        return None;
    }
    let mut value = 0u32;
    for b in item.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
    }
    Some(value)
}

/// Why `ChannelMap::new` refused a configuration or block size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelMapError {
    Configuration(ConfigError),
    /// `ChannelMap.h`: "Audio device needs a positive block size".
    ZeroMaxFrames,
    /// The output staging buffer's size overflowed or could not be allocated.
    TooLarge,
}

/// A CLAP audio port (`kick::clap::Port`), as `AudioLayout` carries it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioPort {
    pub id: u32,
    pub name: String,
    pub channels: u32,
    pub flags: u32,
}

/// The graph's external audio layout (`oscairn::AudioLayout`), as `ChannelMap::layout` returns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioLayout {
    pub inputs: Vec<AudioPort>,
    pub outputs: Vec<AudioPort>,
}

/// Independent of the audio device so channel ordering and isolation can be tested without hardware
/// (`ChannelMap.h`'s `ChannelMap`). Open a contiguous prefix of physical device channels: callback indices then
/// agree with physical indices even on backends which compact active-channel arrays.
pub struct ChannelMap {
    config: AudioConfiguration,
    max_frames: u32,
    output_buffer: Vec<f32>,
    mapped_outputs: [bool; MAX_AUDIO_CHANNELS as usize],
}

impl ChannelMap {
    /// Builds a map for `config`, with a positive block size `max_frames` (`ChannelMap.h`'s constructor).
    pub fn new(config: AudioConfiguration, max_frames: u32) -> Result<Self, ChannelMapError> {
        config.validate().map_err(ChannelMapError::Configuration)?;
        if max_frames == 0 {
            return Err(ChannelMapError::ZeroMaxFrames);
        }
        let total = (config.outputs.len() as u64) * u64::from(max_frames);
        let total = usize::try_from(total).map_err(|_| ChannelMapError::TooLarge)?;
        let mut output_buffer = Vec::new();
        output_buffer.try_reserve_exact(total).map_err(|_| ChannelMapError::TooLarge)?;
        output_buffer.resize(total, 0.0);
        let mut mapped_outputs = [false; MAX_AUDIO_CHANNELS as usize];
        for &c in &config.outputs {
            mapped_outputs[c as usize] = true;
        }
        Ok(ChannelMap { config, max_frames, output_buffer, mapped_outputs })
    }

    pub fn configuration(&self) -> &AudioConfiguration {
        &self.config
    }

    /// The channels a list requires, or 0 for an empty list (`ChannelMap.h`'s `required`). A maximum of
    /// `u32::MAX` wraps to 0 as the C++ `uint32_t` arithmetic does.
    pub fn required(channels: &[u32]) -> u32 {
        match channels.iter().max() {
            Some(&max) => max.wrapping_add(1),
            None => 0,
        }
    }

    /// The graph's external audio layout for this device map (`ChannelMap.h`'s `layout`).
    pub fn layout(&self) -> AudioLayout {
        let inputs = if self.config.inputs.is_empty() {
            Vec::new()
        } else {
            vec![AudioPort { id: 0, name: "Device inputs".to_string(), channels: self.config.inputs.len() as u32, flags: 0 }]
        };
        let outputs = vec![AudioPort { id: 0, name: "Device outputs".to_string(), channels: self.config.outputs.len() as u32, flags: 0 }];
        AudioLayout { inputs, outputs }
    }

    /// Renders `frames` frames in blocks of at most `max_frames` (`ChannelMap.h`'s `process`). `inputs` and
    /// `outputs` are the device's channel arrays; `None` is a null channel pointer. Render must overwrite every
    /// logical output, including silence on failure. Capture points into the device buffers; playback is staged
    /// separately until render returns, preserving duplex aliasing without a second capture copy.
    ///
    /// `render` is called with the mapped input slices (at the block's offset), the mapped staging output slices,
    /// the block's frames and its offset into the callback's buffer. Returns false, after silencing the device
    /// outputs, for a null array entry, a missing required channel, a short buffer or a zero block size.
    pub fn process<F>(&mut self, inputs: &[Option<&[f32]>], outputs: &mut [Option<&mut [f32]>], frames: u32, mut render: F) -> bool
    where
        F: FnMut(&[&[f32]], &mut [&mut [f32]], u32, u32) -> bool,
    {
        let ni = inputs.len();
        let no = outputs.len();
        let mono_default = !self.config.explicit_outputs && no == 1;
        if no == 0
            || frames == 0
            || ni > MAX_AUDIO_CHANNELS as usize
            || no > MAX_AUDIO_CHANNELS as usize
            || ni < Self::required(&self.config.inputs) as usize
            || (!mono_default && no < Self::required(&self.config.outputs) as usize)
        {
            Self::silence(outputs, frames);
            return false;
        }
        let frame_count = frames as usize;
        for &c in &self.config.inputs {
            match inputs.get(c as usize) {
                Some(Some(slice)) if slice.len() >= frame_count => {}
                _ => {
                    Self::silence(outputs, frames);
                    return false;
                }
            }
        }
        for &c in &self.config.outputs {
            if (c as usize) < no && !matches!(outputs.get(c as usize), Some(Some(_))) {
                Self::silence(outputs, frames);
                return false;
            }
        }
        if outputs.iter().any(|out| out.as_deref().is_some_and(|slice| slice.len() < frame_count)) {
            Self::silence(outputs, frames);
            return false;
        }

        let input_count = self.config.inputs.len();
        let output_count = self.config.outputs.len();
        let mut ok = true;
        let mut offset = 0u32;
        while offset < frames {
            let n = self.max_frames.min(frames - offset);
            let n_usize = n as usize;
            let offset_usize = offset as usize;

            let empty: &[f32] = &[];
            let mut in_slices: [&[f32]; MAX_AUDIO_CHANNELS as usize] = [empty; MAX_AUDIO_CHANNELS as usize];
            for (i, &c) in self.config.inputs.iter().enumerate() {
                if let Some(Some(slice)) = inputs.get(c as usize) {
                    in_slices[i] = &slice[offset_usize..offset_usize + n_usize];
                }
            }

            let rendered = {
                let mut out_slices: [&mut [f32]; MAX_AUDIO_CHANNELS as usize] = std::array::from_fn(|_| &mut [][..]);
                let mut remaining: &mut [f32] = &mut self.output_buffer;
                for out in out_slices.iter_mut().take(output_count) {
                    let (chunk, rest) = remaining.split_at_mut(self.max_frames as usize);
                    *out = &mut chunk[..n_usize];
                    remaining = rest;
                }
                render(&in_slices[..input_count], &mut out_slices[..output_count], n, offset)
            };
            ok = ok && rendered;

            for (c, output) in outputs.iter_mut().enumerate().take(no) {
                if !self.mapped_outputs[c] {
                    if let Some(slice) = output.as_deref_mut() {
                        slice[offset_usize..offset_usize + n_usize].fill(0.0);
                    }
                }
            }
            for c in 0..output_count {
                let dest = self.config.outputs[c] as usize;
                if dest < no {
                    if let Some(dest_slice) = outputs[dest].as_deref_mut() {
                        let source = &self.output_buffer[c * self.max_frames as usize..c * self.max_frames as usize + n_usize];
                        dest_slice[offset_usize..offset_usize + n_usize].copy_from_slice(source);
                    }
                }
            }
            offset += n;
        }
        ok
    }

    fn silence(outputs: &mut [Option<&mut [f32]>], frames: u32) {
        let n = frames as usize;
        for out in outputs.iter_mut() {
            if let Some(slice) = out.as_deref_mut() {
                let len = n.min(slice.len());
                slice[..len].fill(0.0);
            }
        }
    }
}

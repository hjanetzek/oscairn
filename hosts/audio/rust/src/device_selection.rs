// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pure device selection from `hosts/audio/DeviceSelection.h` and the null
//! backend's open rules. These are control-thread operations: they may allocate,
//! but contain no device access, unsafe code, or audio-thread work.

use crate::channel_map::{AudioConfiguration, ChannelMap};

/// The device fields outside `channel_map::AudioConfiguration`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceSettings {
    pub input_device: String,
    pub output_device: String,
    pub null_device: bool,
}

/// `Control::AudioSetting`, including the optional fields used by `audio.set`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioSetting {
    pub output: Option<String>,
    pub input: Option<String>,
    pub sample_rate: Option<f64>,
    pub buffer_size: Option<u32>,
}

/// `Control::AudioDevice` as returned by `audio.devices`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioDevice {
    pub name: String,
    pub sample_rates: Vec<f64>,
    pub buffer_sizes: Vec<u32>,
}

/// `Control::AudioDevices`, the snapshot validated by `audio.set`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioDevices {
    pub outputs: Vec<AudioDevice>,
    pub inputs: Vec<AudioDevice>,
    pub output: String,
    pub input: String,
    pub sample_rate: f64,
    pub buffer_size: u32,
    pub source: String,
    pub notice: String,
    pub fixed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceCandidate {
    pub output: String,
    pub input: String,
    pub source: String,
}

/// `DeviceSelection.h`'s `deviceFixed`: an explicit map or the null device fixes
/// the device, independently of whether a saved choice exists.
pub fn device_fixed(config: &AudioConfiguration, settings: &DeviceSettings) -> bool {
    config.explicit_outputs || settings.null_device
}

/// Startup candidate order from `AudioEngine.cpp:92-99`: user, profile, default;
/// a fixed profile with no candidates, or the null device, leaves one candidate.
pub fn device_candidates(
    config: &AudioConfiguration,
    settings: &DeviceSettings,
    choice: &AudioSetting,
) -> Vec<DeviceCandidate> {
    let inputs = if config.inputs.is_empty() {
        0
    } else {
        ChannelMap::required(&config.inputs).max(config.device_channels)
    };
    let fixed = device_fixed(config, settings);
    let mut candidates = Vec::new();
    if choice.output.is_some() || (choice.input.is_some() && inputs != 0) {
        candidates.push(DeviceCandidate {
            output: choice.output.clone().unwrap_or_else(|| settings.output_device.clone()),
            input: if inputs != 0 {
                choice.input.clone().unwrap_or_else(|| settings.input_device.clone())
            } else {
                String::new()
            },
            source: "user".to_string(),
        });
    }
    if !settings.output_device.is_empty() || !settings.input_device.is_empty() {
        candidates.push(DeviceCandidate {
            output: settings.output_device.clone(),
            input: settings.input_device.clone(),
            source: "profile".to_string(),
        });
    }
    if !fixed || candidates.is_empty() {
        candidates.push(DeviceCandidate { output: String::new(), input: String::new(), source: "default".to_string() });
    }
    if settings.null_device {
        candidates = vec![DeviceCandidate {
            output: "null".to_string(),
            input: if inputs != 0 { "null".to_string() } else { String::new() },
            source: "null".to_string(),
        }];
    }
    candidates
}

/// `AudioBackend.h`'s request after `AudioEngine::openStream` fills it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StreamRequest {
    pub output: String,
    pub input: String,
    pub output_channels: u32,
    pub input_channels: u32,
    pub exact_channels: bool,
    pub rate: f64,
    pub frames: u32,
}

/// `DeviceSelection.h`'s `makeStreamRequest`. `ChannelMap::required` retains
/// the C++ uint32 wrap at `u32::MAX`; no channel count is used as an index.
pub fn make_stream_request(
    config: &AudioConfiguration,
    output: &str,
    input: &str,
    rate: f64,
    frames: u32,
) -> StreamRequest {
    StreamRequest {
        output: output.to_string(),
        input: input.to_string(),
        input_channels: if config.inputs.is_empty() {
            0
        } else {
            ChannelMap::required(&config.inputs).max(config.device_channels)
        },
        output_channels: ChannelMap::required(&config.outputs).max(config.device_channels),
        exact_channels: config.explicit_outputs || config.device_channels > 0,
        rate,
        frames,
    }
}

/// The channel count to open from the counts a device offers. This is the rule
/// used by `hosts/audio-device/src/host.rs`: exact maps require equality; otherwise
/// prefer the most count up to the request, then the fewest above it.
pub fn pick_channels(have: &[u32], want: u32, exact: bool) -> Option<u32> {
    if exact {
        return have.iter().copied().find(|&count| count == want);
    }
    have.iter()
        .copied()
        .filter(|&count| count <= want)
        .max()
        .or_else(|| have.iter().copied().filter(|&count| count > want).min())
}

fn find_audio_device<'a>(list: &'a [AudioDevice], name: &str, what: &str) -> Result<&'a AudioDevice, String> {
    list.iter()
        .find(|device| device.name == name)
        .ok_or_else(|| format!("No audio {what} is named {name}"))
}

fn offered_rates(values: &[f64]) -> String {
    let mut out = String::new();
    for &value in values {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(&(value as i64).to_string());
    }
    out
}

fn offered_sizes(values: &[u32]) -> String {
    let mut out = String::new();
    for &value in values {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(&value.to_string());
    }
    out
}

/// `AudioEngine::setDevice`'s checks before opening a stream. The returned
/// error text is the C++ text, including the offered-value formatting.
pub fn validate_device_setting(
    now: &AudioDevices,
    setting: &AudioSetting,
    config: &AudioConfiguration,
    settings: &DeviceSettings,
    fixed: bool,
) -> Result<(), String> {
    if fixed
        && (setting.output.as_ref().is_some_and(|name| *name != now.output)
            || setting.input.as_ref().is_some_and(|name| *name != now.input))
    {
        let prefix = if settings.null_device {
            "--audio null fixes the audio device: "
        } else {
            "The device profile fixes the audio device: "
        };
        return Err(format!("{prefix}{}", now.output));
    }
    if setting.input.is_some() && config.inputs.is_empty() {
        return Err("This engine opens no audio input".to_string());
    }
    let output_name = setting.output.clone().unwrap_or_else(|| now.output.clone());
    let output = find_audio_device(&now.outputs, &output_name, "output")?;
    if let Some(input) = &setting.input {
        find_audio_device(&now.inputs, input, "input")?;
    }
    if let Some(rate) = setting.sample_rate {
        if !output.sample_rates.iter().any(|offered| (offered - rate).abs() < 0.5) {
            return Err(format!(
                "{} Hz is not a sample rate {} offers ({})",
                rate as i64,
                output.name,
                offered_rates(&output.sample_rates)
            ));
        }
    }
    if let Some(size) = setting.buffer_size {
        if !output.buffer_sizes.contains(&size) {
            return Err(format!(
                "{size} is not a buffer size {} offers ({})",
                output.name,
                offered_sizes(&output.buffer_sizes)
            ));
        }
    }
    Ok(())
}

/// `NullBackend.h`'s device record, without its mutex or stream ownership.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NullDevice {
    pub name: String,
    pub rates: Vec<f64>,
    pub buffer_sizes: Vec<u32>,
    pub channels: u32,
}

/// `NullBackend.h`'s opened stream information.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StreamInfo {
    pub output: String,
    pub input: String,
    pub output_channels: u32,
    pub input_channels: u32,
    pub rate: f64,
    pub frames: u32,
}

fn find_null_device<'a>(
    name: &str,
    input: bool,
    outputs: &'a [NullDevice],
    inputs: &'a [NullDevice],
) -> Option<&'a NullDevice> {
    let list = if input { inputs } else { outputs };
    if list.is_empty() {
        return None;
    }
    if name.is_empty() {
        return list.first();
    }
    list.iter().find(|device| device.name == name)
}

/// The pure part of `NullBackend::open`: lookup, refusal, exact-channel check,
/// and the opened information. Empty capability lists are refused rather than
/// indexing element zero as the C++ fake does for malformed devices.
pub fn open_null<F>(
    request: &StreamRequest,
    outputs: &[NullDevice],
    inputs: &[NullDevice],
    refuse: F,
) -> Result<StreamInfo, String>
where
    F: Fn(&str) -> String,
{
    let output = find_null_device(&request.output, false, outputs, inputs)
        .ok_or_else(|| format!("no audio output device is named {}", request.output))?;
    let input = if request.input_channels != 0 {
        Some(
            find_null_device(&request.input, true, outputs, inputs)
                .ok_or_else(|| format!("no audio input device is named {}", request.input))?,
        )
    } else {
        None
    };
    let refusal = refuse(&output.name);
    if !refusal.is_empty() {
        return Err(refusal);
    }
    if request.exact_channels
        && (request.output_channels > output.channels
            || request.input_channels > input.map_or(0, |device| device.channels))
    {
        return Err("it lacks the channels asked for".to_string());
    }
    let rate = if request.rate > 0.0 {
        request.rate
    } else {
        *output
            .rates
            .first()
            .ok_or_else(|| format!("audio output device {} has no default sample rate", output.name))?
    };
    let frames = if request.frames > 0 {
        request.frames
    } else {
        *output
            .buffer_sizes
            .first()
            .ok_or_else(|| format!("audio output device {} has no default buffer size", output.name))?
    };
    Ok(StreamInfo {
        output: output.name.clone(),
        input: input.map(|device| device.name.clone()).unwrap_or_default(),
        output_channels: output.channels,
        input_channels: input.map_or(0, |device| device.channels.min(request.input_channels)),
        rate,
        frames,
    })
}

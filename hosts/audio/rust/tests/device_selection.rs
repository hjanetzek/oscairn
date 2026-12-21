// SPDX-License-Identifier: AGPL-3.0-or-later
// Device fixtures mirror device_selection_test.cpp:44-55; the 8-channel/128-frame
// case mirrors device_channels_test.cpp:44-67.

use oscairn_audio_host::channel_map::{AudioConfiguration, ChannelMap};
use oscairn_audio_host::device_selection::{
    device_candidates, device_fixed, make_stream_request, open_null, pick_channels, validate_device_setting,
    AudioDevice, AudioDevices, AudioSetting, DeviceSettings, NullDevice, StreamRequest,
};

fn setting(output: Option<&str>, rate: Option<f64>, size: Option<u32>) -> AudioSetting {
    AudioSetting {
        output: output.map(str::to_string),
        sample_rate: rate,
        buffer_size: size,
        ..AudioSetting::default()
    }
}

fn devices() -> AudioDevices {
    AudioDevices {
        outputs: vec![
            AudioDevice {
                name: "Studio".into(),
                sample_rates: vec![44100.0, 48000.0, 96000.0],
                buffer_sizes: vec![64, 128, 256, 512],
            },
            AudioDevice {
                name: "Headphones".into(),
                sample_rates: vec![48000.0],
                buffer_sizes: vec![128, 256],
            },
            AudioDevice {
                name: "Broken".into(),
                sample_rates: vec![44100.0, 48000.0, 96000.0],
                buffer_sizes: vec![64, 128, 256, 512],
            },
        ],
        output: "Studio".into(),
        ..AudioDevices::default()
    }
}

#[test]
fn startup_candidates_cover_user_profile_default_fixed_and_null() {
    let config = AudioConfiguration::default();
    let settings = DeviceSettings { output_device: "Studio".into(), ..DeviceSettings::default() };
    let choice = setting(Some("Headphones"), None, None);
    let candidates = device_candidates(&config, &settings, &choice);
    assert_eq!(candidates.iter().map(|candidate| candidate.source.as_str()).collect::<Vec<_>>(), ["user", "profile", "default"]);
    assert_eq!(candidates[0].output, "Headphones");
    assert_eq!(candidates[1].output, "Studio");

    let fixed = AudioConfiguration { explicit_outputs: true, ..AudioConfiguration::default() };
    assert!(device_fixed(&fixed, &settings));
    let candidates = device_candidates(&fixed, &settings, &AudioSetting::default());
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].source, "profile");

    let null = DeviceSettings { null_device: true, ..DeviceSettings::default() };
    let candidates = device_candidates(&config, &null, &choice);
    assert_eq!(candidates.len(), 1);
    assert_eq!((candidates[0].output.as_str(), candidates[0].input.as_str(), candidates[0].source.as_str()), ("null", "", "null"));

    let with_inputs = AudioConfiguration { inputs: vec![0, 1], ..AudioConfiguration::default() };
    let candidates = device_candidates(&with_inputs, &null, &AudioSetting::default());
    assert_eq!(candidates[0].input, "null");
    let wrapped = AudioConfiguration { inputs: vec![u32::MAX], ..AudioConfiguration::default() };
    let input_choice = AudioSetting { input: Some("Mic".into()), ..AudioSetting::default() };
    let candidates = device_candidates(&wrapped, &settings, &input_choice);
    assert_eq!(candidates.iter().map(|candidate| candidate.source.as_str()).collect::<Vec<_>>(), ["profile", "default"]);
    let candidates = device_candidates(&wrapped, &null, &AudioSetting::default());
    assert_eq!(candidates[0].input, "");
}

#[test]
fn stream_requests_and_channel_picking_cover_device_channel_rules() {
    let request = make_stream_request(&AudioConfiguration::default(), "Studio", "", 48000.0, 256);
    assert_eq!((request.input_channels, request.output_channels, request.exact_channels), (0, 2, false));
    assert_eq!((request.output.as_str(), request.rate, request.frames), ("Studio", 48000.0, 256));

    let config = AudioConfiguration { inputs: vec![4, 1], outputs: vec![7, 6], explicit_outputs: true, device_channels: 16, ..AudioConfiguration::default() };
    let request = make_stream_request(&config, "Interface", "Mic", 96000.0, 128);
    assert_eq!((request.input_channels, request.output_channels, request.exact_channels), (16, 16, true));

    let wrapped = AudioConfiguration { outputs: vec![u32::MAX], explicit_outputs: true, ..AudioConfiguration::default() };
    assert_eq!(make_stream_request(&wrapped, "", "", 0.0, 0).output_channels, 0);
    let huge = AudioConfiguration { device_channels: u32::MAX, ..AudioConfiguration::default() };
    let huge_request = make_stream_request(&huge, "", "", 0.0, 0);
    assert_eq!(huge_request.output_channels, u32::MAX);
    assert!(huge_request.exact_channels);

    assert_eq!(pick_channels(&[8, 8, 8], 2, false), Some(8));
    assert_eq!(pick_channels(&[2, 8], 2, false), Some(2));
    assert_eq!(pick_channels(&[1], 2, false), Some(1));
    assert_eq!(pick_channels(&[1, 6], 2, false), Some(1));
    assert_eq!(pick_channels(&[8], 2, true), None);
    assert_eq!(pick_channels(&[6, 8], 6, true), Some(6));
    assert_eq!(pick_channels(&[], 2, false), None);
    assert_eq!(pick_channels(&[0, u32::MAX], 0, false), Some(0));
    assert_eq!(pick_channels(&[u32::MAX], u32::MAX, true), Some(u32::MAX));
}

#[test]
fn setting_validation_matches_device_selection_refusals() {
    let config = AudioConfiguration::default();
    let settings = DeviceSettings::default();
    let now = devices();
    assert!(validate_device_setting(&now, &setting(Some("Headphones"), Some(48000.0), Some(256)), &config, &settings, false).is_ok());
    assert_eq!(
        validate_device_setting(&now, &setting(None, Some(12345.0), None), &config, &settings, false).unwrap_err(),
        "12345 Hz is not a sample rate Studio offers (44100, 48000, 96000)"
    );
    // The rate is checked against the requested output (Headphones), not the current one (Studio offers 96000).
    assert_eq!(
        validate_device_setting(&now, &setting(Some("Headphones"), Some(96000.0), None), &config, &settings, false).unwrap_err(),
        "96000 Hz is not a sample rate Headphones offers (48000)"
    );
    assert_eq!(
        validate_device_setting(&now, &setting(None, None, Some(100)), &config, &settings, false).unwrap_err(),
        "100 is not a buffer size Studio offers (64, 128, 256, 512)"
    );
    assert_eq!(
        validate_device_setting(&now, &setting(Some("Nowhere"), None, None), &config, &settings, false).unwrap_err(),
        "No audio output is named Nowhere"
    );
    let input = AudioSetting { input: Some("Microphone".into()), ..AudioSetting::default() };
    assert_eq!(validate_device_setting(&now, &input, &config, &settings, false).unwrap_err(), "This engine opens no audio input");

    let fixed = AudioConfiguration { explicit_outputs: true, ..AudioConfiguration::default() };
    assert_eq!(
        validate_device_setting(&now, &setting(Some("Headphones"), None, None), &fixed, &settings, true).unwrap_err(),
        "The device profile fixes the audio device: Studio"
    );
    let null = DeviceSettings { null_device: true, ..DeviceSettings::default() };
    let null_now = AudioDevices { output: "null".into(), ..AudioDevices::default() };
    assert_eq!(
        validate_device_setting(&null_now, &setting(Some("Studio"), None, None), &config, &null, true).unwrap_err(),
        "--audio null fixes the audio device: null"
    );
    assert!(validate_device_setting(&now, &setting(Some("Studio"), None, Some(128)), &fixed, &settings, true).is_ok());
    assert!(validate_device_setting(&AudioDevices::default(), &AudioSetting::default(), &config, &settings, false).is_err());
}

fn null_device(name: &str, channels: u32) -> NullDevice {
    NullDevice { name: name.into(), rates: vec![48000.0], buffer_sizes: vec![128], channels }
}

#[test]
fn null_open_covers_eight_channels_refusal_and_later_device() {
    let request = StreamRequest { output_channels: 2, ..StreamRequest::default() };
    let info = open_null(&request, &[null_device("Interface", 8)], &[], |_| String::new()).unwrap();
    assert_eq!(info.output_channels, 8);
    assert_eq!((info.rate, info.frames), (48000.0, 128));

    let exact = StreamRequest { output_channels: 9, exact_channels: true, ..StreamRequest::default() };
    assert_eq!(open_null(&exact, &[null_device("Interface", 8)], &[], |_| String::new()).unwrap_err(), "it lacks the channels asked for");
    let exact_fewer = StreamRequest { output_channels: 2, exact_channels: true, ..StreamRequest::default() };
    assert_eq!(open_null(&exact_fewer, &[null_device("Interface", 8)], &[], |_| String::new()).unwrap().output_channels, 8);
    let exact_eight = StreamRequest { output_channels: 8, exact_channels: true, ..StreamRequest::default() };
    assert_eq!(open_null(&exact_eight, &[null_device("Interface", 8)], &[], |_| String::new()).unwrap().output_channels, 8);

    assert!(open_null(&request, &[], &[], |_| String::new()).is_err());
    assert_eq!(open_null(&request, &[null_device("Studio", 2)], &[], |_| String::new()).unwrap().output, "Studio");
    assert_eq!(
        open_null(&request, &[null_device("Broken", 2)], &[], |name| if name == "Broken" { "the fake device refuses to open".into() } else { String::new() }).unwrap_err(),
        "the fake device refuses to open"
    );
}

#[test]
fn hostile_null_devices_do_not_panic() {
    let empty = NullDevice::default();
    let request = StreamRequest::default();
    assert!(open_null(&request, std::slice::from_ref(&empty), &[], |_| String::new()).is_err());
    assert!(open_null(&request, &[], &[], |_| String::new()).is_err());
    let requested = StreamRequest { rate: 96000.0, frames: 256, ..StreamRequest::default() };
    assert!(open_null(&requested, &[empty], &[], |_| String::new()).is_ok());
    let huge = StreamRequest { output_channels: u32::MAX, exact_channels: true, ..StreamRequest::default() };
    assert!(open_null(&huge, &[null_device("Interface", u32::MAX)], &[], |_| String::new()).is_ok());
    let huge_input = StreamRequest { input: "Mic".into(), input_channels: u32::MAX, exact_channels: true, ..StreamRequest::default() };
    assert!(open_null(&huge_input, &[null_device("Interface", u32::MAX)], &[null_device("Mic", u32::MAX)], |_| String::new()).is_ok());
}

#[test]
fn eight_channel_map_plays_only_the_main_channels() {
    let mut map = ChannelMap::new(AudioConfiguration::default(), 128).unwrap();
    let mut storage = vec![vec![1.0f32; 128]; 8];
    {
        let mut outputs: Vec<Option<&mut [f32]>> = storage.iter_mut().map(|channel| Some(channel.as_mut_slice())).collect();
        assert!(map.process(&[], &mut outputs, 128, |_, logical, frames, _| {
            for (index, channel) in logical.iter_mut().enumerate() {
                channel[..frames as usize].fill(if index < 2 { 1.0 } else { 0.0 });
            }
            true
        }));
    }
    let peaks: Vec<f32> = storage.iter().map(|channel| channel.iter().fold(0.0f32, |peak, &sample| peak.max(sample.abs()))).collect();
    assert!(peaks[0] > 0.01 && peaks[1] > 0.01);
    assert!(peaks[2..].iter().all(|&peak| peak == 0.0));
}

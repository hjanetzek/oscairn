// SPDX-License-Identifier: MIT
//! `oscairn.voice-budget`'s order and reports, by the rules voice-budget.h gives.
use oscairn_plugin::voices::*;
use oscairn_plugin::{Note, VoiceContext, VoiceImportance, VoiceNote};

/// A held voice of context 0 at a level, an age serial and a time that is past the struck mark.
fn held(loudness: f64, age: u64) -> Candidate {
    Candidate { held: true, loudness, age, age_ms: 100.0, ..Candidate::default() }
}
fn first(voices: &[Candidate], limits: &Limits, incoming: Option<u32>, only: Option<u32>) -> Option<usize> {
    victim(&voices.iter().copied().map(Some).collect::<Vec<_>>(), limits, incoming, only)
}

#[test]
fn voices_go_released_then_pedaled_then_held_and_quietest_first() {
    let l = Limits::default();
    let up = |c: Candidate| Candidate { held: false, ..c };
    let pedaled = Candidate { pedaled: true, ..up(held(0.1, 1)) };
    // The tier outranks the level.
    assert_eq!(first(&[held(0.01, 1), pedaled, up(held(1.0, 9))], &l, None, None), Some(2));
    assert_eq!(first(&[held(0.01, 1), pedaled], &l, None, None), Some(1));
    // Inaudible (under -60 dB) counts as released, unless just struck: then its level says nothing yet.
    assert_eq!(first(&[pedaled, held(0.0009, 5)], &l, None, None), Some(1));
    assert_eq!(first(&[pedaled, Candidate { age_ms: 49.0, ..held(0.0009, 5) }], &l, None, None), Some(0));
    assert_eq!(first(&[Candidate { age_ms: 49.0, ..held(0.01, 5) }, held(1.0, 1)], &l, None, None), Some(1));
    // Quietest, then oldest; ten seconds count as 10 dB and no more.
    assert_eq!(first(&[held(0.5, 1), held(0.4, 2), held(0.4, 3)], &l, None, None), Some(1));
    let old = |age_ms, loudness| Candidate { age_ms, ..held(loudness, 1) };
    assert_eq!(first(&[old(10_000.0, 1.0), held(0.33, 2)], &l, None, None), Some(0));
    assert_eq!(first(&[old(60_000.0, 1.0), held(0.3, 2)], &l, None, None), Some(1));
    // A free slot is none, and an ending voice frees nothing.
    assert_eq!(victim(&[None, Some(Candidate { ending: true, ..up(held(0.5, 1)) })], &l, None, None), None);
}

#[test]
fn a_context_keeps_its_reserve_its_mono_key_and_its_priority() {
    let of = |context, c: Candidate| Candidate { context, selected: true, ..c };
    let voices = [of(1, held(0.1, 1)), of(2, held(0.5, 2)), of(2, held(0.6, 3))];
    let mut l = Limits::default();
    // Within a tier the incoming voice's own context gives first.
    assert_eq!((first(&voices, &l, None, None), first(&voices, &l, Some(2), None), first(&voices, &l, None, Some(2))), (Some(0), Some(1), Some(1)));
    // One reserved: context 1 keeps its only voice, but not from its own new one.
    l.set(2, &[VoiceContext { context: 1, reserve: 1, ..VoiceContext::default() }]);
    assert_eq!((l.limit, first(&voices, &l, None, None), first(&voices, &l, Some(1), None)), (2, Some(1), Some(0)));
    // The higher priority gives last.
    l.set(0, &[VoiceContext { context: 1, priority: 9, ..VoiceContext::default() }]);
    assert_eq!(first(&voices, &l, None, None), Some(1));
    // Mono, by the host for every selected context (an own entry wins), or by the sound itself.
    let mono = VoiceContext { context: u32::MAX, flags: 1, ..VoiceContext::default() };
    l.set(0, &[mono, VoiceContext { context: 2, ..VoiceContext::default() }]);
    assert_eq!((first(&voices, &l, Some(1), None), first(&voices[..1], &l, Some(1), None)), (Some(1), None));
    assert_eq!(first(&[Candidate { mono: true, ..voices[0] }], &Limits::default(), Some(1), None), None);
}

#[test]
fn the_report_lists_what_a_lowered_limit_then_gives_up() {
    let mut l = Limits::default();
    l.set(0, &[VoiceContext { context: 0, reserve: 2, ..VoiceContext::default() }]);
    // Twenty held voices, each quieter than the last, and one pedaled in another context.
    let mut voices: Vec<_> = (0..20).map(|i| Some(held(1.0 / f64::from(i + 1), i as u64))).collect();
    voices.push(Some(Candidate { context: 7, held: false, pedaled: true, weight: 3.0, ..held(1.0, 99) }));
    let mut report = Importance::<2>::default();
    report.list(&voices, &l);
    let mut out = [VoiceImportance::default(); 4];
    assert_eq!((report.write(&mut out), report.truncated), (2, false));
    assert_eq!((out[0].context, out[0].voices, out[0].count, out[0].weight), (0, 20, 16, 20.0));
    assert_eq!((out[0].least[0].tier, out[0].least[0].level_db, out[0].least[0].age_ms), (2, level_db(1.0 / 20.0), 100));
    assert_eq!((out[1].context, out[1].voices, out[1].count, out[1].least[0].tier, out[1].least[0].weight), (7, 1, 1, 1, 3.0));
    // Levels move after the report; the listed order stands, across contexts by tier.
    voices[0].as_mut().unwrap().loudness = 0.002;
    let mut gone = Vec::new();
    for _ in 0..3 {
        let v = report.next(&voices, &l, None).unwrap();
        gone.push(v);
        voices[v] = None;
    }
    assert_eq!(gone, [20, 19, 18]);
    // A newer note in a listed slot is not the listed one; with none of context 0's reserve to spare, nothing goes.
    voices[17].as_mut().unwrap().age = 500;
    assert_eq!(report.next(&voices, &l, Some(0)), Some(16));
    voices.truncate(2);
    assert_eq!(report.next(&voices, &l, None), None);
    // Within a context too the tier comes before the level.
    report.list(&[Some(held(0.1, 1)), Some(Candidate { held: false, ..held(1.0, 2) })], &Limits::default());
    report.write(&mut out);
    assert_eq!([out[0].least[0].tier, out[0].least[1].tier], [0, 2]);
    // Four held, two reserved: two listed. A third context, and a short buffer, are told.
    let four: Vec<_> = (0..4).map(|i| Some(held(0.5, i))).collect();
    report.list(&four, &l);
    assert_eq!((report.write(&mut out), out[0].count, report.truncated), (1, 2, false));
    assert_eq!((report.write(&mut []), report.truncated), (0, true));
    let three: Vec<_> = (0..3).map(|context| Some(Candidate { context, ..held(0.5, 1) })).collect();
    report.list(&three, &l);
    assert!(report.truncated);
}

#[test]
fn a_notes_voices_are_counted_together_at_the_loudest() {
    let note = |key| Note { id: -1, port: 0, channel: 2, key };
    let mut out = [VoiceNote::default(); 2];
    let mut r = Report::new(&mut out);
    for (key, loudness) in [(60, 0.5), (61, 0.1), (60, 0.75), (62, 1.0), (60, 0.25)] {
        r.add(note(key), loudness);
    }
    assert_eq!(r.count(), 2, "a third note has no room");
    assert_eq!((out[0].key, out[0].voices, out[0].loudness, out[1].key, out[1].voices), (60, 3, 0.75, 61, 1));
}

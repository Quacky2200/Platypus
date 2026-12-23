// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

use kira::AudioManagerSettings;
use platypus_audio::{Audio, OfflineBackend, PlayOptions, gain_to_db};
use platypus_core::Value;

const RATE: u32 = 8000;

fn audio() -> Audio<OfflineBackend> {
    let mut a = Audio::with_settings(AudioManagerSettings {
        backend_settings: RATE,
        ..Default::default()
    })
    .unwrap();
    a.set_sample_rate(RATE);
    a
}

/// The highest frequency there is: +0.5, -0.5, +0.5 ... (a low-pass should kill it).
fn buzz(seconds: f32) -> Vec<[f32; 2]> {
    (0..(seconds * RATE as f32) as usize)
        .map(|i| if i % 2 == 0 { [0.5, 0.5] } else { [-0.5, -0.5] })
        .collect()
}

/// A constant (DC) mono signal: easy to measure gains on.
fn tone(seconds: f32) -> Vec<[f32; 2]> {
    vec![[0.5, 0.5]; (seconds * RATE as f32) as usize]
}

/// Mean absolute level of each channel over the frames.
fn level(frames: &[[f32; 2]]) -> [f32; 2] {
    let n = frames.len().max(1) as f32;
    let sum = frames.iter().fold([0.0, 0.0], |acc, f| {
        [acc[0] + f[0].abs(), acc[1] + f[1].abs()]
    });
    [sum[0] / n, sum[1] / n]
}

fn op(a: &mut Audio<OfflineBackend>, name: &str, args: Vec<Value>) {
    a.apply(name, &args)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
}

fn num(v: f64) -> Value {
    Value::Number(v)
}

fn arr(items: &[f64]) -> Value {
    Value::Array(items.iter().copied().map(num).collect())
}

/// A 16-bit mono WAV file of a square wave.
fn wav(seconds: f32) -> Vec<u8> {
    let samples = (seconds * RATE as f32) as u32;
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((36 + samples * 2).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // PCM
    out.extend(1u16.to_le_bytes()); // mono
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend((samples * 2).to_le_bytes());
    for i in 0..samples {
        let v: i16 = if (i / 20) % 2 == 0 { 12000 } else { -12000 };
        out.extend(v.to_le_bytes());
    }
    out
}

// M4-AUD-01
#[test]
fn playing_a_sound_produces_output_then_reports_it_ended() {
    let mut a = audio();
    assert_eq!(level(&a.backend_mut().render(800)), [0.0, 0.0]);

    a.load(1, wav(0.25), false).unwrap();
    a.load(2, wav(0.25), true).unwrap();
    assert!(a.load(3, b"not audio".to_vec(), false).is_err());
    op(&mut a, "play", vec![num(10.0), num(1.0), Value::Null]);
    op(&mut a, "play", vec![num(11.0), num(2.0), Value::Null]);
    let [l, r] = level(&a.backend_mut().render(800));
    assert!(l > 0.3 && (l - r).abs() < 1e-3, "{l} {r}");
    assert_eq!(a.poll(), Vec::<u32>::new());

    // Both play out after a quarter second. The streamed one decodes on its own thread,
    // which can lag behind rendering this much faster than real time, so give it time.
    let mut ended = Vec::new();
    for _ in 0..500 {
        a.backend_mut().render(800);
        ended.extend(a.poll());
        if ended.len() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    ended.sort_unstable();
    assert_eq!(ended, vec![10, 11]);
    assert_eq!(level(&a.backend_mut().render(800)), [0.0, 0.0]);
    assert_eq!(a.playing(), 0);
}

// M11-ASY-10
#[test]
fn a_clip_decodes_in_the_background_and_ops_on_it_wait_in_order() {
    let mut a = audio();
    let bytes = wav(0.5);
    a.load_background(1, Box::new(move || Ok(bytes)));
    a.load_background(2, Box::new(|| Ok(b"not audio".to_vec())));
    a.load_background(3, Box::new(|| Err("missing file".into())));
    // Played at once: the play and the volume change wait for the clip.
    op(&mut a, "play", vec![num(10.0), num(1.0), Value::Null]);
    op(
        &mut a,
        "set",
        vec![num(10.0), Value::String("volume".into()), num(0.5)],
    );
    op(&mut a, "play", vec![num(11.0), num(2.0), Value::Null]);
    op(&mut a, "play", vec![num(12.0), num(3.0), Value::Null]);
    assert_eq!(a.playing(), 0, "nothing plays before the clip is there");
    a.finish_decodes(true);
    assert_eq!(a.decoding(), 0);
    let mut loaded = a.take_loaded();
    loaded.sort_by_key(|l| l.0);
    assert_eq!(loaded[0], (1, Ok(())));
    assert!(loaded[1].1.is_err() && loaded[2].1.as_ref().is_err_and(|e| e.contains("missing")));
    assert_eq!(a.playing(), 1, "the held play ran");
    let [l, _] = level(&a.backend_mut().render(800));
    assert!(
        l > 0.1 && l < 0.25,
        "the held volume change ran after it: {l}"
    );
    // The playbacks of the clips that failed end without playing.
    assert_eq!(a.poll(), vec![11, 12]);

    // Unloading a clip still decoding drops it and ends its playbacks.
    let bytes = wav(0.5);
    a.load_background(4, Box::new(move || Ok(bytes)));
    op(&mut a, "play", vec![num(13.0), num(4.0), Value::Null]);
    op(&mut a, "unload", vec![num(4.0)]);
    a.finish_decodes(true);
    assert!(a.take_loaded().is_empty(), "a dropped decode never arrives");
    assert!(a.poll().contains(&13));
}

// M4-AUD-03
#[test]
fn volume_pan_buses_and_stop() {
    let mut a = audio();
    a.load_frames(1, RATE, tone(5.0));
    // Half volume, hard right.
    a.play(
        1,
        1,
        None,
        PlayOptions {
            volume: 0.5,
            pan: 1.0,
            looped: true,
            ..Default::default()
        },
    )
    .unwrap();
    let [l, r] = level(&a.backend_mut().render(400));
    assert!(l < 1e-3 && r > 0.2, "hard right: {l} {r}");

    // A bus at a quarter volume scales what is played on it (0.5 × 0.25; centre
    // panning leaves both channels at full level).
    op(&mut a, "bus", vec![num(5.0), Value::Null, num(0.25)]);
    op(&mut a, "play", vec![num(2.0), num(1.0), num(5.0)]);
    op(&mut a, "stop", vec![num(1.0)]);
    a.backend_mut().render(400);
    let [l, r] = level(&a.backend_mut().render(400));
    assert!(
        (l - 0.125).abs() < 1e-3 && (r - 0.125).abs() < 1e-3,
        "bus: {l} {r}"
    );

    // Muting the master silences everything.
    op(&mut a, "trackVolume", vec![Value::Null, num(0.0)]);
    a.backend_mut().render(400);
    assert!(level(&a.backend_mut().render(400))[0] < 1e-3);
    assert_eq!(a.poll(), vec![1]);
}

// M5-APP-06
#[test]
fn muting_for_the_background_keeps_the_scripts_master_volume() {
    let mut a = audio();
    a.load_frames(1, RATE, tone(5.0));
    op(&mut a, "play", vec![num(1.0), num(1.0), Value::Null]);
    let full = level(&a.backend_mut().render(400))[0];
    assert!(full > 0.4, "{full}");

    a.set_muted(true);
    a.backend_mut().render(2000);
    assert!(level(&a.backend_mut().render(400))[0] < 1e-3);
    // The master set while muted applies once unmuted, not before.
    op(&mut a, "trackVolume", vec![Value::Null, num(0.5)]);
    a.backend_mut().render(400);
    assert!(level(&a.backend_mut().render(400))[0] < 1e-3);

    a.set_muted(false);
    a.backend_mut().render(2000);
    let back = level(&a.backend_mut().render(400))[0];
    assert!((back - full * 0.5).abs() < 0.02, "{back} vs {full}");
}

// M4-AUD-02
#[test]
fn emitters_fall_off_with_distance_and_pan_to_their_side() {
    let mut a = audio();
    a.load_frames(1, RATE, tone(5.0));
    // Listener at the origin facing -z (no rotation); emitters 1 m right and 10 m right,
    // full volume within 1 m and silent past 20 m.
    op(&mut a, "listener", vec![arr(&[0.0, 0.0, 0.0])]);
    op(
        &mut a,
        "emitter",
        vec![num(7.0), arr(&[1.0, 0.0, 0.0]), arr(&[1.0, 20.0])],
    );
    op(&mut a, "play", vec![num(1.0), num(1.0), num(7.0)]);
    a.backend_mut().render(400);
    let [near_l, near_r] = level(&a.backend_mut().render(400));
    assert!(near_r > near_l * 2.0, "panned right: {near_l} {near_r}");

    op(
        &mut a,
        "emitterPosition",
        vec![num(7.0), arr(&[10.0, 0.0, 0.0])],
    );
    a.backend_mut().render(400);
    let [_, far_r] = level(&a.backend_mut().render(400));
    assert!(
        far_r < near_r * 0.6 && far_r > 0.0,
        "fades with distance: {near_r} → {far_r}"
    );

    op(
        &mut a,
        "emitterPosition",
        vec![num(7.0), arr(&[30.0, 0.0, 0.0])],
    );
    a.backend_mut().render(400);
    assert!(
        level(&a.backend_mut().render(400))[1] < 1e-3,
        "silent past max distance"
    );

    // Moving it to the left swaps the channels.
    op(
        &mut a,
        "emitterPosition",
        vec![num(7.0), arr(&[-1.0, 0.0, 0.0])],
    );
    a.backend_mut().render(400);
    let [l, r] = level(&a.backend_mut().render(400));
    assert!(l > r * 2.0, "panned left: {l} {r}");
}

// M4-AUD-04
#[test]
fn gains_convert_to_decibels_and_bad_ops_fail() {
    assert_eq!(gain_to_db(1.0).0, 0.0);
    assert!((gain_to_db(0.5).0 + 6.0206).abs() < 1e-3);
    assert_eq!(gain_to_db(0.0), kira::Decibels::SILENCE);

    let mut a = audio();
    for (name, args) in [
        ("play", vec![num(1.0), num(99.0), Value::Null]),
        ("set", vec![num(1.0), "volume".into(), num(1.0)]),
        ("bus", vec![num(1.0), num(42.0)]),
        ("emitterPosition", vec![num(1.0), arr(&[0.0, 0.0, 0.0])]),
        ("listener", vec![arr(&[0.0, f64::NAN, 0.0])]),
        ("warp", vec![]),
    ] {
        assert!(a.apply(name, &args).is_err(), "{name} {args:?} should fail");
    }
    // Stopping something already finished is fine.
    op(&mut a, "stop", vec![num(123.0)]);
}

// ACO-FX-01
#[test]
fn a_bus_low_pass_removes_highs_and_opens_again() {
    let mut a = audio();
    a.load_frames(1, RATE, buzz(3.0));
    op(
        &mut a,
        "bus",
        vec![num(1.0), Value::Null, num(1.0), num(2.0)],
    );
    op(&mut a, "play", vec![num(10.0), num(1.0), num(1.0)]);
    let open = level(&a.backend_mut().render(400))[0];
    assert!(
        open > 0.4,
        "bus without a filter set passes the highs: {open}"
    );

    op(
        &mut a,
        "fx",
        vec![num(1.0), "lowpass".into(), num(300.0), num(0.0)],
    );
    a.backend_mut().render(800);
    let muffled = level(&a.backend_mut().render(800))[0];
    assert!(muffled < 0.05, "highs removed: {muffled}");

    op(
        &mut a,
        "fx",
        vec![num(1.0), "lowpass".into(), num(22000.0), num(0.0)],
    );
    a.backend_mut().render(800);
    let back = level(&a.backend_mut().render(800))[0];
    assert!(back > 0.4, "open again: {back}");
}

// ACO-FX-02
#[test]
fn a_high_pass_removes_the_lows() {
    let mut a = audio();
    a.load_frames(1, RATE, tone(3.0));
    op(
        &mut a,
        "bus",
        vec![num(1.0), Value::Null, num(1.0), num(2.0)],
    );
    op(&mut a, "play", vec![num(10.0), num(1.0), num(1.0)]);
    op(
        &mut a,
        "fx",
        vec![num(1.0), "highpass".into(), num(1500.0), num(0.0)],
    );
    a.backend_mut().render(1600);
    let thin = level(&a.backend_mut().render(800))[0];
    assert!(thin < 0.05, "a steady level is all low: {thin}");
}

// ACO-FX-03
#[test]
fn reverb_and_echo_leave_a_tail_after_the_sound_ends() {
    let tail = |property: &str| {
        let mut a = audio();
        a.load_frames(1, RATE, tone(0.1));
        op(
            &mut a,
            "bus",
            vec![num(1.0), Value::Null, num(1.0), num(2.0)],
        );
        op(
            &mut a,
            "fx",
            vec![num(1.0), property.into(), num(1.0), num(0.0)],
        );
        op(&mut a, "play", vec![num(10.0), num(1.0), num(1.0)]);
        a.backend_mut().render((RATE as f32 * 0.15) as usize);
        level(&a.backend_mut().render((RATE as f32 * 0.4) as usize))[0]
    };
    // The reverb's size changes nothing while its wet level is still 0.
    let dry = tail("reverbSize");
    assert!(dry < 1e-4, "no tail without them: {dry}");
    assert!(tail("reverb") > 1e-3, "reverb rings on");
    assert!(tail("echo") > 1e-3, "echo repeats");
}

// ACO-FX-04
#[test]
fn emitters_have_a_low_pass_and_effects_report_errors() {
    let mut a = audio();
    op(
        &mut a,
        "emitter",
        vec![
            num(5.0),
            arr(&[0.0, 0.0, -1.0]),
            arr(&[1.0, 50.0]),
            Value::Null,
            num(1.0),
        ],
    );
    op(
        &mut a,
        "fx",
        vec![num(5.0), "lowpass".into(), num(500.0), num(0.0)],
    );
    // Only the full chain has a reverb: asking an emitter that lacks it is ignored, not fatal.
    op(
        &mut a,
        "fx",
        vec![num(5.0), "reverb".into(), num(0.5), num(0.0)],
    );
    assert!(
        a.apply("fx", &[num(5.0), "wobble".into(), num(1.0)])
            .is_err()
    );
    // A plain bus made without effects, and a track that does not exist.
    op(&mut a, "bus", vec![num(2.0), Value::Null, num(1.0)]);
    assert!(
        a.apply("fx", &[num(2.0), "lowpass".into(), num(500.0)])
            .is_err()
    );
    assert!(
        a.apply("fx", &[num(77.0), "lowpass".into(), num(500.0)])
            .is_err()
    );
}

// ACO-FX-05
#[test]
fn the_master_mix_has_effects_as_track_zero() {
    let mut a = audio();
    a.load_frames(1, RATE, buzz(3.0));
    op(&mut a, "play", vec![num(10.0), num(1.0), Value::Null]);
    assert!(level(&a.backend_mut().render(400))[0] > 0.4);
    op(
        &mut a,
        "fx",
        vec![num(0.0), "lowpass".into(), num(300.0), num(0.0)],
    );
    a.backend_mut().render(800);
    assert!(
        level(&a.backend_mut().render(800))[0] < 0.05,
        "everything is dulled"
    );
}

// ACO-LIVE-01
#[test]
fn a_live_feed_plays_through_a_bus_with_effects_and_stops() {
    let mut a = audio();
    op(
        &mut a,
        "bus",
        vec![num(1.0), Value::Null, num(1.0), num(2.0)],
    );
    let feed = platypus_audio::LiveFeed::new(RATE);
    a.play_live(20, feed.clone(), Some(1), 1.0).unwrap();
    // Nothing yet: silence, not a crash.
    assert_eq!(level(&a.backend_mut().render(200)), [0.0, 0.0]);
    // A steady voice arrives in blocks while the mixer renders.
    let mut heard = 0.0;
    for _ in 0..10 {
        feed.push(&[0.5; 200]);
        heard = level(&a.backend_mut().render(200))[0];
    }
    assert!(heard > 0.3, "the live input is audible: {heard}");
    assert!(feed.level() > 0.4);
    // The bus's high-pass takes a steady level away, as it would a voice's lows.
    op(
        &mut a,
        "fx",
        vec![num(1.0), "highpass".into(), num(1500.0), num(0.0)],
    );
    let mut thin = 1.0;
    for _ in 0..10 {
        feed.push(&[0.5; 200]);
        thin = level(&a.backend_mut().render(200))[0];
    }
    assert!(thin < 0.1, "effects colour the live voice: {thin}");
    // Its volume is a property of the instance, and stopping ends it.
    op(
        &mut a,
        "fx",
        vec![num(1.0), "highpass".into(), num(0.0), num(0.0)],
    );
    op(
        &mut a,
        "set",
        vec![num(20.0), "volume".into(), num(0.0), num(0.0)],
    );
    feed.push(&[0.5; 200]);
    a.backend_mut().render(200);
    feed.push(&[0.5; 200]);
    assert!(level(&a.backend_mut().render(200))[0] < 0.01);
    op(&mut a, "stop", vec![num(20.0)]);
    assert_eq!(a.poll(), vec![20]);
    // A missing bus is an error, not a hang.
    assert!(a.play_live(21, feed, Some(99), 1.0).is_err());
}

/// The loudest sample of either channel.
fn peak(frames: &[[f32; 2]]) -> f32 {
    frames
        .iter()
        .fold(0.0f32, |m, f| m.max(f[0].abs()).max(f[1].abs()))
}

fn reduction(a: &Audio<OfflineBackend>, track: u32) -> f32 {
    a.meters()
        .reduction
        .iter()
        .find(|(t, _)| *t == track)
        .map_or(0.0, |r| r.1)
}

// M11-DYN-01
#[test]
fn a_limiter_holds_a_bus_under_its_ceiling_and_lets_go_when_removed() {
    let mut a = audio();
    a.load_frames(1, RATE, tone(4.0));
    // Played at 1.5 times: 0.75 (under full scale, where the output clips) into a bus with
    // the full chain (the playback's volume, not the bus's: a track's volume comes after its
    // effects).
    op(
        &mut a,
        "bus",
        vec![num(5.0), Value::Null, num(1.0), num(2.0)],
    );
    op(
        &mut a,
        "play",
        vec![num(1.0), num(1.0), num(5.0), arr(&[1.5, 1.0, 0.0, 1.0])],
    );
    a.backend_mut().render(400);
    let loud = peak(&a.backend_mut().render(400));
    assert!(loud > 0.74, "unlimited: {loud}");
    assert_eq!(reduction(&a, 5), 0.0);

    // A ceiling of -6 dB (0.501): not one sample gets past it, from the first block on.
    op(&mut a, "limiter", vec![num(5.0), num(-6.0), num(0.05)]);
    let limited = a.backend_mut().render(800);
    assert!(peak(&limited) <= 0.502, "limited: {}", peak(&limited));
    assert!(peak(&limited) > 0.49, "held at the ceiling, not below it");
    let down = reduction(&a, 5);
    assert!((down + 3.5).abs() < 0.2, "3.5 dB down: {down}");

    // Off again: back to full level.
    op(&mut a, "limiter", vec![num(5.0), Value::Null]);
    a.backend_mut().render(400);
    assert!(peak(&a.backend_mut().render(400)) > 0.74);
    assert_eq!(reduction(&a, 5), 0.0);

    // The master has the chain too; a bus without effects has none.
    op(&mut a, "limiter", vec![num(0.0), num(-1.0)]);
    op(&mut a, "bus", vec![num(6.0), Value::Null, num(1.0)]);
    assert!(a.apply("limiter", &[num(6.0), num(-1.0)]).is_err());
    assert!(a.apply("limiter", &[num(9.0), num(-1.0)]).is_err());
}

// M11-DYN-02
#[test]
fn a_compressor_turns_what_is_over_its_threshold_down_by_its_ratio() {
    let mut a = audio();
    a.load_frames(1, RATE, tone(4.0));
    op(
        &mut a,
        "bus",
        vec![num(5.0), Value::Null, num(1.0), num(2.0)],
    );
    op(
        &mut a,
        "play",
        vec![num(1.0), num(1.0), num(5.0), arr(&[1.0, 1.0, 0.0, 1.0])],
    );
    // 0.5 is -6 dB: 12 dB over a -18 dB threshold, 4:1 leaves 3 dB over, so -15 dB (0.178).
    op(
        &mut a,
        "compressor",
        vec![num(5.0), arr(&[-18.0, 4.0, 0.005, 0.1, 0.0])],
    );
    a.backend_mut().render(800);
    let [l, _] = level(&a.backend_mut().render(400));
    assert!((l - 0.178).abs() < 0.01, "compressed: {l}");
    assert!(
        (reduction(&a, 5) + 9.0).abs() < 0.3,
        "9 dB: {}",
        reduction(&a, 5)
    );
    // Makeup gain lifts it back by 6 dB.
    op(
        &mut a,
        "compressor",
        vec![num(5.0), arr(&[-18.0, 4.0, 0.005, 0.1, 6.0])],
    );
    a.backend_mut().render(400);
    let [l, _] = level(&a.backend_mut().render(400));
    assert!((l - 0.355).abs() < 0.015, "made up: {l}");
    // A ratio of 1 is off.
    op(
        &mut a,
        "compressor",
        vec![num(5.0), arr(&[-18.0, 1.0, 0.005, 0.1, 0.0])],
    );
    a.backend_mut().render(400);
    let [l, _] = level(&a.backend_mut().render(400));
    assert!((l - 0.5).abs() < 1e-3, "off: {l}");
}

fn beats(a: &Audio<OfflineBackend>, music: u32) -> f64 {
    a.meters()
        .music
        .iter()
        .find(|(m, _)| *m == music)
        .map_or(-1.0, |b| b.1)
}

fn stem(name: &str, sound: f64, volume: f64) -> Value {
    Value::Array(vec![name.into(), num(sound), num(volume)])
}

// M11-MUS-01
#[test]
fn a_new_section_starts_on_the_next_bar_and_stems_fade_by_name() {
    let mut a = audio();
    // Two looping "stems": 0.5 and 0.25 of DC, so the mix says which section is playing.
    a.load_frames(1, RATE, tone(0.8));
    a.load_frames(
        2,
        RATE,
        tone(0.8).into_iter().map(|_| [0.25, 0.25]).collect(),
    );
    // 600 beats a minute: a beat is 0.1 s, a bar of four 0.4 s.
    op(
        &mut a,
        "musicCreate",
        vec![num(1.0), num(600.0), num(4.0), Value::Null],
    );
    assert_eq!(beats(&a, 1), -1.0, "not counting before it plays");
    op(
        &mut a,
        "musicPlay",
        vec![
            num(1.0),
            "calm".into(),
            Value::Array(vec![stem("pad", 1.0, 1.0)]),
            num(2.0),
            num(0.0),
        ],
    );
    a.backend_mut().render(400); // 0.05 s
    let [l, _] = level(&a.backend_mut().render(400)); // to 0.1 s
    assert!(
        (l - 0.5).abs() < 1e-3,
        "the first section starts at once: {l}"
    );

    // Asked for at 0.1 s (beat 1), the second section waits for the bar (0.4 s).
    op(
        &mut a,
        "musicPlay",
        vec![
            num(1.0),
            "fight".into(),
            Value::Array(vec![stem("pad", 2.0, 1.0), stem("drums", 1.0, 0.0)]),
            num(2.0),
            num(0.0),
        ],
    );
    a.backend_mut().render(800); // to 0.2 s
    let [l, _] = level(&a.backend_mut().render(1200)); // to 0.35 s
    assert!((l - 0.5).abs() < 1e-3, "still the first section: {l}");
    a.backend_mut().render(800); // to 0.45 s
    let [l, _] = level(&a.backend_mut().render(400)); // to 0.5 s
    assert!(
        (l - 0.25).abs() < 1e-3,
        "the second section from the bar: {l}"
    );
    // The clock's time is published as a block starts: a one-frame block brings it up to date.
    a.backend_mut().render(1);
    let b = beats(&a, 1);
    assert!((b - 5.0).abs() < 0.1, "five beats in: {b}");

    // Stems by name: drums in, pad out.
    op(
        &mut a,
        "musicStem",
        vec![num(1.0), "drums".into(), num(1.0), num(0.0)],
    );
    op(
        &mut a,
        "musicStem",
        vec![num(1.0), "pad".into(), num(0.0), num(0.0)],
    );
    a.backend_mut().render(400);
    let [l, _] = level(&a.backend_mut().render(400));
    assert!((l - 0.5).abs() < 1e-3, "drums only: {l}");

    // Stopping now silences it; the clock keeps counting.
    op(&mut a, "musicStop", vec![num(1.0), num(0.0), num(0.0)]);
    a.backend_mut().render(400);
    assert!(level(&a.backend_mut().render(400))[0] < 1e-3);
    assert!(beats(&a, 1) > 6.0);
    // Stems never show up as ended playbacks.
    assert!(a.poll().is_empty());
    op(&mut a, "musicRemove", vec![num(1.0)]);
    assert_eq!(beats(&a, 1), -1.0);
}

// M11-MUS-03
#[test]
fn a_stinger_waits_for_the_bar_plays_once_and_stops() {
    let mut a = audio();
    // A silent stem keeps the clock; the stinger is 0.2 s of 0.5.
    a.load_frames(1, RATE, vec![[0.0, 0.0]; (0.8 * RATE as f32) as usize]);
    a.load_frames(2, RATE, tone(0.2));
    op(
        &mut a,
        "musicCreate",
        vec![num(1.0), num(600.0), num(4.0), Value::Null],
    );
    op(
        &mut a,
        "musicPlay",
        vec![
            num(1.0),
            "quiet".into(),
            Value::Array(vec![stem("bed", 1.0, 1.0)]),
            num(0.0),
            num(0.0),
        ],
    );
    a.backend_mut().render(800); // to 0.1 s
    // Asked at beat 1: it waits for the bar at 0.4 s.
    op(
        &mut a,
        "musicStinger",
        vec![num(1.0), num(2.0), num(2.0), num(1.0)],
    );
    a.backend_mut().render(800); // to 0.2 s
    let [l, _] = level(&a.backend_mut().render(1200)); // to 0.35 s
    assert!(l < 1e-3, "not before the bar: {l}");
    a.backend_mut().render(600); // to 0.425 s
    let [l, _] = level(&a.backend_mut().render(800)); // to 0.525 s
    assert!((l - 0.5).abs() < 1e-3, "from the bar: {l}");
    a.backend_mut().render(1600); // to 0.725 s
    let [l, _] = level(&a.backend_mut().render(400));
    assert!(l < 1e-3, "once, not looped: {l}");
    assert!(a.poll().is_empty(), "not a playback");
}

// M11-MUS-04
#[test]
fn a_stem_looping_over_whole_bars_leaves_out_the_files_tail() {
    let mut a = audio();
    // A bar of 0.4 s (600 bpm, 4 beats) then 0.1 s of "padding" at a quarter.
    let mut frames = vec![[0.5, 0.5]; (0.4 * RATE as f32) as usize];
    frames.extend(vec![[0.25, 0.25]; (0.1 * RATE as f32) as usize]);
    a.load_frames(1, RATE, frames);
    op(
        &mut a,
        "musicCreate",
        vec![num(1.0), num(600.0), num(4.0), Value::Null],
    );
    let bars_stem = Value::Array(vec!["bed".into(), num(1.0), num(1.0), num(1.0)]);
    op(
        &mut a,
        "musicPlay",
        vec![
            num(1.0),
            "only".into(),
            Value::Array(vec![bars_stem]),
            num(0.0),
            num(0.0),
        ],
    );
    a.backend_mut().render(3600); // to 0.45 s
    let [l, _] = level(&a.backend_mut().render(400)); // 0.45 to 0.5 s
    assert!(
        (l - 0.5).abs() < 1e-3,
        "back at the start after one bar: {l}"
    );
    // The same file looping whole plays its tail first.
    op(
        &mut a,
        "musicCreate",
        vec![num(2.0), num(600.0), num(4.0), Value::Null],
    );
    op(
        &mut a,
        "musicPlay",
        vec![
            num(2.0),
            "only".into(),
            Value::Array(vec![stem("bed", 1.0, 1.0)]),
            num(0.0),
            num(0.0),
        ],
    );
    op(&mut a, "musicStop", vec![num(1.0), num(0.0)]);
    a.backend_mut().render(3600);
    let [l, _] = level(&a.backend_mut().render(400));
    assert!((l - 0.25).abs() < 1e-3, "the tail, then the loop: {l}");
}

// M11-MUS-05
#[test]
fn paused_music_holds_its_clock_and_stems_and_resumes_in_step() {
    let mut a = audio();
    a.load_frames(1, RATE, tone(0.4));
    op(
        &mut a,
        "musicCreate",
        vec![num(1.0), num(600.0), num(4.0), Value::Null],
    );
    op(
        &mut a,
        "musicPlay",
        vec![
            num(1.0),
            "only".into(),
            Value::Array(vec![stem("bed", 1.0, 1.0)]),
            num(0.0),
            num(0.0),
        ],
    );
    a.backend_mut().render(1600); // 0.2 s: two beats in
    op(&mut a, "musicPause", vec![num(1.0), num(1.0)]);
    a.backend_mut().render(400);
    let held = a.music_beats()[0].1;
    let [l, _] = level(&a.backend_mut().render(1600));
    assert!(l < 1e-3, "silent while paused: {l}");
    let still = a.music_beats()[0].1;
    assert!(
        (still - held).abs() < 1e-9,
        "the clock waits: {held} then {still}"
    );
    op(&mut a, "musicPause", vec![num(1.0), num(0.0)]);
    a.backend_mut().render(400);
    let [l, _] = level(&a.backend_mut().render(400));
    assert!((l - 0.5).abs() < 1e-3, "playing again: {l}");
    assert!(a.music_beats()[0].1 > still, "and counting");
}

/// 0.1 s at 0.1 then 0.1 s at 0.9, through a bus with the full chain and a -6 dB limiter looking
/// `lookahead` seconds ahead: the mix, and the frame where the loud part arrives.
fn limited_step(lookahead: f64) -> (Vec<[f32; 2]>, usize) {
    let mut a = audio();
    let mut frames = vec![[0.1, 0.1]; (0.1 * RATE as f32) as usize];
    frames.extend(vec![[0.9, 0.9]; (0.1 * RATE as f32) as usize]);
    a.load_frames(1, RATE, frames);
    op(
        &mut a,
        "bus",
        vec![num(5.0), Value::Null, num(1.0), num(2.0)],
    );
    op(
        &mut a,
        "limiter",
        vec![num(5.0), num(-6.0), num(0.05), num(lookahead)],
    );
    op(
        &mut a,
        "play",
        vec![num(1.0), num(1.0), num(5.0), arr(&[1.0, 1.0, 0.0, 0.0])],
    );
    let out = a.backend_mut().render(2400);
    let step = out.iter().position(|f| f[0] > 0.3).expect("the loud part");
    (out, step)
}

// M11-DYN-03
#[test]
fn a_lookahead_limiter_turns_down_before_a_peak_and_never_past_its_ceiling() {
    let (plain, at) = limited_step(0.0);
    assert!(
        (plain[at - 1][0] - 0.1).abs() < 1e-4,
        "without lookahead the quiet part is untouched up to the peak"
    );
    // 5 ms is 40 frames at 8 kHz.
    let (ahead, step) = limited_step(0.005);
    assert_eq!(step, at + 40, "the track is the lookahead late");
    assert!(
        peak(&ahead) <= 0.502,
        "never past the ceiling: {}",
        peak(&ahead)
    );
    assert!(ahead[step][0] > 0.49, "at the ceiling, not under it");
    let before = ahead[step - 1][0];
    assert!(
        before < 0.07,
        "already turned down when the peak arrives: {before}"
    );
    let earlier = ahead[step - 20][0];
    assert!(
        earlier < 0.1 && earlier > before,
        "sloping down ahead of it: {earlier}"
    );
    assert!(
        (ahead[step - 45][0] - 0.1).abs() < 1e-4,
        "untouched before the lookahead"
    );
}

// M11-DYN-04
#[test]
fn a_bus_ducks_under_another_while_it_is_loud_and_comes_back() {
    let mut a = audio();
    a.load_frames(1, RATE, tone(4.0));
    a.load_frames(2, RATE, tone(0.5));
    for bus in [5.0, 6.0] {
        op(
            &mut a,
            "bus",
            vec![num(bus), Value::Null, num(1.0), num(2.0)],
        );
    }
    // Music on 5 dips 12 dB while the "dialogue" on 6 is over -30 dB.
    op(
        &mut a,
        "duck",
        vec![
            num(5.0),
            num(6.0),
            num(12.0),
            num(-30.0),
            num(0.01),
            num(0.05),
        ],
    );
    op(
        &mut a,
        "play",
        vec![num(1.0), num(1.0), num(5.0), arr(&[1.0, 1.0, 0.0, 0.0])],
    );
    a.backend_mut().render(800);
    let [l, _] = level(&a.backend_mut().render(400));
    assert!((l - 0.5).abs() < 1e-3, "no dialogue, no dip: {l}");
    op(
        &mut a,
        "play",
        vec![num(2.0), num(2.0), num(6.0), arr(&[1.0, 1.0, 0.0, 0.0])],
    );
    a.backend_mut().render(800);
    let [l, _] = level(&a.backend_mut().render(400));
    // 0.5 dialogue plus 0.5 music 12 dB down (0.126).
    assert!((l - 0.626).abs() < 0.01, "the music dips under it: {l}");
    assert!(
        reduction(&a, 5) < -11.0,
        "its meter shows the dip: {}",
        reduction(&a, 5)
    );
    // The dialogue ends (0.5 s long, 0.35 s from here): the music comes back over the release
    // (0.05 s), all of it 0.5 s later.
    a.backend_mut().render(6800);
    let [l, _] = level(&a.backend_mut().render(400));
    assert!((l - 0.5).abs() < 1e-3, "back up: {l}");
    // A source without the full chain is refused.
    op(&mut a, "bus", vec![num(7.0), Value::Null, num(1.0)]);
    assert!(a.apply("duck", &[num(5.0), num(7.0)]).is_err());
    op(&mut a, "duck", vec![num(5.0), Value::Null]);
}

// M11-MUS-06
#[test]
fn a_transition_segment_plays_between_two_sections_on_the_clock() {
    let mut a = audio();
    a.load_frames(1, RATE, tone(0.8));
    a.load_frames(2, RATE, vec![[0.25, 0.25]; (0.8 * RATE as f32) as usize]);
    // A one-bar fill (0.4 s at 600 bpm, four beats) at 0.75.
    a.load_frames(3, RATE, vec![[0.75, 0.75]; (0.4 * RATE as f32) as usize]);
    op(
        &mut a,
        "musicCreate",
        vec![num(1.0), num(600.0), num(4.0), Value::Null],
    );
    op(
        &mut a,
        "musicPlay",
        vec![
            num(1.0),
            "calm".into(),
            Value::Array(vec![stem("pad", 1.0, 1.0)]),
            num(2.0),
            num(0.0),
        ],
    );
    a.backend_mut().render(800); // to 0.1 s
    op(
        &mut a,
        "musicPlay",
        vec![
            num(1.0),
            "fight".into(),
            Value::Array(vec![stem("pad", 2.0, 1.0)]),
            num(2.0),
            num(0.0),
            num(3.0),
            num(1.0),
        ],
    );
    a.backend_mut().render(2000); // to 0.35 s
    let [l, _] = level(&a.backend_mut().render(200)); // to 0.375 s
    assert!((l - 0.5).abs() < 1e-3, "the calm section to the bar: {l}");
    a.backend_mut().render(400); // to 0.425 s
    let [l, _] = level(&a.backend_mut().render(2400)); // to 0.725 s
    assert!((l - 0.75).abs() < 1e-3, "the fill alone for its bar: {l}");
    a.backend_mut().render(800); // to 0.825 s
    let [l, _] = level(&a.backend_mut().render(400)); // to 0.875 s
    assert!((l - 0.25).abs() < 1e-3, "then the new section: {l}");
}

// M11-MUS-07
#[test]
fn a_tempo_change_lands_on_the_bar_and_the_beats_count_at_the_new_speed() {
    let mut a = audio();
    a.load_frames(1, RATE, tone(2.0));
    op(
        &mut a,
        "musicCreate",
        vec![num(1.0), num(300.0), num(4.0), Value::Null],
    );
    op(
        &mut a,
        "musicPlay",
        vec![
            num(1.0),
            "only".into(),
            Value::Array(vec![stem("bed", 1.0, 1.0)]),
            num(0.0),
            num(0.0),
        ],
    );
    a.backend_mut().render(1600); // to 0.2 s: beat 1
    // The clock's time is published as a block starts: bring it up to date.
    a.backend_mut().render(1);
    // Twice as fast from the bar at 0.8 s (beat 4).
    op(&mut a, "musicTempo", vec![num(1.0), num(600.0), num(2.0)]);
    a.backend_mut().render(4000); // to 0.7 s
    a.backend_mut().render(1);
    let b = beats(&a, 1);
    assert!((b - 3.5).abs() < 0.1, "the old tempo until the bar: {b}");
    a.backend_mut().render(3999); // to 1.2 s: half a beat, then 0.4 s at 0.1 s a beat
    a.backend_mut().render(1);
    let b = beats(&a, 1);
    assert!((b - 8.0).abs() < 0.15, "four more beats in 0.4 s: {b}");
}

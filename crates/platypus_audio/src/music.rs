// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Music (`M11-MUS-*`): a player with a clock that ticks once a beat, playing one section at a
//! time. A section is a set of stems (pads, bass, drums, ...) that loop together; a stem's
//! volume can rise and fall while it plays (drums in when a fight starts). A new section starts
//! on the next beat or bar, all its stems at the same tick, and the section before fades out
//! from that tick, so changes land in time with the music.

use std::cell::Cell;
use std::time::{Duration, Instant};

use kira::backend::Backend;
use kira::clock::{ClockHandle, ClockSpeed, ClockTime};
use kira::sound::PlaybackState;
use kira::{StartTime, Tween};

use crate::{Audio, Instance, ScriptId, Sound, Track, gain_to_db, stop, stream_data};

pub(crate) struct Music {
    clock: ClockHandle,
    beats_per_bar: u64,
    /// Seconds a beat lasts (a stem looping `bars` loops over that many bars of them).
    beat_seconds: f64,
    /// Paused by `musicPause` while its clock was ticking (resuming starts it again).
    paused: bool,
    /// The bus it plays on (the master if none).
    track: Option<ScriptId>,
    stems: Vec<(String, Instance)>,
    /// Stingers playing (or waiting for their beat): kept until they finish.
    stingers: Vec<Instance>,
    /// The beat as last published and when it was first seen, for [`estimate`].
    seen: Cell<(f64, Option<Instant>)>,
}

/// The longest a published beat is carried forward, seconds: a few audio blocks.
const MAX_CARRY: f64 = 0.05;

/// Kira publishes a clock's time as each audio block starts, so between blocks it stands still
/// (~10 ms on a device): the beat `published` seen `since` seconds ago is carried forward by the
/// time since at `beat_seconds` a beat, at most [`MAX_CARRY`].
pub fn estimate(published: f64, since: f64, beat_seconds: f64) -> f64 {
    if beat_seconds <= 0.0 {
        return published;
    }
    published + since.clamp(0.0, MAX_CARRY) / beat_seconds
}

/// When a change asked for `at` (0 now, 1 the next beat, 2 the next bar) lands.
fn boundary(clock: &ClockHandle, at: u8, beats_per_bar: u64) -> StartTime {
    if at == 0 || !clock.ticking() {
        return StartTime::Immediate;
    }
    let now = clock.time();
    let ticks = if at == 1 {
        now.ticks + 1
    } else {
        (now.ticks / beats_per_bar + 1) * beats_per_bar
    };
    StartTime::ClockTime(ClockTime {
        clock: now.clock,
        ticks,
        fraction: 0.0,
    })
}

fn fade_from(start: StartTime, seconds: f64) -> Tween {
    Tween {
        start_time: start,
        duration: Duration::from_secs_f64(seconds.max(0.0)),
        ..Default::default()
    }
}

impl<B: Backend> Audio<B>
where
    B::Error: std::fmt::Debug,
{
    /// `musicCreate id bpm beatsPerBar bus|null`
    pub(crate) fn music_create(
        &mut self,
        id: ScriptId,
        bpm: f64,
        beats_per_bar: u64,
        track: Option<ScriptId>,
    ) -> Result<(), String> {
        let bpm = bpm.clamp(1.0, 1000.0);
        let clock = self
            .manager
            .add_clock(ClockSpeed::TicksPerMinute(bpm))
            .map_err(|e| e.to_string())?;
        if let Some(old) = self.music.insert(
            id,
            Music {
                clock,
                beats_per_bar: beats_per_bar.max(1),
                beat_seconds: 60.0 / bpm,
                paused: false,
                track,
                stems: Vec::new(),
                stingers: Vec::new(),
                seen: Cell::new((f64::NAN, None)),
            },
        ) {
            for (_, s) in old.stems {
                stop(s, Tween::default());
            }
        }
        Ok(())
    }

    /// `musicPlay id section [[name, sound, volume, bars], ..] at fade [via bars]`: the stems
    /// start together at the boundary, fading in over `fade`; the playing ones fade out from it. A
    /// stem with `bars` loops over its first that many bars (cutting a file's padding or tail, so
    /// it stays on the clock); 0 loops the whole file. With `via` (a sound and how many bars it
    /// lasts) that transition segment plays once from the boundary and the stems start after it.
    pub(crate) fn music_play(
        &mut self,
        id: ScriptId,
        stems: &[(String, ScriptId, f32, f64)],
        at: u8,
        fade: f64,
        via: Option<(ScriptId, f64)>,
    ) -> Result<(), String> {
        let music = self
            .music
            .get_mut(&id)
            .ok_or_else(|| format!("no music {id}"))?;
        let start = if music.clock.ticking() {
            boundary(&music.clock, at, music.beats_per_bar)
        } else {
            // The first section starts the clock, its stems on tick 0 (not at once: the clock
            // can start a block after a sound would, and every later section lands on its ticks).
            music.clock.start();
            StartTime::ClockTime(ClockTime {
                clock: music.clock.id(),
                ticks: 0,
                fraction: 0.0,
            })
        };
        let track = music.track;
        let bar_seconds = music.beat_seconds * music.beats_per_bar as f64;
        for (_, s) in std::mem::take(&mut music.stems) {
            stop(s, fade_from(start, fade));
        }
        // A transition segment: once from the boundary, the section on the tick it ends.
        let start = match via {
            Some((segment, bars)) => {
                let segment_start = start;
                let first = match start {
                    StartTime::ClockTime(t) => t.ticks,
                    // Now: the segment starts at once, the section on the beat after its bars.
                    _ => music.clock.time().ticks + 1,
                };
                let ticks = first + (bars.max(0.0) * music.beats_per_bar as f64).round() as u64;
                let section = StartTime::ClockTime(ClockTime {
                    clock: music.clock.id(),
                    ticks,
                    fraction: 0.0,
                });
                let s = self.start_stem(segment, track, 1.0, segment_start, 0.0, None)?;
                if let Some(m) = self.music.get_mut(&id) {
                    m.stingers.push(s);
                }
                section
            }
            None => start,
        };
        let mut started = Vec::new();
        for (name, sound, volume, bars) in stems {
            let end = (bars * bar_seconds).max(0.0);
            match self.start_stem(*sound, track, *volume, start, fade, Some(end)) {
                Ok(i) => started.push((name.clone(), i)),
                Err(e) => tracing::warn!("music {id}: stem `{name}`: {e}"),
            }
        }
        if let Some(m) = self.music.get_mut(&id) {
            m.stems = started;
        }
        Ok(())
    }

    /// Plays `sound` on `track` from `start`: once for a stinger (`loop_end` none), looping for a
    /// stem, over its first `loop_end` seconds (0: all of it).
    fn start_stem(
        &mut self,
        sound: ScriptId,
        track: Option<ScriptId>,
        volume: f32,
        start: StartTime,
        fade: f64,
        loop_end: Option<f64>,
    ) -> Result<Instance, String> {
        let region = |end: f64| -> kira::sound::Region {
            if end > 0.0 {
                (0.0..end).into()
            } else {
                (..).into()
            }
        };
        let sound = self
            .sounds
            .get(&sound)
            .ok_or_else(|| format!("no sound {sound} (still loading?)"))?;
        let track = match track {
            Some(t) => Some(
                self.tracks
                    .get_mut(&t)
                    .ok_or_else(|| format!("no bus {t}"))?,
            ),
            None => None,
        };
        let fade_in = (fade > 0.0).then(|| fade_from(StartTime::Immediate, fade));
        let volume = gain_to_db(volume);
        Ok(match sound {
            Sound::Static(data) => {
                let mut data = data.volume(volume).start_time(start).fade_in_tween(fade_in);
                if let Some(end) = loop_end {
                    data = data.loop_region(region(end));
                }
                Instance::Static(
                    match track {
                        Some(Track::Bus(t)) => t.play(data),
                        Some(Track::Emitter(t)) => t.play(data),
                        None => self.manager.play(data),
                    }
                    .map_err(|e| e.to_string())?,
                )
            }
            Sound::Stream(src) => {
                let mut data = stream_data(src)
                    .map_err(|e| e.to_string())?
                    .volume(volume)
                    .start_time(start)
                    .fade_in_tween(fade_in);
                if let Some(end) = loop_end {
                    data = data.loop_region(region(end));
                }
                Instance::Stream(
                    match track {
                        Some(Track::Bus(t)) => t.play(data),
                        Some(Track::Emitter(t)) => t.play(data),
                        None => self.manager.play(data),
                    }
                    .map_err(|e| e.to_string())?,
                )
            }
        })
    }

    /// `musicStem id name volume fade`: a stem of the playing section.
    pub(crate) fn music_stem(
        &mut self,
        id: ScriptId,
        name: &str,
        volume: f32,
        fade: f64,
    ) -> Result<(), String> {
        let music = self
            .music
            .get_mut(&id)
            .ok_or_else(|| format!("no music {id}"))?;
        let t = fade_from(StartTime::Immediate, fade);
        for (_, stem) in music.stems.iter_mut().filter(|(n, _)| n == name) {
            match stem {
                Instance::Static(h) => h.set_volume(gain_to_db(volume), t),
                Instance::Stream(h) => h.set_volume(gain_to_db(volume), t),
                Instance::Live(_) => {}
            }
        }
        Ok(())
    }

    /// `musicStop id at fade`: the section fades out from the boundary; the clock keeps
    /// counting, so the next section still lands on the beat.
    pub(crate) fn music_stop(&mut self, id: ScriptId, at: u8, fade: f64) -> Result<(), String> {
        let music = self
            .music
            .get_mut(&id)
            .ok_or_else(|| format!("no music {id}"))?;
        let start = boundary(&music.clock, at, music.beats_per_bar);
        for (_, s) in std::mem::take(&mut music.stems) {
            stop(s, fade_from(start, fade));
        }
        Ok(())
    }

    /// `musicPause id paused`: holds the clock and everything the music plays (stems, stingers
    /// waiting or sounding) where they are, or lets them all go on together, still in step.
    pub(crate) fn music_pause(&mut self, id: ScriptId, paused: bool) -> Result<(), String> {
        let music = self
            .music
            .get_mut(&id)
            .ok_or_else(|| format!("no music {id}"))?;
        let t = Tween::default();
        let sounds = music
            .stems
            .iter_mut()
            .map(|(_, s)| s)
            .chain(music.stingers.iter_mut());
        if paused {
            if music.clock.ticking() {
                music.clock.pause();
                music.paused = true;
            }
            for s in sounds {
                match s {
                    Instance::Static(h) => h.pause(t),
                    Instance::Stream(h) => h.pause(t),
                    Instance::Live(_) => {}
                }
            }
        } else {
            for s in sounds {
                match s {
                    Instance::Static(h) => h.resume(t),
                    Instance::Stream(h) => h.resume(t),
                    Instance::Live(_) => {}
                }
            }
            if std::mem::take(&mut music.paused) {
                music.clock.start();
            }
        }
        Ok(())
    }

    /// `musicStinger id sound at volume`: a one-shot (a hit, a fanfare) on the music's bus, on
    /// the next beat (1), bar (2) or now (0); the clock starts if it hasn't (on its first beat).
    pub(crate) fn music_stinger(
        &mut self,
        id: ScriptId,
        sound: ScriptId,
        at: u8,
        volume: f32,
    ) -> Result<(), String> {
        let music = self
            .music
            .get_mut(&id)
            .ok_or_else(|| format!("no music {id}"))?;
        // The ones that finished go.
        music.stingers.retain(|s| match s {
            Instance::Static(h) => h.state() != PlaybackState::Stopped,
            Instance::Stream(h) => h.state() != PlaybackState::Stopped,
            Instance::Live(_) => false,
        });
        let start = if music.clock.ticking() {
            boundary(&music.clock, at, music.beats_per_bar)
        } else {
            music.clock.start();
            StartTime::ClockTime(ClockTime {
                clock: music.clock.id(),
                ticks: 0,
                fraction: 0.0,
            })
        };
        let track = music.track;
        let stinger = self.start_stem(sound, track, volume, start, 0.0, None)?;
        if let Some(m) = self.music.get_mut(&id) {
            m.stingers.push(stinger);
        }
        Ok(())
    }

    /// `musicTempo id bpm at`: the clock runs at `bpm` from the boundary on; stems started
    /// after it loop over bars of the new tempo.
    pub(crate) fn music_tempo(&mut self, id: ScriptId, bpm: f64, at: u8) -> Result<(), String> {
        let music = self
            .music
            .get_mut(&id)
            .ok_or_else(|| format!("no music {id}"))?;
        let bpm = bpm.clamp(1.0, 1000.0);
        // A clock's own speed can't wait for its own time, so the change waits for as long as
        // the boundary is away at the old tempo.
        let realtime = self.realtime;
        let start = match boundary(&music.clock, at, music.beats_per_bar) {
            StartTime::ClockTime(t) => {
                let beats = (t.ticks as f64 - music.beat(realtime, Instant::now())).max(0.0);
                StartTime::Delayed(Duration::from_secs_f64(beats * music.beat_seconds))
            }
            other => other,
        };
        music.clock.set_speed(
            ClockSpeed::TicksPerMinute(bpm),
            Tween {
                start_time: start,
                duration: Duration::ZERO,
                ..Default::default()
            },
        );
        music.beat_seconds = 60.0 / bpm;
        Ok(())
    }

    pub(crate) fn music_remove(&mut self, id: ScriptId) {
        if let Some(m) = self.music.remove(&id) {
            for (_, s) in m.stems {
                stop(s, Tween::default());
            }
        }
    }

    /// Beats since each player's first section started (whole beats plus the fraction); a
    /// paused player keeps reporting the beat it holds. On a device the published beat is carried
    /// forward by the time since it was published ([`estimate`]); offline mixes render on demand,
    /// so theirs is exact.
    pub fn music_beats(&self) -> Vec<(ScriptId, f64)> {
        let now = Instant::now();
        self.music
            .iter()
            .filter(|(_, m)| m.clock.ticking() || m.paused)
            .map(|(&id, m)| (id, m.beat(self.realtime, now)))
            .collect()
    }
}

impl Music {
    /// The beat now: as published, carried forward on a device ([`estimate`]).
    fn beat(&self, realtime: bool, now: Instant) -> f64 {
        let t = self.clock.time();
        let beat = t.ticks as f64 + t.fraction;
        if !realtime || !self.clock.ticking() {
            return beat;
        }
        let (last, at) = self.seen.get();
        let at = match at {
            Some(at) if last == beat => at,
            _ => {
                self.seen.set((beat, Some(now)));
                now
            }
        };
        estimate(
            beat,
            now.duration_since(at).as_secs_f64(),
            self.beat_seconds,
        )
    }
}

#[cfg(test)]
mod tests {
    // M11-MUS-08
    #[test]
    fn a_published_beat_is_carried_forward_by_the_time_since_up_to_a_few_blocks() {
        // 120 bpm: half a second a beat.
        let e = super::estimate(4.0, 0.01, 0.5);
        assert!((e - 4.02).abs() < 1e-9, "10 ms on: {e}");
        assert_eq!(super::estimate(4.0, 0.0, 0.5), 4.0, "just published");
        assert!(
            (super::estimate(4.0, 2.0, 0.5) - 4.1).abs() < 1e-9,
            "a stalled clock (paused audio thread) isn't run on"
        );
        assert_eq!(super::estimate(4.0, -1.0, 0.5), 4.0);
    }
}

// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Music (`M11-MUS-*`): a player with a clock that ticks once a beat, playing one section at a
//! time. A section is a set of stems (pads, bass, drums, ...) that loop together; a stem's
//! volume can rise and fall while it plays (drums in when a fight starts). A new section starts
//! on the next beat or bar, all its stems at the same tick, and the section before fades out
//! from that tick, so changes land in time with the music.

use std::time::Duration;

use kira::backend::Backend;
use kira::clock::{ClockHandle, ClockSpeed, ClockTime};
use kira::sound::PlaybackState;
use kira::{StartTime, Tween};

use crate::{Audio, Instance, ScriptId, Sound, Track, gain_to_db, stop, stream_data};

pub(crate) struct Music {
    clock: ClockHandle,
    beats_per_bar: u64,
    /// The bus it plays on (the master if none).
    track: Option<ScriptId>,
    stems: Vec<(String, Instance)>,
    /// Stingers playing (or waiting for their beat): kept until they finish.
    stingers: Vec<Instance>,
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
        let clock = self
            .manager
            .add_clock(ClockSpeed::TicksPerMinute(bpm.clamp(1.0, 1000.0)))
            .map_err(|e| e.to_string())?;
        if let Some(old) = self.music.insert(
            id,
            Music {
                clock,
                beats_per_bar: beats_per_bar.max(1),
                track,
                stems: Vec::new(),
                stingers: Vec::new(),
            },
        ) {
            for (_, s) in old.stems {
                stop(s, Tween::default());
            }
        }
        Ok(())
    }

    /// `musicPlay id section [[name, sound, volume], ..] at fade`: the stems start together at
    /// the boundary, fading in over `fade`; the playing ones fade out from it.
    pub(crate) fn music_play(
        &mut self,
        id: ScriptId,
        stems: &[(String, ScriptId, f32)],
        at: u8,
        fade: f64,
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
        for (_, s) in std::mem::take(&mut music.stems) {
            stop(s, fade_from(start, fade));
        }
        let mut started = Vec::new();
        for (name, sound, volume) in stems {
            match self.start_stem(*sound, track, *volume, start, fade, true) {
                Ok(i) => started.push((name.clone(), i)),
                Err(e) => tracing::warn!("music {id}: stem `{name}`: {e}"),
            }
        }
        if let Some(m) = self.music.get_mut(&id) {
            m.stems = started;
        }
        Ok(())
    }

    /// Plays `sound` on `track` from `start` (looping for a stem, once for a stinger).
    fn start_stem(
        &mut self,
        sound: ScriptId,
        track: Option<ScriptId>,
        volume: f32,
        start: StartTime,
        fade: f64,
        looped: bool,
    ) -> Result<Instance, String> {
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
                if looped {
                    data = data.loop_region(..);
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
                if looped {
                    data = data.loop_region(..);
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
        let stinger = self.start_stem(sound, track, volume, start, 0.0, false)?;
        if let Some(m) = self.music.get_mut(&id) {
            m.stingers.push(stinger);
        }
        Ok(())
    }

    pub(crate) fn music_remove(&mut self, id: ScriptId) {
        if let Some(m) = self.music.remove(&id) {
            for (_, s) in m.stems {
                stop(s, Tween::default());
            }
        }
    }

    /// Beats since each player's first section started (whole beats plus the fraction).
    pub fn music_beats(&self) -> Vec<(ScriptId, f64)> {
        self.music
            .iter()
            .filter(|(_, m)| m.clock.ticking())
            .map(|(&id, m)| {
                let t = m.clock.time();
                (id, t.ticks as f64 + t.fraction)
            })
            .collect()
    }
}

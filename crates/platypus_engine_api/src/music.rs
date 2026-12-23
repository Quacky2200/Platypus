// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Music` (`M11-MUS-*`): adaptive music. A player keeps time (`bpm`, `beatsPerBar`) and plays one
//! section at a time; a section is a set of stems (pads, bass, drums, ...) that loop together.
//! `play(section)` switches on the next bar (or beat, or now), every stem of the new section
//! starting on the same tick and the old one fading out from it; `setStemVolume` raises and lowers
//! a layer while it plays (and the level carries into later sections with a stem of that name).
//! The mixer keeps the clock (`platypus_audio::music`); the host reports its beat each frame
//! (`set_beats`), and `onBeat` / `onBar` hear each new one.

use std::cell::RefCell;
use std::collections::HashMap;

use ts_api::callback::{Callback, Listeners, emit};
use ts_api::{Handle, ts_api};

use crate::audio::{AudioCommand, BusRef, SoundRef, load_sound, push_command};

/// A music player (1-based: 0 is "none").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MusicRef(pub u32);

impl Handle for MusicRef {
    fn to_raw(self) -> u64 {
        u64::from(self.0)
    }
    fn from_raw(raw: u64) -> Self {
        MusicRef(raw as u32)
    }
}

struct Stem {
    name: String,
    sound: SoundRef,
    volume: f64,
    /// The bars it loops over (0: the whole file).
    bars: f64,
}

#[derive(Default)]
struct Player {
    bpm: f64,
    beats_per_bar: u32,
    sections: HashMap<String, Vec<Stem>>,
    /// Stem levels set by `setStemVolume`, by name.
    levels: HashMap<String, f64>,
    /// The section asked for last ("" when stopped).
    section: String,
    /// Beats since the first section started; negative before.
    beat: f64,
    paused: bool,
    removed: bool,
    /// Transition segments by (from, to) section ("*": any): the sound and the bars it lasts.
    transitions: HashMap<(String, String), (SoundRef, f64)>,
    on_beat: Listeners<(f64,)>,
    on_bar: Listeners<(f64,)>,
}

#[derive(Default)]
struct State {
    players: Vec<Player>,
    /// Stems by path, loaded once (streamed).
    sounds: HashMap<String, SoundRef>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn with<R: Default>(m: MusicRef, f: impl FnOnce(&mut Player) -> R) -> R {
    st(|s| {
        s.players
            .get_mut((m.0 as usize).wrapping_sub(1))
            .filter(|p| !p.removed)
            .map(f)
            .unwrap_or_default()
    })
}

/// Pauses or resumes a live player (a removed one is left alone).
fn set_paused(m: MusicRef, paused: bool) {
    let live = with(m, |p| {
        p.paused = paused;
        true
    });
    if live {
        push_command(AudioCommand::MusicPause { music: m.0, paused });
    }
}

/// `"now"` 0, `"beat"` 1, `"bar"` 2; left out (""), `default`.
fn at_code(at: &str, default: u8) -> u8 {
    match at {
        "now" => 0,
        "beat" => 1,
        "bar" => 2,
        _ => default,
    }
}

/// The host reports each player's beat (beats since its first section started); `onBeat` hears
/// every whole beat passed and `onBar` every bar.
pub fn set_beats(beats: &[(u32, f64)]) {
    let mut calls: Vec<(Vec<Callback<(f64,)>>, f64)> = Vec::new();
    st(|s| {
        for &(id, beat) in beats {
            let Some(p) = s.players.get_mut((id as usize).wrapping_sub(1)) else {
                continue;
            };
            let (was, now) = (p.beat.floor(), beat.floor());
            p.beat = beat;
            if now > was && !p.removed {
                let per_bar = f64::from(p.beats_per_bar.max(1));
                // One call per new beat, so a long frame still counts every one (at most a bar's
                // worth: a stall doesn't flood the game).
                let first = (was + 1.0).max(now - per_bar + 1.0).max(0.0);
                let mut b = first;
                while b <= now {
                    calls.push((p.on_beat.snapshot(), b));
                    if b % per_bar == 0.0 {
                        calls.push((p.on_bar.snapshot(), b / per_bar));
                    }
                    b += 1.0;
                }
            }
        }
    });
    for (cbs, n) in calls {
        emit(&cbs, (n,));
    }
}

/// The sound of a stem or segment file, loaded once (streamed).
fn stem_sound(src: &str) -> SoundRef {
    if let Some(s) = st(|s| s.sounds.get(src).copied()) {
        return s;
    }
    let sound = load_sound(src, Some(true));
    st(|s| s.sounds.insert(src.to_owned(), sound));
    sound
}

/// Forgets every player (a test, or a reload).
pub fn reset() {
    STATE.with(|s| *s.borrow_mut() = State::default());
}

/// Adaptive music: `const music = Music.create(120)`, `music.addStem("explore", "pads",
/// "assets/music/explore-pads.ogg")`, `music.play("explore")`. See docs/physics-and-audio.md,
/// "Music".
#[ts_api(namespace = "Music", handles(Music = MusicRef, Bus = BusRef))]
pub mod music_api {
    use super::*;

    impl MusicRef {
        /// A player keeping time at `bpm` beats a minute, `beatsPerBar` to a bar, playing on
        /// `bus` (the master if none). Nothing plays until `play`.
        #[optional(beats_per_bar = 4, bus)]
        pub fn create(bpm: f64, beats_per_bar: f64, bus: BusRef) -> MusicRef {
            let beats_per_bar = beats_per_bar.max(1.0) as u32;
            let id = st(|s| {
                s.players.push(Player {
                    bpm,
                    beats_per_bar,
                    beat: -1.0,
                    ..Player::default()
                });
                s.players.len() as u32
            });
            push_command(AudioCommand::MusicCreate {
                music: id,
                bpm,
                beats_per_bar,
                bus: (bus.0 != 0).then_some(bus.0),
            });
            MusicRef(id)
        }

        /// Adds a stem to `section`: a looping file (streamed) at `volume`. Stems of a section
        /// should be the same length, so they stay together as they loop. `bars` loops it over
        /// exactly that many bars of the music's tempo, leaving out whatever the file has past
        /// them (an MP3's padding, a reverb tail), so it stays on the beat loop after loop; 0
        /// (the default) loops the whole file.
        #[optional(volume = 1, bars = 0)]
        pub fn add_stem(self, section: &str, name: &str, src: &str, volume: f64, bars: f64) {
            let sound = super::stem_sound(src);
            with(self, |p| {
                p.sections
                    .entry(section.to_owned())
                    .or_default()
                    .push(Stem {
                        name: name.to_owned(),
                        sound,
                        volume,
                        bars: bars.max(0.0),
                    })
            });
        }

        /// Switches to `section` `at` the next `"bar"` (the default), `"beat"`, or `"now"`; the
        /// section before fades out over `fade` seconds from then, the new one fades in. The
        /// first section starts the clock at once.
        #[optional(at, fade = 0)]
        pub fn play(self, section: &str, at: &str, fade: f64) {
            let stems = with(self, |p| {
                let stems = p.sections.get(section).map(|stems| {
                    stems
                        .iter()
                        .map(|s| {
                            let volume = p.levels.get(&s.name).copied().unwrap_or(s.volume);
                            (s.name.clone(), s.sound, volume, s.bars)
                        })
                        .collect::<Vec<_>>()
                });
                // A transition segment from the playing section (or any) to this one.
                let via = stems.as_ref().and(
                    [p.section.as_str(), "*"]
                        .iter()
                        .find_map(|from| {
                            p.transitions.get(&((*from).to_owned(), section.to_owned()))
                        })
                        .copied()
                        .filter(|_| !p.section.is_empty() && p.section != section),
                );
                if stems.is_some() {
                    p.section = section.to_owned();
                }
                stems.map(|s| (s, via))
            });
            match stems {
                Some((stems, via)) => push_command(AudioCommand::MusicPlay {
                    music: self.0,
                    section: section.to_owned(),
                    stems,
                    at: at_code(at, 2),
                    fade,
                    via,
                }),
                None => {
                    crate::log::log_api::warning(&format!("Music.play: no section `{section}`"))
                }
            }
        }

        /// A transition segment: switching from section `from` (`"*"`: any) to `to`, the file
        /// at `src` (a fill, a riser) plays once from the boundary, lasting `bars` bars, and
        /// `to` starts when it ends.
        #[optional(bars = 1)]
        pub fn add_transition(self, from: &str, to: &str, src: &str, bars: f64) {
            let sound = super::stem_sound(src);
            with(self, |p| {
                p.transitions
                    .insert((from.to_owned(), to.to_owned()), (sound, bars.max(0.0)))
            });
        }

        /// Changes the tempo to `bpm` `at` the next `"bar"` (the default), `"beat"` or `"now"`:
        /// the beats and bars count on at the new speed, and stems started after it loop over
        /// bars of it (play a section recorded at that tempo with it).
        #[optional(at)]
        pub fn set_tempo(self, bpm: f64, at: &str) {
            let bpm = bpm.clamp(1.0, 1000.0);
            let live = with(self, |p| {
                p.bpm = bpm;
                true
            });
            if live {
                push_command(AudioCommand::MusicTempo {
                    music: self.0,
                    bpm,
                    at: at_code(at, 2),
                });
            }
        }

        /// A stem's level (by name) over `fade` seconds, now and in later sections with a stem
        /// of that name: drums in when a fight starts.
        #[optional(fade = 0.5)]
        pub fn set_stem_volume(self, name: &str, volume: f64, fade: f64) {
            let known = with(self, |p| {
                p.levels.insert(name.to_owned(), volume);
                true
            });
            if known {
                push_command(AudioCommand::MusicStem {
                    music: self.0,
                    stem: name.to_owned(),
                    volume,
                    fade,
                });
            }
        }

        /// A stem's level as last set (`setStemVolume`, else its `addStem` volume in the
        /// playing section; 0 when the section has no such stem).
        pub fn stem_volume(self, name: &str) -> f64 {
            with(self, |p| {
                p.levels.get(name).copied().unwrap_or_else(|| {
                    p.sections
                        .get(&p.section)
                        .and_then(|stems| stems.iter().find(|s| s.name == name))
                        .map_or(0.0, |s| s.volume)
                })
            })
        }

        /// Fades the music out over `fade` seconds from `at` (`"now"`, `"beat"`, `"bar"`).
        /// The clock keeps counting, so the next `play` still lands on the beat.
        #[optional(fade = 1, at)]
        pub fn stop(self, fade: f64, at: &str) {
            if with(self, |p| {
                p.section.clear();
                true
            }) {
                push_command(AudioCommand::MusicStop {
                    music: self.0,
                    at: at_code(at, 0),
                    fade,
                });
            }
        }

        /// Holds the music where it is (a pause menu): its clock, stems and stingers all wait,
        /// and `resume` lets them go on together, still on the beat.
        pub fn pause(self) {
            set_paused(self, true);
        }

        /// Goes on after `pause`.
        pub fn resume(self) {
            set_paused(self, false);
        }

        /// Whether it is paused (`pause`).
        #[property]
        pub fn paused(self) -> bool {
            with(self, |p| p.paused)
        }

        /// Plays a one-shot over the music (a hit, a fanfare, a "level up") on its bus, landing
        /// on the next `"beat"` (the default), `"bar"` or `"now"`, so it stays in time.
        #[optional(at, volume = 1)]
        pub fn stinger(self, src: &str, at: &str, volume: f64) {
            if !with(self, |_| true) {
                return;
            }
            let sound = crate::audio::cached_sound(src);
            push_command(AudioCommand::MusicStinger {
                music: self.0,
                sound,
                at: at_code(at, 1),
                volume,
            });
        }

        /// Stops at once and forgets the player.
        pub fn remove(self) {
            if with(self, |p| {
                p.removed = true;
                true
            }) {
                push_command(AudioCommand::MusicRemove(self.0));
            }
        }

        /// The section playing (or switched to, waiting for its bar); "" when stopped.
        #[property]
        pub fn section(self) -> String {
            with(self, |p| p.section.clone())
        }

        #[property]
        pub fn playing(self) -> bool {
            with(self, |p| !p.section.is_empty())
        }

        /// Beats since the first section started, with the fraction (-1 before).
        #[property]
        pub fn beat(self) -> f64 {
            with(self, |p| p.beat)
        }

        /// Whole bars since the first section started.
        #[property]
        pub fn bar(self) -> f64 {
            with(self, |p| {
                (p.beat.max(0.0) / f64::from(p.beats_per_bar.max(1))).floor()
            })
        }

        /// The beat within the bar, 0 to `beatsPerBar - 1`.
        #[property]
        pub fn beat_in_bar(self) -> f64 {
            with(self, |p| {
                p.beat.max(0.0).floor() % f64::from(p.beats_per_bar.max(1))
            })
        }

        #[property]
        pub fn bpm(self) -> f64 {
            with(self, |p| p.bpm)
        }

        #[property]
        pub fn beats_per_bar(self) -> f64 {
            with(self, |p| f64::from(p.beats_per_bar))
        }

        /// Calls `f(beat)` on every beat; a token for `offBeat`.
        pub fn on_beat(self, f: Callback<(f64,)>) -> u32 {
            with(self, |p| p.on_beat.add(f))
        }

        pub fn off_beat(self, token: u32) -> bool {
            with(self, |p| p.on_beat.remove(token))
        }

        /// Calls `f(bar)` as each bar starts; a token for `offBar`.
        pub fn on_bar(self, f: Callback<(f64,)>) -> u32 {
            with(self, |p| p.on_bar.add(f))
        }

        pub fn off_bar(self, token: u32) -> bool {
            with(self, |p| p.on_bar.remove(token))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::take_commands;
    use std::rc::Rc;

    // M11-MUS-02
    #[test]
    fn sections_play_with_their_stems_levels_carry_over_and_beats_are_heard() {
        crate::audio::reset();
        let music = MusicRef::create(120.0, 4.0, BusRef(0));
        music.add_stem("explore", "pads", "music/pads.ogg", 1.0, 0.0);
        music.add_stem("explore", "drums", "music/drums.ogg", 0.0, 4.0);
        music.add_stem("fight", "drums", "music/drums.ogg", 0.5, 0.0);
        music.play("explore", "", 0.0);
        let cmds = take_commands();
        assert!(matches!(
            cmds[0],
            AudioCommand::MusicCreate {
                music: 1,
                bpm: 120.0,
                beats_per_bar: 4,
                bus: None
            }
        ));
        let loads = cmds
            .iter()
            .filter(|c| matches!(c, AudioCommand::Load { stream: true, .. }))
            .count();
        assert_eq!(loads, 2, "each file loads once, streamed");
        let Some(AudioCommand::MusicPlay { stems, at, .. }) = cmds.last() else {
            panic!("a play: {cmds:?}");
        };
        assert_eq!(*at, 2, "on the bar unless asked otherwise");
        assert_eq!(stems.len(), 2);
        assert_eq!((stems[1].0.as_str(), stems[1].2), ("drums", 0.0));
        assert_eq!(
            (stems[0].3, stems[1].3),
            (0.0, 4.0),
            "the bars each loops over"
        );
        assert_eq!(music.section(), "explore");

        // Drums up while exploring: the fight's drums start at that level, not their own.
        music.set_stem_volume("drums", 0.8, 0.5);
        music.play("fight", "beat", 1.0);
        let cmds = take_commands();
        assert!(
            matches!(&cmds[0], AudioCommand::MusicStem { stem, volume, .. } if stem == "drums" && *volume == 0.8)
        );
        let Some(AudioCommand::MusicPlay {
            stems, at, fade, ..
        }) = cmds.last()
        else {
            panic!("a play: {cmds:?}");
        };
        assert_eq!((*at, *fade), (1, 1.0));
        assert_eq!(stems[0].2, 0.8);
        assert_eq!(music.stem_volume("drums"), 0.8);
        // An unknown section changes nothing.
        music.play("boss", "", 0.0);
        assert!(take_commands().is_empty());
        assert_eq!(music.section(), "fight");

        // Beats: every whole one is heard, bars on their first beat.
        let heard = Rc::new(RefCell::new(Vec::new()));
        let (b, bars) = (heard.clone(), heard.clone());
        music.on_beat(Callback::from_fn(move |(n,): (f64,)| {
            b.borrow_mut().push(n)
        }));
        music.on_bar(Callback::from_fn(move |(n,): (f64,)| {
            bars.borrow_mut().push(-1.0 - n)
        }));
        set_beats(&[(1, 0.2)]);
        set_beats(&[(1, 2.5)]);
        set_beats(&[(1, 4.1)]);
        assert_eq!(*heard.borrow(), [0.0, -1.0, 1.0, 2.0, 3.0, 4.0, -2.0]);
        assert_eq!((music.bar(), music.beat_in_bar()), (1.0, 0.0));

        // A stinger lands on the beat unless asked otherwise.
        take_commands();
        music.stinger("music/hit.wav", "", 0.8);
        assert!(matches!(
            take_commands().last(),
            Some(AudioCommand::MusicStinger { at: 1, volume, .. }) if (*volume - 0.8).abs() < 1e-9
        ));
        // Pausing holds it all, resuming lets it go.
        music.pause();
        assert!(music.paused());
        music.resume();
        assert!(!music.paused());
        assert!(matches!(
            take_commands()[..],
            [
                AudioCommand::MusicPause { paused: true, .. },
                AudioCommand::MusicPause { paused: false, .. }
            ]
        ));
        music.stop(1.0, "");
        assert!(matches!(
            take_commands()[..],
            [AudioCommand::MusicStop { at: 0, .. }]
        ));
        assert!(!music.playing());
        music.remove();
        assert_eq!(music.bpm(), 0.0, "forgotten");
        crate::audio::reset();
    }

    fn via_of(cmds: &[AudioCommand]) -> Option<Option<(SoundRef, f64)>> {
        match cmds.last() {
            Some(AudioCommand::MusicPlay { via, .. }) => Some(*via),
            _ => None,
        }
    }

    // M11-MUS-09
    #[test]
    fn a_transition_plays_between_its_sections_and_tempo_changes_reach_the_mixer() {
        crate::audio::reset();
        let music = MusicRef::create(100.0, 4.0, BusRef(0));
        for s in ["calm", "fight", "boss"] {
            music.add_stem(s, "bed", &format!("music/{s}.ogg"), 1.0, 0.0);
        }
        music.add_transition("calm", "fight", "music/riser.ogg", 2.0);
        music.add_transition("*", "boss", "music/gong.ogg", 1.0);
        music.play("calm", "", 0.0);
        assert_eq!(
            via_of(&take_commands()),
            Some(None),
            "the first section: no transition"
        );
        music.play("fight", "", 0.0);
        let via = via_of(&take_commands()).flatten();
        assert_eq!(
            via.map(|v| v.1),
            Some(2.0),
            "calm to fight through the riser"
        );
        music.play("calm", "", 0.0);
        assert_eq!(
            via_of(&take_commands()),
            Some(None),
            "none back the other way"
        );
        music.play("boss", "", 0.0);
        let via = via_of(&take_commands()).flatten();
        assert_eq!(
            via.map(|v| v.1),
            Some(1.0),
            "any section to the boss: the gong"
        );
        assert_ne!(via.map(|v| v.0), None);
        music.play("boss", "", 0.0);
        assert_eq!(via_of(&take_commands()), Some(None), "not into itself");

        music.set_tempo(140.0, "beat");
        assert!(matches!(
            take_commands().last(),
            Some(AudioCommand::MusicTempo {
                bpm: 140.0,
                at: 1,
                ..
            })
        ));
        assert_eq!(music.bpm(), 140.0);
        crate::audio::reset();
    }
}

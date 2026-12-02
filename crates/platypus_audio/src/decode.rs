// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Sounds decoded off the game thread (`M11-ASY-10`): a clip's file is read and decoded on the
//! worker pool while frames go on. Scripts play a clip as soon as they load it, so the ops that
//! need a clip still decoding (its `play`, then anything done to that playback) wait in order and
//! run when it arrives; a clip that fails ends its waiting playbacks instead (scripts hear
//! `ended`). Screenshot and bench runs decode in turn (the host loads those the old way).

use std::collections::HashMap;
use std::io::Cursor;

use kira::sound::static_sound::StaticSoundData;
use platypus_core::Value;
use platypus_jobs::Background;

use crate::ScriptId;

/// Reads a clip's bytes on the pool (a game file, a pack entry, a `data:` URL).
pub type ReadBytes = Box<dyn FnOnce() -> Result<Vec<u8>, String> + Send>;

type Decoded = (ScriptId, u64, Result<StaticSoundData, String>);

/// An op held back until its clip arrives.
type Held = (String, Vec<Value>);

#[derive(Default)]
pub(crate) struct Decodes {
    tasks: Background<Decoded>,
    /// The latest decode per clip: an older one's result is dropped (loaded again, unloaded).
    latest: HashMap<ScriptId, u64>,
    serial: u64,
    /// Ops waiting per clip, in the order they came.
    held: HashMap<ScriptId, Vec<Held>>,
    /// Playbacks started on a clip still decoding: playback -> clip.
    playbacks: HashMap<ScriptId, ScriptId>,
    /// Playbacks whose clip failed or was unloaded: reported as ended.
    ended: Vec<ScriptId>,
}

/// A clip that arrived, for the host: its id and whether it decoded.
pub type Loaded = (ScriptId, Result<(), String>);

impl Decodes {
    /// Starts decoding clip `id` from what `read` gives.
    pub fn start(&mut self, id: ScriptId, read: ReadBytes) {
        self.serial += 1;
        let serial = self.serial;
        self.latest.insert(id, serial);
        self.tasks.spawn(move || {
            let sound = read().and_then(|bytes| {
                StaticSoundData::from_cursor(Cursor::new(bytes)).map_err(|e| e.to_string())
            });
            (id, serial, sound)
        });
    }

    pub fn decoding(&self, id: ScriptId) -> bool {
        self.latest.contains_key(&id)
    }

    /// Holds `name args` back when it needs a clip still decoding (`ready`: whether a clip is
    /// already there to play, as a reloaded one is); true when it was held.
    pub fn hold(&mut self, name: &str, args: &[Value], ready: impl Fn(ScriptId) -> bool) -> bool {
        let id = |i: usize| args.get(i).and_then(Value::as_f64).map(|v| v as ScriptId);
        let clip = match name {
            // A stinger names its clip in the same place a play does.
            "play" | "musicStinger" => id(1).filter(|&c| self.decoding(c) && !ready(c)),
            "set" | "pause" | "resume" | "stop" | "seek" => {
                id(0).and_then(|p| self.playbacks.get(&p).copied())
            }
            "unload" => {
                if let Some(c) = id(0) {
                    self.cancel(c);
                }
                None
            }
            _ => None,
        };
        let Some(clip) = clip else {
            return false;
        };
        if name == "play"
            && let Some(p) = id(0)
        {
            self.playbacks.insert(p, clip);
        }
        self.held
            .entry(clip)
            .or_default()
            .push((name.to_owned(), args.to_vec()));
        true
    }

    /// Forgets clip `id`'s decode; its waiting playbacks end.
    fn cancel(&mut self, id: ScriptId) {
        self.latest.remove(&id);
        self.drop_held(id);
    }

    fn drop_held(&mut self, clip: ScriptId) {
        self.held.remove(&clip);
        let gone: Vec<ScriptId> = self
            .playbacks
            .iter()
            .filter(|&(_, &c)| c == clip)
            .map(|(&p, _)| p)
            .collect();
        for p in gone {
            self.playbacks.remove(&p);
            self.ended.push(p);
        }
    }

    /// Clips that finished decoding (all of them with `wait`), each with the ops held for it;
    /// a failed clip's playbacks are queued as ended and its ops dropped.
    pub fn finished(
        &mut self,
        wait: bool,
    ) -> Vec<(ScriptId, Result<StaticSoundData, String>, Vec<Held>)> {
        let done = if wait {
            self.tasks.wait_all()
        } else {
            self.tasks.take_finished()
        };
        let mut out = Vec::new();
        for (_, result) in done {
            let (id, serial, sound) = match result {
                Ok(d) => d,
                Err(e) => {
                    tracing::warn!(target: "audio", "a sound decode failed: {e}");
                    continue;
                }
            };
            if self.latest.get(&id) != Some(&serial) {
                continue;
            }
            self.latest.remove(&id);
            if sound.is_err() {
                self.drop_held(id);
                out.push((id, sound, Vec::new()));
                continue;
            }
            let held = self.held.remove(&id).unwrap_or_default();
            self.playbacks.retain(|_, c| *c != id);
            out.push((id, sound, held));
        }
        out
    }

    /// Playbacks ended because their clip never came.
    pub fn take_ended(&mut self) -> Vec<ScriptId> {
        std::mem::take(&mut self.ended)
    }

    /// Clips still decoding.
    pub fn pending(&self) -> usize {
        self.latest.len()
    }
}

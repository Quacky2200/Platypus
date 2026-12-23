// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Leaderboards and Steam Cloud for the `Steam` namespace (`M11-STM-*`). A leaderboard call is a
//! request the backend answers later (Steam does it over the network): the script gets a promise,
//! the backend a request id, and [`settle`] resolves the promise when [`crate::steam::pump`] finds
//! the answer. Cloud files are plain calls: Steam keeps a local copy and syncs it itself.

use serde_json::json;
use std::cell::RefCell;
use std::collections::HashMap;
use ts_api::Callback;

/// Which entries a leaderboard download asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreRange {
    /// Ranks `start` to `end`, from 1.
    Global,
    /// `start` to `end` places around the player (`-4` to `5`: four above, five below).
    AroundUser,
    /// The player's friends (and the player), `start` and `end` ignored.
    Friends,
}

impl ScoreRange {
    /// `"aroundUser"`, `"friends"`, anything else global.
    pub fn parse(text: &str) -> ScoreRange {
        match text {
            "aroundUser" => ScoreRange::AroundUser,
            "friends" => ScoreRange::Friends,
            _ => ScoreRange::Global,
        }
    }
}

/// One leaderboard entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScoreEntry {
    pub rank: u32,
    pub score: i32,
    pub user: u64,
    pub name: String,
    /// The whole numbers sent with the score (a lap's splits, the car used): at most 64.
    pub details: Vec<i32>,
    /// The file attached to the entry (a replay, a ghost; Steam's UGC handle, 0: none).
    pub file: u64,
}

/// The most details a leaderboard entry holds (Steam's `k_cLeaderboardDetailsMax`).
pub const MAX_DETAILS: usize = 64;

/// What a Workshop item is given when published or updated (empty fields are left as they are).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemUpdate {
    pub title: String,
    pub description: String,
    /// The folder whose files are the item's content.
    pub folder: String,
    /// A picture file shown for it.
    pub preview: String,
    /// `public`, `friends`, `private` or `unlisted`; "" leaves it.
    pub visibility: String,
    /// What changed, for the item's change notes.
    pub note: String,
}

impl ItemUpdate {
    /// Steam's `ERemoteStoragePublishedFileVisibility`, or none to leave it.
    pub fn visibility_code(&self) -> Option<i32> {
        match self.visibility.as_str() {
            "public" => Some(0),
            "friends" => Some(1),
            "private" => Some(2),
            "unlisted" => Some(3),
            _ => None,
        }
    }
}

/// What a leaderboard request came back with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// An upload: whether the board changed (a worse score kept the old one), the player's rank
    /// now and before (0: none).
    Uploaded {
        changed: bool,
        rank: u32,
        previous_rank: u32,
    },
    Scores(Vec<ScoreEntry>),
    /// A Workshop item published or updated: its id, and whether the player must still accept
    /// the Workshop's legal agreement before others see it.
    Published {
        item: u64,
        needs_agreement: bool,
    },
    /// A request that only succeeds or fails (a subscription, an attached file).
    Done,
    /// A downloaded file's bytes (resolved as its text).
    Data(Vec<u8>),
}

impl Answer {
    /// What a script's promise resolves with: JSON (Steam ids as strings), or a file's text.
    pub fn to_json(&self) -> String {
        match self {
            Answer::Uploaded {
                changed,
                rank,
                previous_rank,
            } => json!({ "changed": changed, "rank": rank, "previousRank": previous_rank }),
            Answer::Scores(entries) => json!(
                entries
                    .iter()
                    .map(|e| json!({
                        "rank": e.rank,
                        "score": e.score,
                        "userId": e.user.to_string(),
                        "name": e.name,
                        "details": e.details,
                        "file": if e.file == 0 { String::new() } else { e.file.to_string() },
                    }))
                    .collect::<Vec<_>>()
            ),
            Answer::Published {
                item,
                needs_agreement,
            } => json!({ "id": item.to_string(), "needsAgreement": needs_agreement }),
            Answer::Done => json!({}),
            Answer::Data(bytes) => return String::from_utf8_lossy(bytes).into_owned(),
        }
        .to_string()
    }
}

type Settle = (Callback<(String,)>, Callback<(String,)>);

thread_local! {
    static WAITING: RefCell<HashMap<u64, Settle>> = RefCell::new(HashMap::new());
}

/// Keeps a promise for request `id`; without one (no Steam, or a call it refused) it rejects now.
pub(crate) fn wait(id: Option<u64>, resolve: Callback<(String,)>, reject: Callback<(String,)>) {
    match id {
        Some(id) => WAITING.with(|w| {
            w.borrow_mut().insert(id, (resolve, reject));
        }),
        None => reject.call(("Steam is not available".to_string(),)),
    }
}

/// Resolves (or rejects) the promises of finished requests. Runs outside the backend's borrow:
/// a promise's code may call Steam again.
pub(crate) fn settle(answers: Vec<(u64, Result<Answer, String>)>) {
    for (id, answer) in answers {
        let Some((resolve, reject)) = WAITING.with(|w| w.borrow_mut().remove(&id)) else {
            continue;
        };
        match answer {
            Ok(a) => resolve.call((a.to_json(),)),
            Err(e) => reject.call((e,)),
        }
    }
}

/// Forgets waiting requests (Steam removed, a test).
pub(crate) fn forget() {
    WAITING.with(|w| w.borrow_mut().clear());
}

/// A Steam Workshop item the player is subscribed to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkshopItem {
    pub id: u64,
    /// Where Steam put its files (empty while it isn't installed).
    pub folder: String,
    /// Bytes on disk.
    pub size: u64,
    /// When it was last updated (Unix seconds).
    pub updated: u32,
    /// Steam's state flags: 1 subscribed, 4 installed, 8 needs an update, 16 downloading.
    pub state: u32,
}

/// The JSON of `Steam.workshopItems()`.
pub(crate) fn workshop_json(items: &[WorkshopItem]) -> String {
    json!(
        items
            .iter()
            .map(|i| json!({
                "id": i.id.to_string(),
                "folder": i.folder,
                "size": i.size,
                "updated": i.updated,
                "installed": i.state & 4 != 0 && !i.folder.is_empty(),
                "needsUpdate": i.state & 8 != 0,
                "downloading": i.state & 16 != 0,
            }))
            .collect::<Vec<_>>()
    )
    .to_string()
}

/// The JSON of `Steam.cloudFiles()`.
pub(crate) fn files_json(files: &[(String, u64)]) -> String {
    json!(
        files
            .iter()
            .map(|(name, size)| json!({ "name": name, "size": size }))
            .collect::<Vec<_>>()
    )
    .to_string()
}

/// Ranks `scores` (user, score) as a leaderboard sorts them: highest first, or lowest first when
/// `ascending`; ties by who is first in the list. For [`crate::steam::MemoryBackend`].
pub(crate) fn ranked(scores: &[(u64, i32)], ascending: bool) -> Vec<(u32, u64, i32)> {
    let mut sorted = scores.to_vec();
    sorted.sort_by(|a, b| {
        if ascending {
            a.1.cmp(&b.1)
        } else {
            b.1.cmp(&a.1)
        }
    });
    sorted
        .into_iter()
        .enumerate()
        .map(|(i, (user, score))| (i as u32 + 1, user, score))
        .collect()
}

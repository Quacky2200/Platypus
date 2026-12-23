// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Leaderboards and Steam Cloud over the Steam library (`M11-STM-*`). Their functions are looked
//! up when first used, so a library without them only turns these off.
//!
//! A leaderboard is found (or made) by name once, then scores go up and entries come down by its
//! handle: each is an asynchronous call whose result arrives through [`Scores::finished`], and a
//! script's request may take two calls (find, then upload). Cloud files are plain calls on
//! `ISteamRemoteStorage`: Steam keeps them on disk and syncs them itself.

use std::collections::HashMap;
use std::ffi::{CString, c_char, c_int};

use platypus_engine_api::steam::{Answer, ItemUpdate, MAX_DETAILS, ScoreEntry, ScoreRange};

use crate::api::{Api, Ptr, u32_at, u64_at};

/// `LeaderboardFindResult_t`, `LeaderboardScoresDownloaded_t`, `LeaderboardScoreUploaded_t`.
pub(crate) const LEADERBOARD_FOUND: i32 = 1104;
pub(crate) const SCORES_DOWNLOADED: i32 = 1105;
pub(crate) const SCORE_UPLOADED: i32 = 1106;

type FindFn = unsafe extern "C" fn(Ptr, *const c_char, c_int, c_int) -> u64;
type UploadFn = unsafe extern "C" fn(Ptr, u64, c_int, i32, *const i32, c_int) -> u64;
type DownloadFn = unsafe extern "C" fn(Ptr, u64, c_int, c_int, c_int) -> u64;
type EntryFn = unsafe extern "C" fn(Ptr, u64, c_int, *mut u8, *mut i32, c_int) -> bool;
type AttachFn = unsafe extern "C" fn(Ptr, u64, u64) -> u64;
type ShareFn = unsafe extern "C" fn(Ptr, *const c_char) -> u64;
type UgcDownloadFn = unsafe extern "C" fn(Ptr, u64, u32) -> u64;
type UgcReadFn = unsafe extern "C" fn(Ptr, u64, *mut u8, i32, u32, c_int) -> i32;

/// `LeaderboardUGCSet_t`, `RemoteStorageFileShareResult_t`, `RemoteStorageDownloadUGCResult_t`.
pub(crate) const UGC_SET: i32 = 1111;
pub(crate) const FILE_SHARED: i32 = 1307;
pub(crate) const UGC_DOWNLOADED: i32 = 1317;
/// `CreateItemResult_t`, `SubmitItemUpdateResult_t`, `RemoteStorageSubscribePublishedFileResult_t`,
/// `RemoteStorageUnsubscribePublishedFileResult_t`.
pub(crate) const ITEM_CREATED: i32 = 3403;
pub(crate) const ITEM_SUBMITTED: i32 = 3404;
pub(crate) const ITEM_SUBSCRIBED: i32 = 1313;
pub(crate) const ITEM_UNSUBSCRIBED: i32 = 1315;

type CreateItemFn = unsafe extern "C" fn(Ptr, u32, c_int) -> u64;
type StartUpdateFn = unsafe extern "C" fn(Ptr, u32, u64) -> u64;
type SetTextFn = unsafe extern "C" fn(Ptr, u64, *const c_char) -> bool;
type SetVisibilityFn = unsafe extern "C" fn(Ptr, u64, c_int) -> bool;
type SubmitFn = unsafe extern "C" fn(Ptr, u64, *const c_char) -> u64;
type ProgressFn = unsafe extern "C" fn(Ptr, u64, *mut u64, *mut u64) -> c_int;
type SubscribeFn = unsafe extern "C" fn(Ptr, u64) -> u64;

/// What a finished find goes on to do.
#[derive(Clone, Debug)]
enum Then {
    Upload {
        request: u64,
        score: i32,
        details: Vec<i32>,
        keep_best: bool,
    },
    /// Attaches a shared cloud file (its UGC handle) to the player's entry.
    Attach { request: u64, file: u64 },
    Download {
        request: u64,
        range: ScoreRange,
        start: i32,
        end: i32,
    },
}

impl Then {
    fn request(&self) -> u64 {
        match self {
            Then::Upload { request, .. }
            | Then::Download { request, .. }
            | Then::Attach { request, .. } => *request,
        }
    }
}

/// What a call in flight was for.
#[derive(Clone, Debug)]
enum Step {
    Find {
        board: String,
        then: Then,
    },
    Upload {
        request: u64,
    },
    Download {
        request: u64,
    },
    /// A cloud file being shared, to attach to the player's entry on `board` next.
    Share {
        board: String,
        request: u64,
    },
    Attached {
        request: u64,
    },
    /// A shared file (an entry's attachment) downloading.
    File {
        request: u64,
        file: u64,
    },
    /// A new Workshop item being made, to be given `update` next.
    Created {
        request: u64,
        update: ItemUpdate,
    },
    Submitted {
        request: u64,
    },
    Subscribed {
        request: u64,
        on: bool,
    },
}

impl Step {
    fn callback(&self) -> i32 {
        match self {
            Step::Find { .. } => LEADERBOARD_FOUND,
            Step::Upload { .. } => SCORE_UPLOADED,
            Step::Download { .. } => SCORES_DOWNLOADED,
            Step::Share { .. } => FILE_SHARED,
            Step::Attached { .. } => UGC_SET,
            Step::File { .. } => UGC_DOWNLOADED,
            Step::Created { .. } => ITEM_CREATED,
            Step::Submitted { .. } => ITEM_SUBMITTED,
            Step::Subscribed { on: true, .. } => ITEM_SUBSCRIBED,
            Step::Subscribed { on: false, .. } => ITEM_UNSUBSCRIBED,
        }
    }

    fn request(&self) -> u64 {
        match self {
            Step::Find { then, .. } => then.request(),
            Step::Upload { request }
            | Step::Download { request }
            | Step::Share { request, .. }
            | Step::Attached { request }
            | Step::File { request, .. }
            | Step::Created { request, .. }
            | Step::Submitted { request }
            | Step::Subscribed { request, .. } => *request,
        }
    }
}

/// The leaderboard, shared-file and Workshop requests of one connection.
#[derive(Default)]
pub(crate) struct Scores {
    boards: HashMap<String, u64>,
    calls: Vec<(u64, Step)>,
    answers: Vec<(u64, Result<Answer, String>)>,
    requests: u64,
    /// The game's app id (Workshop items are made for it).
    app_id: u32,
    /// The Workshop item update being uploaded, for its progress.
    uploading: Option<u64>,
}

impl Scores {
    /// The requests of a game with this app id.
    pub fn for_app(app_id: u32) -> Self {
        Scores {
            app_id,
            ..Default::default()
        }
    }

    fn next(&mut self) -> u64 {
        self.requests += 1;
        self.requests
    }

    /// Starts an upload; its request id.
    pub fn upload(
        &mut self,
        api: &Api,
        board: &str,
        score: i32,
        details: &[i32],
        keep_best: bool,
        ascending: bool,
    ) -> Option<u64> {
        let request = self.next();
        let then = Then::Upload {
            request,
            score,
            details: details.iter().copied().take(MAX_DETAILS).collect(),
            keep_best,
        };
        self.start(api, board, ascending, then);
        Some(request)
    }

    /// Starts a download; its request id.
    pub fn download(
        &mut self,
        api: &Api,
        board: &str,
        range: ScoreRange,
        start: i32,
        end: i32,
    ) -> Option<u64> {
        let request = self.next();
        let then = Then::Download {
            request,
            range,
            start,
            end,
        };
        self.start(api, board, false, then);
        Some(request)
    }

    /// Starts attaching the cloud file `name` to the player's entry on `board`: shares the file
    /// (`ISteamRemoteStorage::FileShare`), then attaches its handle. Its request id.
    pub fn attach(&mut self, api: &Api, board: &str, name: &str) -> Option<u64> {
        let request = self.next();
        let call = (|| {
            let storage = cloud::storage(api).ok_or("no Steam Cloud")?;
            let share: ShareFn = api.symbol("SteamAPI_ISteamRemoteStorage_FileShare")?;
            let file = CString::new(name).map_err(|_| "a file name with a NUL".to_string())?;
            Ok::<_, String>(unsafe { share(storage, file.as_ptr()) })
        })();
        match call {
            Ok(0) => self.fail(request, "Steam refused to share the file"),
            Ok(call) => self.calls.push((
                call,
                Step::Share {
                    board: board.to_string(),
                    request,
                },
            )),
            Err(e) => self.fail(request, &e),
        }
        Some(request)
    }

    /// Starts publishing a Workshop item: a new one is made first (`CreateItem`), then the update
    /// is filled in and submitted. Its request id.
    pub fn publish(&mut self, api: &Api, item: Option<u64>, update: &ItemUpdate) -> Option<u64> {
        let request = self.next();
        match item {
            Some(item) => self.submit(api, request, item, update),
            None => {
                let call = (|| {
                    let ugc = workshop::ugc(api).ok_or("no Steam Workshop")?;
                    let create: CreateItemFn = api.symbol("SteamAPI_ISteamUGC_CreateItem")?;
                    // File type 0: a community item.
                    Ok::<_, String>(unsafe { create(ugc, self.app_id, 0) })
                })();
                match call {
                    Ok(0) => self.fail(request, "Steam refused to make the item"),
                    Ok(call) => self.calls.push((
                        call,
                        Step::Created {
                            request,
                            update: update.clone(),
                        },
                    )),
                    Err(e) => self.fail(request, &e),
                }
            }
        }
        Some(request)
    }

    /// Fills in and submits an update of `item`.
    fn submit(&mut self, api: &Api, request: u64, item: u64, update: &ItemUpdate) {
        let call = (|| {
            let ugc = workshop::ugc(api).ok_or("no Steam Workshop")?;
            let start: StartUpdateFn = api.symbol("SteamAPI_ISteamUGC_StartItemUpdate")?;
            let handle = unsafe { start(ugc, self.app_id, item) };
            if handle == 0 || handle == u64::MAX {
                return Err("Steam refused to update the item".to_string());
            }
            let text = |name: &str, value: &str| -> Result<(), String> {
                if value.is_empty() {
                    return Ok(());
                }
                let set: SetTextFn = api.symbol(name)?;
                let c = CString::new(value).map_err(|_| format!("{name}: a NUL"))?;
                if unsafe { set(ugc, handle, c.as_ptr()) } {
                    Ok(())
                } else {
                    Err(format!("Steam refused {name}"))
                }
            };
            text("SteamAPI_ISteamUGC_SetItemTitle", &update.title)?;
            text("SteamAPI_ISteamUGC_SetItemDescription", &update.description)?;
            text("SteamAPI_ISteamUGC_SetItemContent", &update.folder)?;
            text("SteamAPI_ISteamUGC_SetItemPreview", &update.preview)?;
            if let Some(v) = update.visibility_code() {
                let set: SetVisibilityFn = api.symbol("SteamAPI_ISteamUGC_SetItemVisibility")?;
                unsafe { set(ugc, handle, v) };
            }
            let submit: SubmitFn = api.symbol("SteamAPI_ISteamUGC_SubmitItemUpdate")?;
            let note = CString::new(update.note.as_str()).unwrap_or_default();
            Ok::<_, String>((unsafe { submit(ugc, handle, note.as_ptr()) }, handle))
        })();
        match call {
            Ok((0, _)) => self.fail(request, "Steam refused to submit the item"),
            Ok((call, handle)) => {
                self.uploading = Some(handle);
                self.calls.push((call, Step::Submitted { request }));
            }
            Err(e) => self.fail(request, &e),
        }
    }

    /// How far the item update being submitted has uploaded: (bytes sent, bytes in all).
    pub fn progress(&self, api: &Api) -> Option<(u64, u64)> {
        let handle = self.uploading?;
        let ugc = workshop::ugc(api)?;
        let get: ProgressFn = api
            .symbol("SteamAPI_ISteamUGC_GetItemUpdateProgress")
            .ok()?;
        let (mut done, mut total) = (0u64, 0u64);
        // Status 0: no such update (finished).
        (unsafe { get(ugc, handle, &mut done, &mut total) } != 0).then_some((done, total))
    }

    /// Starts subscribing to (or unsubscribing from) a Workshop item. Its request id.
    pub fn subscribe(&mut self, api: &Api, item: u64, on: bool) -> Option<u64> {
        let request = self.next();
        let call = (|| {
            let ugc = workshop::ugc(api).ok_or("no Steam Workshop")?;
            let name = if on {
                "SteamAPI_ISteamUGC_SubscribeItem"
            } else {
                "SteamAPI_ISteamUGC_UnsubscribeItem"
            };
            let f: SubscribeFn = api.symbol(name)?;
            Ok::<_, String>(unsafe { f(ugc, item) })
        })();
        match call {
            Ok(0) => self.fail(request, "Steam refused the subscription"),
            Ok(call) => self.calls.push((call, Step::Subscribed { request, on })),
            Err(e) => self.fail(request, &e),
        }
        Some(request)
    }

    /// Starts downloading a shared file (an entry's attachment). Its request id.
    pub fn download_file(&mut self, api: &Api, file: u64) -> Option<u64> {
        let request = self.next();
        let call = (|| {
            let storage = cloud::storage(api).ok_or("no Steam Cloud")?;
            let download: UgcDownloadFn = api.symbol("SteamAPI_ISteamRemoteStorage_UGCDownload")?;
            Ok::<_, String>(unsafe { download(storage, file, 0) })
        })();
        match call {
            Ok(0) => self.fail(request, "Steam refused the download"),
            Ok(call) => self.calls.push((call, Step::File { request, file })),
            Err(e) => self.fail(request, &e),
        }
        Some(request)
    }

    /// Runs `then` on the board, finding (or making) it first when its handle isn't known yet.
    fn start(&mut self, api: &Api, board: &str, ascending: bool, then: Then) {
        if let Some(&handle) = self.boards.get(board) {
            return self.run(api, handle, then);
        }
        let request = then.request();
        let call = (|| {
            let find: FindFn = api.symbol("SteamAPI_ISteamUserStats_FindOrCreateLeaderboard")?;
            let name = CString::new(board).map_err(|_| "a board name with a NUL".to_string())?;
            // Sort: 1 ascending, 2 descending; display 1 numeric.
            let sort = if ascending { 1 } else { 2 };
            Ok::<_, String>(unsafe { find(api.stats(), name.as_ptr(), sort, 1) })
        })();
        match call {
            Ok(0) => self.fail(request, "Steam refused the leaderboard call"),
            Ok(call) => self.calls.push((
                call,
                Step::Find {
                    board: board.to_string(),
                    then,
                },
            )),
            Err(e) => self.fail(request, &e),
        }
    }

    fn run(&mut self, api: &Api, handle: u64, then: Then) {
        let request = then.request();
        let call = match then {
            Then::Upload {
                score,
                details,
                keep_best,
                ..
            } => api
                .symbol::<UploadFn>("SteamAPI_ISteamUserStats_UploadLeaderboardScore")
                .map(|upload| {
                    // 1 keeps the best, 2 replaces.
                    let method = if keep_best { 1 } else { 2 };
                    let call = unsafe {
                        upload(
                            api.stats(),
                            handle,
                            method,
                            score,
                            details.as_ptr(),
                            details.len() as c_int,
                        )
                    };
                    (call, Step::Upload { request })
                }),
            Then::Attach { file, .. } => api
                .symbol::<AttachFn>("SteamAPI_ISteamUserStats_AttachLeaderboardUGC")
                .map(|attach| {
                    let call = unsafe { attach(api.stats(), handle, file) };
                    (call, Step::Attached { request })
                }),
            Then::Download {
                range, start, end, ..
            } => api
                .symbol::<DownloadFn>("SteamAPI_ISteamUserStats_DownloadLeaderboardEntries")
                .map(|download| {
                    let kind = match range {
                        ScoreRange::Global => 0,
                        ScoreRange::AroundUser => 1,
                        ScoreRange::Friends => 2,
                    };
                    let call = unsafe { download(api.stats(), handle, kind, start, end) };
                    (call, Step::Download { request })
                }),
        };
        match call {
            Ok((0, _)) => self.fail(request, "Steam refused the leaderboard call"),
            Ok(call) => self.calls.push(call),
            Err(e) => self.fail(request, &e),
        }
    }

    fn fail(&mut self, request: u64, why: &str) {
        self.answers.push((request, Err(why.to_string())));
    }

    /// Whether call `handle` (finished with callback `id`) is one of these; if so it is handled.
    pub fn finished(&mut self, api: &Api, handle: u64, id: i32, result: Option<&[u8]>) -> bool {
        let Some(at) = self
            .calls
            .iter()
            .position(|(c, step)| *c == handle && step.callback() == id)
        else {
            return false;
        };
        let (_, step) = self.calls.remove(at);
        let Some(bytes) = result else {
            self.fail(step.request(), "the request to Steam failed");
            return true;
        };
        match step {
            Step::Find { board, then } => match found_board(bytes) {
                Ok(handle) => {
                    self.boards.insert(board, handle);
                    self.run(api, handle, then);
                }
                Err(e) => self.fail(then.request(), &e),
            },
            Step::Upload { request } => {
                let answer = uploaded(bytes);
                self.answers.push((request, answer));
            }
            Step::Download { request } => {
                let answer = downloaded(bytes).and_then(|(entries, count)| {
                    let get: EntryFn =
                        api.symbol("SteamAPI_ISteamUserStats_GetDownloadedLeaderboardEntry")?;
                    let mut list = Vec::new();
                    for i in 0..count {
                        // `LeaderboardEntry_t` is 28 or 32 bytes: room for either.
                        let mut raw = [0u8; 32];
                        let mut details = [0i32; MAX_DETAILS];
                        if unsafe {
                            get(
                                api.stats(),
                                entries,
                                i,
                                raw.as_mut_ptr(),
                                details.as_mut_ptr(),
                                MAX_DETAILS as c_int,
                            )
                        } && let Some((user, rank, score)) = entry(&raw)
                        {
                            let (count, file) = entry_extras(&raw);
                            list.push(ScoreEntry {
                                rank,
                                score,
                                user,
                                name: api.friend_name(user),
                                details: details[..count.min(MAX_DETAILS)].to_vec(),
                                file,
                            });
                        }
                    }
                    Ok(Answer::Scores(list))
                });
                self.answers.push((request, answer));
            }
            Step::Share { board, request } => match shared(bytes) {
                Ok(file) => self.start(api, &board, false, Then::Attach { request, file }),
                Err(e) => self.fail(request, &e),
            },
            Step::Attached { request } => {
                // `LeaderboardUGCSet_t`: EResult i32 @0 (1: OK).
                let answer = match i32_at(bytes, 0) {
                    Some(1) => Ok(Answer::Done),
                    r => Err(format!("Steam did not attach the file (result {r:?})")),
                };
                self.answers.push((request, answer));
            }
            Step::File { request, file } => {
                let answer = downloaded_file(bytes).and_then(|size| {
                    let storage = cloud::storage(api).ok_or("no Steam Cloud")?;
                    let read: UgcReadFn = api.symbol("SteamAPI_ISteamRemoteStorage_UGCRead")?;
                    let mut buf = vec![0u8; size as usize];
                    // Action 0: read it whole and close it.
                    let got = unsafe { read(storage, file, buf.as_mut_ptr(), size as i32, 0, 0) };
                    buf.truncate(got.max(0) as usize);
                    Ok(Answer::Data(buf))
                });
                self.answers.push((request, answer));
            }
            Step::Created { request, update } => match created(bytes) {
                Ok((item, _)) => self.submit(api, request, item, &update),
                Err(e) => self.fail(request, &e),
            },
            Step::Submitted { request } => {
                self.uploading = None;
                self.answers.push((request, submitted(bytes)));
            }
            Step::Subscribed { request, .. } => {
                // `RemoteStorage(Un)subscribePublishedFileResult_t`: EResult i32 @0.
                let answer = match i32_at(bytes, 0) {
                    Some(1) => Ok(Answer::Done),
                    r => Err(format!(
                        "Steam did not change the subscription (result {r:?})"
                    )),
                };
                self.answers.push((request, answer));
            }
        }
        true
    }

    pub fn take(&mut self) -> Vec<(u64, Result<Answer, String>)> {
        std::mem::take(&mut self.answers)
    }
}

fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
    u32_at(bytes, at).map(|v| v as i32)
}

/// Where a 64-bit field after a smaller one sits: aligned to 8 on Windows, packed to 4 elsewhere
/// (Steam's callback structs are `pack(8)` on Windows and `pack(4)` on Linux and macOS).
fn wide(windows: usize, packed: usize) -> usize {
    if cfg!(windows) { windows } else { packed }
}

/// `LeaderboardFindResult_t`: the board u64 @0, found u8 @8.
pub(crate) fn found_board(bytes: &[u8]) -> Result<u64, String> {
    let handle = u64_at(bytes, 0).ok_or("a short leaderboard result")?;
    match bytes.get(8) {
        Some(1..) if handle != 0 => Ok(handle),
        _ => Err("Steam has no such leaderboard".to_string()),
    }
}

/// `LeaderboardScoreUploaded_t`: success u8 @0, board u64, score i32, changed u8, new rank i32,
/// previous rank i32 (offsets 8 / 16 / 20 / 24 / 28 on Windows, 4 / 12 / 16 / 20 / 24 elsewhere).
pub(crate) fn uploaded(bytes: &[u8]) -> Result<Answer, String> {
    if bytes.first().copied().unwrap_or(0) == 0 {
        return Err("Steam did not take the score".to_string());
    }
    let short = || "a short upload result".to_string();
    let changed = *bytes.get(wide(20, 16)).ok_or_else(short)? != 0;
    let rank = i32_at(bytes, wide(24, 20)).ok_or_else(short)?;
    let previous = i32_at(bytes, wide(28, 24)).ok_or_else(short)?;
    Ok(Answer::Uploaded {
        changed,
        rank: rank.max(0) as u32,
        previous_rank: previous.max(0) as u32,
    })
}

/// `LeaderboardScoresDownloaded_t`: board u64 @0, entries u64 @8, count i32 @16.
pub(crate) fn downloaded(bytes: &[u8]) -> Result<(u64, i32), String> {
    let short = || "a short download result".to_string();
    let entries = u64_at(bytes, 8).ok_or_else(short)?;
    let count = i32_at(bytes, 16).ok_or_else(short)?;
    Ok((entries, count.max(0)))
}

/// `LeaderboardEntry_t`: user u64 @0, rank i32 @8, score i32 @12.
pub(crate) fn entry(bytes: &[u8]) -> Option<(u64, u32, i32)> {
    Some((
        u64_at(bytes, 0)?,
        i32_at(bytes, 8)?.max(0) as u32,
        i32_at(bytes, 12)?,
    ))
}

/// `LeaderboardEntry_t`'s details count i32 @16 and UGC handle u64 (@24 on Windows, @20 elsewhere).
pub(crate) fn entry_extras(bytes: &[u8]) -> (usize, u64) {
    let count = i32_at(bytes, 16).unwrap_or(0).max(0) as usize;
    let file = u64_at(bytes, wide(24, 20)).unwrap_or(0);
    // `k_UGCHandleInvalid` is all ones.
    (count, if file == u64::MAX { 0 } else { file })
}

/// `RemoteStorageFileShareResult_t`: EResult i32 @0, UGC handle u64 (@8 on Windows, @4 elsewhere).
pub(crate) fn shared(bytes: &[u8]) -> Result<u64, String> {
    match (i32_at(bytes, 0), u64_at(bytes, wide(8, 4))) {
        (Some(1), Some(file)) if file != 0 && file != u64::MAX => Ok(file),
        (r, _) => Err(format!("Steam did not share the file (result {r:?})")),
    }
}

/// `RemoteStorageDownloadUGCResult_t`: EResult i32 @0, the file handle u64, the app id u32, then the
/// size i32 (@20 on Windows, @16 elsewhere).
pub(crate) fn downloaded_file(bytes: &[u8]) -> Result<u32, String> {
    match (i32_at(bytes, 0), i32_at(bytes, wide(20, 16))) {
        (Some(1), Some(size)) => Ok(size.max(0) as u32),
        (r, _) => Err(format!("Steam did not download the file (result {r:?})")),
    }
}

/// `CreateItemResult_t`: EResult i32 @0, the item u64 (@8 on Windows, @4 elsewhere), whether the
/// player must accept the Workshop agreement, a bool after it (@16, @12).
pub(crate) fn created(bytes: &[u8]) -> Result<(u64, bool), String> {
    match (i32_at(bytes, 0), u64_at(bytes, wide(8, 4))) {
        (Some(1), Some(item)) if item != 0 => {
            Ok((item, bytes.get(wide(16, 12)).is_some_and(|b| *b != 0)))
        }
        (r, _) => Err(format!("Steam did not make the item (result {r:?})")),
    }
}

/// `SubmitItemUpdateResult_t`: EResult i32 @0, the agreement bool @4, the item u64 @8.
pub(crate) fn submitted(bytes: &[u8]) -> Result<Answer, String> {
    match (i32_at(bytes, 0), u64_at(bytes, 8)) {
        (Some(1), Some(item)) => Ok(Answer::Published {
            item,
            needs_agreement: bytes.get(4).is_some_and(|b| *b != 0),
        }),
        (r, _) => Err(format!("Steam did not take the update (result {r:?})")),
    }
}

/// `ISteamRemoteStorage` calls: the game's Steam Cloud files.
pub(crate) mod cloud {
    use super::*;

    type WriteFn = unsafe extern "C" fn(Ptr, *const c_char, *const u8, i32) -> bool;
    type ReadFn = unsafe extern "C" fn(Ptr, *const c_char, *mut u8, i32) -> i32;
    type NameFn = unsafe extern "C" fn(Ptr, *const c_char) -> bool;
    type SizeFn = unsafe extern "C" fn(Ptr, *const c_char) -> i32;
    type CountFn = unsafe extern "C" fn(Ptr) -> i32;
    type NameAtFn = unsafe extern "C" fn(Ptr, c_int, *mut i32) -> *const c_char;
    type FlagFn = unsafe extern "C" fn(Ptr) -> bool;

    pub(crate) fn storage(api: &Api) -> Option<Ptr> {
        api.interface_of(&[
            "SteamAPI_SteamRemoteStorage_v016",
            "SteamAPI_SteamRemoteStorage_v014",
        ])
        .ok()
    }

    fn name(file: &str) -> Option<CString> {
        CString::new(file).ok().filter(|_| !file.is_empty())
    }

    pub fn enabled(api: &Api) -> bool {
        let (Some(s), Ok(account), Ok(app)) = (
            storage(api),
            api.symbol::<FlagFn>("SteamAPI_ISteamRemoteStorage_IsCloudEnabledForAccount"),
            api.symbol::<FlagFn>("SteamAPI_ISteamRemoteStorage_IsCloudEnabledForApp"),
        ) else {
            return false;
        };
        unsafe { account(s) && app(s) }
    }

    pub fn write(api: &Api, file: &str, data: &[u8]) -> bool {
        let (Some(s), Some(n), Ok(write)) = (
            storage(api),
            name(file),
            api.symbol::<WriteFn>("SteamAPI_ISteamRemoteStorage_FileWrite"),
        ) else {
            return false;
        };
        let Ok(len) = i32::try_from(data.len()) else {
            return false;
        };
        unsafe { write(s, n.as_ptr(), data.as_ptr(), len) }
    }

    pub fn read(api: &Api, file: &str) -> Option<Vec<u8>> {
        let s = storage(api)?;
        let n = name(file)?;
        let exists: NameFn = api.symbol("SteamAPI_ISteamRemoteStorage_FileExists").ok()?;
        let size: SizeFn = api
            .symbol("SteamAPI_ISteamRemoteStorage_GetFileSize")
            .ok()?;
        let read: ReadFn = api.symbol("SteamAPI_ISteamRemoteStorage_FileRead").ok()?;
        if !unsafe { exists(s, n.as_ptr()) } {
            return None;
        }
        let len = unsafe { size(s, n.as_ptr()) }.max(0);
        let mut buf = vec![0u8; len as usize];
        let got = unsafe { read(s, n.as_ptr(), buf.as_mut_ptr(), len) }.max(0);
        buf.truncate(got as usize);
        Some(buf)
    }

    pub fn delete(api: &Api, file: &str) -> bool {
        let (Some(s), Some(n), Ok(delete)) = (
            storage(api),
            name(file),
            api.symbol::<NameFn>("SteamAPI_ISteamRemoteStorage_FileDelete"),
        ) else {
            return false;
        };
        unsafe { delete(s, n.as_ptr()) }
    }

    pub fn files(api: &Api) -> Vec<(String, u64)> {
        let (Some(s), Ok(count), Ok(name_at)) = (
            storage(api),
            api.symbol::<CountFn>("SteamAPI_ISteamRemoteStorage_GetFileCount"),
            api.symbol::<NameAtFn>("SteamAPI_ISteamRemoteStorage_GetFileNameAndSize"),
        ) else {
            return Vec::new();
        };
        (0..unsafe { count(s) })
            .filter_map(|i| {
                let mut size = 0i32;
                let p = unsafe { name_at(s, i, &mut size) };
                (!p.is_null()).then(|| {
                    let name = unsafe { std::ffi::CStr::from_ptr(p) };
                    (name.to_string_lossy().into_owned(), size.max(0) as u64)
                })
            })
            .collect()
    }
}

/// `ISteamUGC` calls: the Workshop items the player is subscribed to.
pub(crate) mod workshop {
    use super::*;
    use platypus_engine_api::steam::WorkshopItem;

    // Newer interfaces add a trailing `bool includeLocallyDisabled` to the first two; it is always
    // passed (false). On x64 an argument a function doesn't take is ignored, and one it takes but
    // isn't given reads an unused register, so both the older and the newer versions work.
    type CountFn = unsafe extern "C" fn(Ptr, bool) -> u32;
    type ListFn = unsafe extern "C" fn(Ptr, *mut u64, u32, bool) -> u32;
    type StateFn = unsafe extern "C" fn(Ptr, u64) -> u32;
    type InstallFn = unsafe extern "C" fn(Ptr, u64, *mut u64, *mut c_char, u32, *mut u32) -> bool;

    pub(crate) fn ugc(api: &Api) -> Option<Ptr> {
        api.interface_of(&[
            "SteamAPI_SteamUGC_v021",
            "SteamAPI_SteamUGC_v020",
            "SteamAPI_SteamUGC_v018",
            "SteamAPI_SteamUGC_v017",
            "SteamAPI_SteamUGC_v016",
        ])
        .ok()
    }

    pub fn items(api: &Api) -> Vec<WorkshopItem> {
        let Some(ugc) = ugc(api) else {
            return Vec::new();
        };
        let (Ok(count), Ok(list), Ok(state), Ok(install)) = (
            api.symbol::<CountFn>("SteamAPI_ISteamUGC_GetNumSubscribedItems"),
            api.symbol::<ListFn>("SteamAPI_ISteamUGC_GetSubscribedItems"),
            api.symbol::<StateFn>("SteamAPI_ISteamUGC_GetItemState"),
            api.symbol::<InstallFn>("SteamAPI_ISteamUGC_GetItemInstallInfo"),
        ) else {
            return Vec::new();
        };
        let n = unsafe { count(ugc, false) }.min(4096);
        let mut ids = vec![0u64; n as usize];
        let got = unsafe { list(ugc, ids.as_mut_ptr(), n, false) }.min(n);
        ids.truncate(got as usize);
        ids.into_iter()
            .map(|id| {
                let mut size = 0u64;
                let mut updated = 0u32;
                let mut folder = vec![0 as c_char; 1024];
                let installed = unsafe {
                    install(
                        ugc,
                        id,
                        &mut size,
                        folder.as_mut_ptr(),
                        folder.len() as u32,
                        &mut updated,
                    )
                };
                let folder = if installed {
                    unsafe { std::ffi::CStr::from_ptr(folder.as_ptr()) }
                        .to_string_lossy()
                        .into_owned()
                } else {
                    String::new()
                };
                WorkshopItem {
                    id,
                    folder,
                    size,
                    updated,
                    state: unsafe { state(ugc, id) },
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(fields: &[(usize, &[u8])], len: usize) -> Vec<u8> {
        let mut b = vec![0u8; len];
        for (at, v) in fields {
            b[*at..*at + v.len()].copy_from_slice(v);
        }
        b
    }

    // M11-STM-07
    #[test]
    fn workshop_and_shared_file_results_decode_with_the_platforms_layout() {
        let made = bytes(
            &[
                (0, &1i32.to_le_bytes()),
                (wide(8, 4), &4242u64.to_le_bytes()),
                (wide(16, 12), &[1]),
            ],
            24,
        );
        assert_eq!(created(&made), Ok((4242, true)));
        assert!(created(&bytes(&[(0, &2i32.to_le_bytes())], 24)).is_err());
        let sent = bytes(&[(0, &1i32.to_le_bytes()), (8, &4242u64.to_le_bytes())], 16);
        assert_eq!(
            submitted(&sent),
            Ok(Answer::Published {
                item: 4242,
                needs_agreement: false
            })
        );
        let share = bytes(
            &[(0, &1i32.to_le_bytes()), (wide(8, 4), &99u64.to_le_bytes())],
            280,
        );
        assert_eq!(shared(&share), Ok(99));
        let invalid = bytes(
            &[
                (0, &1i32.to_le_bytes()),
                (wide(8, 4), &u64::MAX.to_le_bytes()),
            ],
            280,
        );
        assert!(shared(&invalid).is_err(), "the invalid handle");
        let file = bytes(
            &[
                (0, &1i32.to_le_bytes()),
                (wide(20, 16), &12i32.to_le_bytes()),
            ],
            300,
        );
        assert_eq!(downloaded_file(&file), Ok(12));
        let e = bytes(
            &[
                (16, &3i32.to_le_bytes()),
                (wide(24, 20), &77u64.to_le_bytes()),
            ],
            32,
        );
        assert_eq!(entry_extras(&e), (3, 77));
        let none = bytes(&[(wide(24, 20), &u64::MAX.to_le_bytes())], 32);
        assert_eq!(entry_extras(&none), (0, 0), "no file attached");
    }

    // M11-STM-03
    #[test]
    fn leaderboard_results_decode_with_the_platforms_layout() {
        let found = bytes(&[(0, &77u64.to_le_bytes()), (8, &[1])], 16);
        assert_eq!(found_board(&found), Ok(77));
        let missing = bytes(&[(0, &77u64.to_le_bytes())], 16);
        assert!(found_board(&missing).is_err());

        let (changed, rank, prev) = (wide(20, 16), wide(24, 20), wide(28, 24));
        let up = bytes(
            &[
                (0, &[1]),
                (wide(8, 4), &77u64.to_le_bytes()),
                (changed, &[1]),
                (rank, &3i32.to_le_bytes()),
                (prev, &9i32.to_le_bytes()),
            ],
            32,
        );
        assert_eq!(
            uploaded(&up),
            Ok(Answer::Uploaded {
                changed: true,
                rank: 3,
                previous_rank: 9
            })
        );
        assert!(uploaded(&[0u8; 32]).is_err(), "not taken");

        let down = bytes(&[(8, &55u64.to_le_bytes()), (16, &4i32.to_le_bytes())], 24);
        assert_eq!(downloaded(&down), Ok((55, 4)));
        let e = bytes(
            &[
                (0, &76561190000000001u64.to_le_bytes()),
                (8, &2i32.to_le_bytes()),
                (12, &(-120i32).to_le_bytes()),
            ],
            32,
        );
        assert_eq!(entry(&e), Some((76561190000000001, 2, -120)));
    }
}

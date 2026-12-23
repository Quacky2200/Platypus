// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Steam`: the Steamworks features a game can use: the app id (so Steam shows the game as running),
//! rich presence, achievements and stats, and matchmaking lobbies. The namespace talks to a
//! [`Backend`] the host installs per thread (`platypus_steam` gives the real one over the
//! `steamworks` crate); with none installed every call is a harmless no-op (`Steam.isAvailable()`
//! is false), so a game runs the same without Steam. [`MemoryBackend`] is an in-process stand-in for
//! tests. Lobby and search calls only start the work; the script reads the state later
//! (`lobbyStatus`, `searchStatus`), and the host calls [`pump`] each frame.
//!
//! Steam ids (users, lobbies) are 64-bit, which a script number can't hold, so scripts get them as
//! decimal strings. Lists (`lobby`, `lobbies`) come as JSON text.

use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use ts_api::ts_api;

pub use crate::steam_events::{Event, LeftReason};
pub use crate::steam_memory::{MEMORY_USER, MemoryBackend, MemoryWorld};
pub use crate::steam_scores::{
    Answer, ItemUpdate, MAX_DETAILS, ScoreEntry, ScoreRange, WorkshopItem,
};

/// Who can find and join a lobby.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LobbyKind {
    Public,
    FriendsOnly,
    Private,
    Invisible,
}

impl LobbyKind {
    /// `"public"`, `"friends"`, `"private"` or `"invisible"` (anything else: public).
    pub fn parse(text: &str) -> LobbyKind {
        match text {
            "friends" => LobbyKind::FriendsOnly,
            "private" => LobbyKind::Private,
            "invisible" => LobbyKind::Invisible,
            _ => LobbyKind::Public,
        }
    }
}

/// Where the lobby the player is in (or is entering) stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LobbyStatus {
    #[default]
    None,
    Creating,
    Joining,
    In,
    Failed,
}

impl LobbyStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            LobbyStatus::None => "none",
            LobbyStatus::Creating => "creating",
            LobbyStatus::Joining => "joining",
            LobbyStatus::In => "in",
            LobbyStatus::Failed => "failed",
        }
    }
}

/// Where a lobby search stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchStatus {
    #[default]
    Idle,
    Searching,
    Done,
    Failed,
}

impl SearchStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SearchStatus::Idle => "idle",
            SearchStatus::Searching => "searching",
            SearchStatus::Done => "done",
            SearchStatus::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub id: u64,
    pub name: String,
}

/// The lobby the player is in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LobbyState {
    pub status: LobbyStatus,
    pub id: u64,
    pub owner: u64,
    pub max_members: u32,
    pub members: Vec<Member>,
    pub data: BTreeMap<String, String>,
    /// Why the status is `Failed` (Steam's reason), else empty.
    pub error: String,
}

/// One search result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LobbyInfo {
    pub id: u64,
    pub owner: u64,
    pub members: u32,
    pub max_members: u32,
    pub data: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchState {
    pub status: SearchStatus,
    pub results: Vec<LobbyInfo>,
}

/// What the host provides: Steam itself, or a stand-in.
pub trait Backend {
    fn available(&self) -> bool;
    fn app_id(&self) -> u32;
    fn user_name(&self) -> String;
    fn user_id(&self) -> u64;

    /// A rich presence key (`status`, `steam_display`, `connect`, ...); `None` clears the key.
    fn set_rich_presence(&mut self, key: &str, value: Option<&str>) -> bool;
    fn clear_rich_presence(&mut self);

    fn achievement(&mut self, name: &str) -> Option<bool>;
    fn set_achievement(&mut self, name: &str, unlocked: bool) -> bool;
    fn stat(&mut self, name: &str) -> Option<f64>;
    fn set_stat(&mut self, name: &str, value: f64) -> bool;
    /// Sends changed stats and achievements to Steam (unlocking pops Steam's own toast).
    fn store_stats(&mut self) -> bool;

    fn create_lobby(&mut self, kind: LobbyKind, max_members: u32);
    /// Starts a search; every filter is `(key, value)` and must match the lobby's data.
    fn find_lobbies(&mut self, filters: &[(String, String)]);
    fn join_lobby(&mut self, id: u64);
    fn leave_lobby(&mut self);
    fn set_lobby_data(&mut self, key: &str, value: &str) -> bool;
    fn set_lobby_joinable(&mut self, joinable: bool) -> bool;
    fn lobby(&self) -> LobbyState;
    fn search(&self) -> SearchState;

    /// Sends a chat message to everyone in the lobby (the sender gets it back as an event).
    fn send_lobby_message(&mut self, _text: &str) -> bool {
        false
    }
    /// Invites a friend (a Steam id) to the current lobby.
    fn invite_to_lobby(&mut self, _user: u64) -> bool {
        false
    }
    /// Opens one of Steam's overlay dialogs (`"Friends"`, `"Community"`, `"Players"`, `"Settings"`,
    /// `"Achievements"`, ...). False when there is no overlay.
    fn open_overlay(&mut self, _dialog: &str) -> bool {
        false
    }
    /// Opens the overlay's dialog to invite friends to the current lobby.
    fn open_invite_dialog(&mut self) -> bool {
        false
    }
    /// Whether the Steam overlay is running in this game (it only is when Steam started the game).
    fn overlay_enabled(&self) -> bool {
        false
    }

    /// Starts sending `score` (with up to [`MAX_DETAILS`] `details`) to leaderboard `board` (made
    /// the first time: highest first, or lowest first when `ascending`); with `keep_best` a worse
    /// score leaves the old one. The request's id, whose answer [`Backend::take_answers`] gives
    /// later; `None` when it can't start.
    fn upload_score(
        &mut self,
        _board: &str,
        _score: i32,
        _details: &[i32],
        _keep_best: bool,
        _ascending: bool,
    ) -> Option<u64> {
        None
    }
    /// Starts attaching the player's cloud file `name` to their entry on `board` (shared, so
    /// others can download it): answers [`Answer::Done`].
    fn attach_score_file(&mut self, _board: &str, _name: &str) -> Option<u64> {
        None
    }
    /// Starts downloading a file attached to an entry (its handle): answers [`Answer::Data`].
    fn download_file(&mut self, _file: u64) -> Option<u64> {
        None
    }
    /// Starts publishing a Workshop item: a new one (`item` none) or an update: answers
    /// [`Answer::Published`].
    fn publish_item(&mut self, _item: Option<u64>, _update: &ItemUpdate) -> Option<u64> {
        None
    }
    /// How far the last publish's upload is: (bytes sent, bytes in all); none when nothing is
    /// uploading.
    fn publish_progress(&mut self) -> Option<(u64, u64)> {
        None
    }
    /// Starts subscribing to (or, with `on` false, unsubscribing from) a Workshop item: answers
    /// [`Answer::Done`]; Steam then downloads (or removes) it.
    fn subscribe_item(&mut self, _item: u64, _on: bool) -> Option<u64> {
        None
    }
    /// Starts downloading entries of `board` (see [`ScoreRange`]); a request id as for uploads.
    fn download_scores(
        &mut self,
        _board: &str,
        _range: ScoreRange,
        _start: i32,
        _end: i32,
    ) -> Option<u64> {
        None
    }
    /// Leaderboard requests that finished since the last call.
    fn take_answers(&mut self) -> Vec<(u64, Result<Answer, String>)> {
        Vec::new()
    }

    /// Whether Steam Cloud is on for the player and the game.
    fn cloud_enabled(&self) -> bool {
        false
    }
    fn cloud_write(&mut self, _name: &str, _data: &[u8]) -> bool {
        false
    }
    fn cloud_read(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
    fn cloud_delete(&mut self, _name: &str) -> bool {
        false
    }
    /// The game's cloud files: names and sizes in bytes.
    fn cloud_files(&self) -> Vec<(String, u64)> {
        Vec::new()
    }

    /// The Workshop items the player is subscribed to, with where they are installed.
    fn workshop_items(&mut self) -> Vec<WorkshopItem> {
        Vec::new()
    }

    /// Runs the backend's callbacks and moves finished requests into the state (each frame).
    /// What happened without the script asking goes out through [`crate::steam_events::emit`].
    fn pump(&mut self);
}

thread_local! {
    static BACKEND: RefCell<Option<Box<dyn Backend>>> = const { RefCell::new(None) };
    static FILTERS: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

/// Installs the backend scripts talk to (the host, at start); `None` removes it.
pub fn install(backend: Option<Box<dyn Backend>>) {
    BACKEND.with(|b| *b.borrow_mut() = backend);
    FILTERS.with(|f| f.borrow_mut().clear());
    crate::steam_scores::forget();
}

/// Runs the backend's callbacks and settles finished leaderboard requests; the host calls this
/// once per frame.
pub fn pump() {
    let answers = with(|b| {
        b.pump();
        b.take_answers()
    });
    crate::steam_scores::settle(answers.unwrap_or_default());
}

fn with<R>(f: impl FnOnce(&mut dyn Backend) -> R) -> Option<R> {
    BACKEND.with(|b| b.borrow_mut().as_mut().map(|b| f(b.as_mut())))
}

/// A script number as a leaderboard's whole number (rounded, held to `i32`).
fn whole(x: f64) -> i32 {
    x.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

fn id_text(id: u64) -> String {
    if id == 0 {
        String::new()
    } else {
        id.to_string()
    }
}

fn data_json(data: &BTreeMap<String, String>) -> Value {
    Value::Object(data.iter().map(|(k, v)| (k.clone(), json!(v))).collect())
}

/// The lobby as the JSON a script reads (ids as strings).
pub fn lobby_json(lobby: &LobbyState) -> String {
    json!({
        "status": lobby.status.as_str(),
        "id": id_text(lobby.id),
        "owner": id_text(lobby.owner),
        "maxMembers": lobby.max_members,
        "members": lobby.members.iter().map(|m| json!({"id": id_text(m.id), "name": m.name})).collect::<Vec<_>>(),
        "data": data_json(&lobby.data),
        "error": lobby.error,
    })
    .to_string()
}

pub fn lobbies_json(results: &[LobbyInfo]) -> String {
    Value::Array(
        results
            .iter()
            .map(|l| {
                json!({
                    "id": id_text(l.id),
                    "owner": id_text(l.owner),
                    "members": l.members,
                    "maxMembers": l.max_members,
                    "data": data_json(&l.data),
                })
            })
            .collect(),
    )
    .to_string()
}

#[ts_api(namespace = "Steam")]
pub mod steam_api {
    use super::{FILTERS, LobbyKind, ScoreRange, id_text, lobbies_json, lobby_json, with};
    use ts_api::Callback;

    /// True when Steam is running and the game is connected to it.
    pub fn is_available() -> bool {
        with(|b| b.available()).unwrap_or(false)
    }

    /// The Steam app id the game runs as.
    pub fn app_id() -> f64 {
        with(|b| b.app_id()).unwrap_or(0) as f64
    }

    /// The player's Steam name ("" without Steam).
    pub fn user_name() -> String {
        with(|b| b.user_name()).unwrap_or_default()
    }

    /// The player's 64-bit Steam id as a decimal string ("" without Steam).
    pub fn user_id() -> String {
        id_text(with(|b| b.user_id()).unwrap_or(0))
    }

    /// Sets a rich presence key (`status`, `steam_display`, `connect`, ...), shown in friends lists.
    pub fn set_rich_presence(key: &str, value: &str) -> bool {
        with(|b| b.set_rich_presence(key, Some(value))).unwrap_or(false)
    }

    pub fn clear_rich_presence() {
        with(|b| b.clear_rich_presence());
    }

    /// Unlocks an achievement and stores it, so Steam shows its popup.
    pub fn unlock_achievement(name: &str) -> bool {
        with(|b| b.set_achievement(name, true) && b.store_stats()).unwrap_or(false)
    }

    /// Locks an achievement again (for testing).
    pub fn clear_achievement(name: &str) -> bool {
        with(|b| b.set_achievement(name, false) && b.store_stats()).unwrap_or(false)
    }

    pub fn is_achievement_unlocked(name: &str) -> bool {
        with(|b| b.achievement(name)).flatten().unwrap_or(false)
    }

    /// Sets a stat (not stored until `storeStats`, or an unlock).
    pub fn set_stat(name: &str, value: f64) -> bool {
        with(|b| b.set_stat(name, value)).unwrap_or(false)
    }

    /// A stat's value (0 when it isn't known).
    pub fn get_stat(name: &str) -> f64 {
        with(|b| b.stat(name)).flatten().unwrap_or(0.0)
    }

    pub fn store_stats() -> bool {
        with(|b| b.store_stats()).unwrap_or(false)
    }

    /// Starts creating a lobby: `visibility` is `"public"`, `"friends"`, `"private"` or `"invisible"`.
    /// Read `lobbyStatus()` for the result.
    pub fn create_lobby(visibility: &str, max_members: f64) {
        let max = if max_members.is_nan() {
            4.0
        } else {
            max_members.clamp(1.0, 250.0)
        };
        with(|b| b.create_lobby(LobbyKind::parse(visibility), max as u32));
    }

    /// Adds a filter for the next `findLobbies`: the lobby's data `key` must equal `value`.
    pub fn add_lobby_filter(key: &str, value: &str) {
        FILTERS.with(|f| f.borrow_mut().push((key.to_string(), value.to_string())));
    }

    /// Starts a search with the filters added since the last one; read `searchStatus()` and `lobbies()`.
    pub fn find_lobbies() {
        let filters = FILTERS.with(|f| std::mem::take(&mut *f.borrow_mut()));
        with(|b| b.find_lobbies(&filters));
    }

    /// Starts joining a lobby by the id string `lobbies()` gave.
    pub fn join_lobby(id: &str) {
        if let Ok(id) = id.parse::<u64>() {
            with(|b| b.join_lobby(id));
        }
    }

    pub fn leave_lobby() {
        with(|b| b.leave_lobby());
    }

    /// `"none"`, `"creating"`, `"joining"`, `"in"` or `"failed"`.
    pub fn lobby_status() -> String {
        with(|b| b.lobby().status.as_str().to_string()).unwrap_or_else(|| "none".to_string())
    }

    /// The current lobby as JSON: `{status, id, owner, maxMembers, members: [{id, name}], data, error}`
    /// (`error` is Steam's reason when the status is `"failed"`).
    pub fn lobby() -> String {
        with(|b| lobby_json(&b.lobby())).unwrap_or_else(|| lobby_json(&Default::default()))
    }

    /// Sets a lobby data key (the owner only); searches filter on these. Steam takes a few seconds
    /// to publish a change to searches (seen: not found after 0.3 s, found after 3 s).
    pub fn set_lobby_data(key: &str, value: &str) -> bool {
        with(|b| b.set_lobby_data(key, value)).unwrap_or(false)
    }

    /// Opens or closes the lobby to new players (the owner only).
    pub fn set_lobby_joinable(joinable: bool) -> bool {
        with(|b| b.set_lobby_joinable(joinable)).unwrap_or(false)
    }

    /// `"idle"`, `"searching"`, `"done"` or `"failed"`.
    pub fn search_status() -> String {
        with(|b| b.search().status.as_str().to_string()).unwrap_or_else(|| "idle".to_string())
    }

    /// The last search's results as JSON: `[{id, owner, members, maxMembers, data}]`.
    pub fn lobbies() -> String {
        with(|b| lobbies_json(&b.search().results)).unwrap_or_else(|| "[]".to_string())
    }

    /// Sends a chat message to every player in the current lobby. You get it back as a `chat` event
    /// like everyone else. False when not in a lobby.
    pub fn send_lobby_message(text: &str) -> bool {
        with(|b| b.send_lobby_message(text)).unwrap_or(false)
    }

    /// Invites a friend (`userId`, a string) to the current lobby: their Steam shows the invite.
    pub fn invite_to_lobby(user_id: &str) -> bool {
        match user_id.parse::<u64>() {
            Ok(id) => with(|b| b.invite_to_lobby(id)).unwrap_or(false),
            Err(_) => false,
        }
    }

    /// Opens a Steam overlay dialog: `"Friends"`, `"Community"`, `"Players"`, `"Settings"`,
    /// `"Achievements"`, `"Stats"`. False when the overlay isn't running (it only is when Steam
    /// started the game).
    pub fn open_overlay(dialog: &str) -> bool {
        with(|b| b.open_overlay(dialog)).unwrap_or(false)
    }

    /// Opens the overlay's invite dialog for the current lobby.
    pub fn open_invite_dialog() -> bool {
        with(|b| b.open_invite_dialog()).unwrap_or(false)
    }

    pub fn is_overlay_enabled() -> bool {
        with(|b| b.overlay_enabled()).unwrap_or(false)
    }

    /// What happened since the last call, oldest first, as JSON: an array of objects with a `type`:
    /// `memberJoined`, `memberLeft` (with a `reason`), `lobbyData`, `chat`, `invited`, `joinRequested`,
    /// `connectRequested`, `overlay`. Each is delivered once.
    pub fn take_events() -> String {
        crate::steam_events::events_json(&crate::steam_events::take())
    }

    /// The lobby id the game was launched to join (`+connect_lobby <id>`, from an invite while the
    /// game wasn't running), "" for none.
    pub fn launch_lobby() -> String {
        id_text(crate::steam_events::launch_lobby())
    }

    /// The text the game was launched with from a friend's "Join Game" (`+connect <text>`: the
    /// friend's `connect` rich presence), "" for none.
    pub fn launch_connect() -> String {
        crate::steam_events::launch_connect()
    }

    /// Sends `score` (a whole number) to leaderboard `board`, which is made the first time
    /// (highest first, or lowest first with `ascending`: for times). With `keepBest` a worse score
    /// leaves the player's old one. Resolves with JSON `{ "changed", "rank", "previousRank" }`;
    /// rejects without Steam or when Steam refuses.
    #[promise]
    #[optional(keep_best = true, ascending = false)]
    pub fn upload_score(
        board: &str,
        score: f64,
        keep_best: bool,
        ascending: bool,
        resolve: Callback<(String,)>,
        reject: Callback<(String,)>,
    ) {
        let score = super::whole(score);
        let id = with(|b| b.upload_score(board, score, &[], keep_best, ascending)).flatten();
        crate::steam_scores::wait(id, resolve, reject);
    }

    /// `uploadScore` with up to 64 whole numbers kept with the entry (a lap's splits, the car
    /// used), which downloads give back as `details`.
    #[promise]
    #[optional(keep_best = true, ascending = false)]
    pub fn upload_score_with_details(
        board: &str,
        score: f64,
        details: &[f64],
        keep_best: bool,
        ascending: bool,
        resolve: Callback<(String,)>,
        reject: Callback<(String,)>,
    ) {
        let details: Vec<i32> = details
            .iter()
            .take(super::MAX_DETAILS)
            .map(|d| super::whole(*d))
            .collect();
        let score = super::whole(score);
        let id = with(|b| b.upload_score(board, score, &details, keep_best, ascending)).flatten();
        crate::steam_scores::wait(id, resolve, reject);
    }

    /// Attaches the player's Steam Cloud file `name` (a replay, a ghost) to their entry on
    /// `board`, shared so others can fetch it: a download's entries name it in `file`. Resolves
    /// with `{}`.
    #[promise]
    pub fn attach_score_file(
        board: &str,
        name: &str,
        resolve: Callback<(String,)>,
        reject: Callback<(String,)>,
    ) {
        let id = with(|b| b.attach_score_file(board, name)).flatten();
        crate::steam_scores::wait(id, resolve, reject);
    }

    /// Downloads the file an entry has attached (its `file`); resolves with its text.
    #[promise]
    pub fn download_score_file(
        file: &str,
        resolve: Callback<(String,)>,
        reject: Callback<(String,)>,
    ) {
        let id = file
            .parse::<u64>()
            .ok()
            .filter(|f| *f != 0)
            .and_then(|f| with(|b| b.download_file(f)).flatten());
        crate::steam_scores::wait(id, resolve, reject);
    }

    /// Publishes a Workshop item (`item` "" for a new one, else the id of one to update) with
    /// `title`, `description`, the files of `folder`, the picture `preview`, `visibility`
    /// (`public`, `friends`, `private`, `unlisted`) and a change `note`; empty fields stay as they
    /// are. Resolves with `{ "id", "needsAgreement" }` (the player must accept the Workshop's
    /// agreement before others see it: `openOverlay` can show it).
    #[promise]
    #[optional(description, folder, preview, visibility, note)]
    #[allow(clippy::too_many_arguments)] // a script call with options; a struct can't cross it
    pub fn publish_workshop_item(
        item: &str,
        title: &str,
        description: &str,
        folder: &str,
        preview: &str,
        visibility: &str,
        note: &str,
        resolve: Callback<(String,)>,
        reject: Callback<(String,)>,
    ) {
        let update = super::ItemUpdate {
            title: title.to_owned(),
            description: description.to_owned(),
            folder: folder.to_owned(),
            preview: preview.to_owned(),
            visibility: visibility.to_owned(),
            note: note.to_owned(),
        };
        let item = item.parse::<u64>().ok().filter(|i| *i != 0);
        let id = with(|b| b.publish_item(item, &update)).flatten();
        crate::steam_scores::wait(id, resolve, reject);
    }

    /// How far a Workshop upload has got, 0 to 1 (1 when nothing is uploading).
    pub fn publish_progress() -> f64 {
        match with(|b| b.publish_progress()).flatten() {
            Some((done, total)) if total > 0 => done as f64 / total as f64,
            _ => 1.0,
        }
    }

    /// Subscribes the player to Workshop item `item` from inside the game (Steam downloads it;
    /// `workshopItems` lists it once it has). Resolves with `{}`.
    #[promise]
    pub fn subscribe_workshop_item(
        item: &str,
        resolve: Callback<(String,)>,
        reject: Callback<(String,)>,
    ) {
        let id = item
            .parse::<u64>()
            .ok()
            .and_then(|i| with(|b| b.subscribe_item(i, true)).flatten());
        crate::steam_scores::wait(id, resolve, reject);
    }

    /// Unsubscribes the player from Workshop item `item` (Steam removes its files).
    #[promise]
    pub fn unsubscribe_workshop_item(
        item: &str,
        resolve: Callback<(String,)>,
        reject: Callback<(String,)>,
    ) {
        let id = item
            .parse::<u64>()
            .ok()
            .and_then(|i| with(|b| b.subscribe_item(i, false)).flatten());
        crate::steam_scores::wait(id, resolve, reject);
    }

    /// Downloads entries of leaderboard `board`: `range` `"global"` (the default: ranks `start` to
    /// `end`, from 1), `"aroundUser"` (`start` to `end` places around the player, such as -4 to 5)
    /// or `"friends"`. Resolves with a JSON array of `{ "rank", "score", "userId", "name" }`.
    #[promise]
    #[optional(range, start = 1, end = 10)]
    pub fn download_scores(
        board: &str,
        range: &str,
        start: f64,
        end: f64,
        resolve: Callback<(String,)>,
        reject: Callback<(String,)>,
    ) {
        let range = ScoreRange::parse(range);
        let id = with(|b| b.download_scores(board, range, start as i32, end as i32)).flatten();
        crate::steam_scores::wait(id, resolve, reject);
    }

    /// Whether Steam Cloud is on for the player and the game (files still save locally when it
    /// isn't, and sync once it is).
    #[property]
    pub fn cloud_enabled() -> bool {
        with(|b| b.cloud_enabled()).unwrap_or(false)
    }

    /// Writes a text file to the game's Steam Cloud (a save, settings): Steam keeps it on disk and
    /// syncs it to the player's other machines.
    pub fn cloud_write(name: &str, text: &str) -> bool {
        with(|b| b.cloud_write(name, text.as_bytes())).unwrap_or(false)
    }

    /// Writes a file of bytes (a `Uint8Array`: a picture, a packed replay) to Steam Cloud.
    pub fn cloud_write_bytes(name: &str, data: &[u8]) -> bool {
        with(|b| b.cloud_write(name, data)).unwrap_or(false)
    }

    /// A cloud file's bytes (empty when there is none).
    pub fn cloud_read_bytes(name: &str) -> Vec<u8> {
        with(|b| b.cloud_read(name)).flatten().unwrap_or_default()
    }

    /// A cloud file's text ("" when there is none).
    pub fn cloud_read(name: &str) -> String {
        with(|b| b.cloud_read(name))
            .flatten()
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default()
    }

    pub fn cloud_exists(name: &str) -> bool {
        with(|b| b.cloud_files().iter().any(|(n, _)| n == name)).unwrap_or(false)
    }

    pub fn cloud_delete(name: &str) -> bool {
        with(|b| b.cloud_delete(name)).unwrap_or(false)
    }

    /// The game's cloud files as JSON: `[{ "name", "size" }]`.
    pub fn cloud_files() -> String {
        crate::steam_scores::files_json(&with(|b| b.cloud_files()).unwrap_or_default())
    }

    /// The Steam Workshop items the player is subscribed to, as JSON: `[{ "id", "folder",
    /// "size", "updated", "installed", "needsUpdate", "downloading" }]`. An installed item's
    /// files are in `folder` (mods, levels, skins: what a game does with them is its own).
    pub fn workshop_items() -> String {
        crate::steam_scores::workshop_json(&with(|b| b.workshop_items()).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::steam_api as steam;
    use super::*;

    fn with_memory() {
        install(Some(Box::new(MemoryBackend::new())));
    }

    // M8-STM-01
    #[test]
    fn without_a_backend_every_call_is_a_harmless_no_op() {
        install(None);
        assert!(!steam::is_available());
        assert_eq!(steam::app_id(), 0.0);
        assert!(!steam::unlock_achievement("ACH_WIN"));
        assert!(!steam::is_achievement_unlocked("ACH_WIN"));
        assert_eq!(steam::lobby_status(), "none");
        assert_eq!(steam::search_status(), "idle");
        assert_eq!(steam::lobbies(), "[]");
    }

    // M8-STM-02
    #[test]
    fn app_id_user_and_rich_presence_reach_the_backend() {
        with_memory();
        assert!(steam::is_available());
        assert_eq!(steam::app_id(), 1.0);
        assert_eq!(steam::user_id(), MEMORY_USER.to_string());
        assert!(steam::set_rich_presence("status", "In the menu"));
        steam::clear_rich_presence();
    }

    // M8-STM-03
    #[test]
    fn unlocking_an_achievement_stores_it_and_clearing_locks_it() {
        with_memory();
        assert!(!steam::is_achievement_unlocked("ACH_WIN"));
        assert!(steam::unlock_achievement("ACH_WIN"));
        assert!(steam::is_achievement_unlocked("ACH_WIN"));
        assert!(steam::clear_achievement("ACH_WIN"));
        assert!(!steam::is_achievement_unlocked("ACH_WIN"));
        assert!(steam::set_stat("kills", 7.0));
        assert_eq!(steam::get_stat("kills"), 7.0);
        assert_eq!(steam::get_stat("unknown"), 0.0);
    }

    // M8-STM-04
    #[test]
    fn a_created_lobby_can_be_found_by_data_and_joined() {
        with_memory();
        steam::create_lobby("public", 4.0);
        assert_eq!(steam::lobby_status(), "in");
        assert!(steam::set_lobby_data("mode", "ctf"));

        steam::add_lobby_filter("mode", "deathmatch");
        steam::find_lobbies();
        assert_eq!(steam::search_status(), "done");
        assert_eq!(steam::lobbies(), "[]");

        steam::add_lobby_filter("mode", "ctf");
        steam::find_lobbies();
        let found: Value = serde_json::from_str(&steam::lobbies()).unwrap();
        let id = found[0]["id"].as_str().unwrap().to_string();
        assert_eq!(found[0]["data"]["mode"], "ctf");

        // Joining the lobby you are already in just keeps you there.
        steam::join_lobby(&id);
        let lobby: Value = serde_json::from_str(&steam::lobby()).unwrap();
        assert_eq!(lobby["status"], "in");
        assert_eq!(lobby["id"], id.as_str());
        assert_eq!(lobby["data"]["mode"], "ctf");
    }

    // M8-STM-24
    #[test]
    fn chat_events_invites_and_launch_arguments_reach_the_script_api() {
        crate::steam_events::reset();
        with_memory();
        assert!(!steam::send_lobby_message("hi"), "not in a lobby");
        steam::create_lobby("public", 4.0);
        assert!(steam::send_lobby_message("hi"));
        assert!(!steam::send_lobby_message(""), "nothing to say");
        pump();
        let events: Value = serde_json::from_str(&steam::take_events()).unwrap();
        assert_eq!(events[0]["type"], "chat");
        assert_eq!(events[0]["text"], "hi");
        assert_eq!(events[0]["name"], "Player");
        assert_eq!(steam::take_events(), "[]", "taken once");

        assert!(!steam::invite_to_lobby("not an id"));
        assert!(!steam::invite_to_lobby("999"), "Steam does not know them");
        assert!(!steam::open_overlay("Friends") && !steam::is_overlay_enabled());

        crate::steam_events::set_launch(Some(109775), Some("room42".into()));
        assert_eq!(steam::launch_lobby(), "109775");
        assert_eq!(steam::launch_connect(), "room42");
        crate::steam_events::reset();
        assert_eq!(steam::launch_lobby(), "");

        // With no backend all of it is a no-op.
        install(None);
        assert!(!steam::send_lobby_message("hi") && !steam::open_invite_dialog());
        assert_eq!(steam::take_events(), "[]");
    }

    // M8-STM-05
    #[test]
    fn joining_an_unknown_lobby_fails_with_a_reason() {
        with_memory();
        steam::join_lobby("12345");
        assert_eq!(steam::lobby_status(), "failed");
        let lobby: Value = serde_json::from_str(&steam::lobby()).unwrap();
        assert_eq!(lobby["error"], "the lobby is gone");
        // Not a number: nothing is asked of Steam.
        steam::join_lobby("not-an-id");
        assert_eq!(steam::lobby_status(), "failed");
    }

    use ts_api::Callback;

    /// A promise's outcome: `Ok(json)` or `Err(why)`, once settled.
    type Outcome = std::rc::Rc<RefCell<Option<Result<String, String>>>>;

    fn promise() -> (Outcome, Callback<(String,)>, Callback<(String,)>) {
        let out: Outcome = Default::default();
        let (a, b) = (out.clone(), out.clone());
        (
            out,
            Callback::from_fn(move |(v,): (String,)| *a.borrow_mut() = Some(Ok(v))),
            Callback::from_fn(move |(e,): (String,)| *b.borrow_mut() = Some(Err(e))),
        )
    }

    fn upload(board: &str, score: f64, keep_best: bool) -> Value {
        let (out, resolve, reject) = promise();
        steam::upload_score(board, score, keep_best, false, resolve, reject);
        assert!(out.borrow().is_none(), "answered later, like Steam");
        pump();
        let json = out.borrow().clone().expect("settled").expect("uploaded");
        serde_json::from_str(&json).unwrap()
    }

    fn download(board: &str, range: &str, start: f64, end: f64) -> Result<Value, String> {
        let (out, resolve, reject) = promise();
        steam::download_scores(board, range, start, end, resolve, reject);
        pump();
        let r = out.borrow().clone().expect("settled");
        r.map(|json| serde_json::from_str(&json).unwrap())
    }

    // M11-STM-01
    #[test]
    fn scores_rank_keep_the_best_and_download_by_range() {
        let world = MemoryWorld::new();
        install(Some(Box::new(MemoryBackend::in_world(
            world.clone(),
            MEMORY_USER,
            "Ada",
        ))));
        // Two rivals already on the board (their own backends, the same "Steam").
        for (id, name, score) in [(201, "Bob", 900), (202, "Cy", 300)] {
            let mut rival = MemoryBackend::in_world(world.clone(), id, name);
            rival.upload_score("arena", score, &[], true, false);
        }
        let first = upload("arena", 500.0, true);
        assert_eq!(first["changed"], true);
        assert_eq!(
            (first["rank"].clone(), first["previousRank"].clone()),
            (json!(2), json!(0))
        );
        let worse = upload("arena", 400.0, true);
        assert_eq!(worse["changed"], false, "keepBest leaves the better score");
        let forced = upload("arena", 950.4, false);
        assert_eq!(
            (forced["rank"].clone(), forced["previousRank"].clone()),
            (json!(1), json!(2))
        );

        let top = download("arena", "", 1.0, 2.0).unwrap();
        assert_eq!(top.as_array().unwrap().len(), 2);
        assert_eq!(top[0]["name"], "Ada");
        assert_eq!(top[0]["score"], 950, "whole numbers");
        assert_eq!(top[0]["userId"], MEMORY_USER.to_string());
        assert_eq!(top[1]["name"], "Bob");
        let around = download("arena", "aroundUser", 0.0, 1.0).unwrap();
        assert_eq!(around[0]["rank"], 1);
        assert_eq!(around[1]["name"], "Bob");
        assert_eq!(
            download("arena", "friends", 0.0, 0.0)
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert!(download("nowhere", "", 1.0, 10.0).is_err());

        // Without Steam the promise rejects at once.
        install(None);
        let (out, resolve, reject) = promise();
        steam::upload_score("arena", 1.0, true, false, resolve, reject);
        assert_eq!(
            *out.borrow(),
            Some(Err("Steam is not available".to_string()))
        );
    }

    // M11-STM-02
    #[test]
    fn cloud_files_write_read_list_and_delete() {
        with_memory();
        assert!(steam::cloud_enabled());
        assert!(!steam::cloud_exists("save1.json"));
        assert_eq!(steam::cloud_read("save1.json"), "");
        assert!(steam::cloud_write("save1.json", "{\"level\":3}"));
        assert!(steam::cloud_exists("save1.json"));
        assert_eq!(steam::cloud_read("save1.json"), "{\"level\":3}");
        let files: Value = serde_json::from_str(&steam::cloud_files()).unwrap();
        assert_eq!(files, json!([{ "name": "save1.json", "size": 11 }]));
        assert!(steam::cloud_delete("save1.json"));
        assert!(!steam::cloud_delete("save1.json"));
        assert_eq!(steam::cloud_files(), "[]");
        install(None);
        assert!(!steam::cloud_enabled() && !steam::cloud_write("a", "b"));
    }

    // M11-STM-04
    #[test]
    fn workshop_items_list_where_they_are_installed() {
        let mut m = MemoryBackend::new();
        m.workshop = vec![
            WorkshopItem {
                id: 2001234567890,
                folder: "C:/Steam/workshop/content/480/2001234567890".into(),
                size: 4096,
                updated: 1_700_000_000,
                state: 1 | 4,
            },
            WorkshopItem {
                id: 2009,
                folder: String::new(),
                size: 0,
                updated: 0,
                state: 1 | 16,
            },
        ];
        install(Some(Box::new(m)));
        let items: Value = serde_json::from_str(&steam::workshop_items()).unwrap();
        assert_eq!(items[0]["id"], "2001234567890", "ids as strings");
        assert_eq!(items[0]["installed"], true);
        assert_eq!(
            items[0]["folder"],
            "C:/Steam/workshop/content/480/2001234567890"
        );
        assert_eq!(items[1]["installed"], false);
        assert_eq!(items[1]["downloading"], true);
        install(None);
        assert_eq!(steam::workshop_items(), "[]");
    }

    /// Starts a promise call `f(resolve, reject)` and settles it with a pump.
    fn settle(f: impl FnOnce(Callback<(String,)>, Callback<(String,)>)) -> Result<String, String> {
        let (out, resolve, reject) = promise();
        f(resolve, reject);
        pump();
        out.borrow().clone().expect("settled")
    }

    // M11-STM-05
    #[test]
    fn entries_keep_their_details_and_an_attached_replay_others_can_download() {
        let world = MemoryWorld::new();
        install(Some(Box::new(MemoryBackend::in_world(
            world.clone(),
            MEMORY_USER,
            "Ada",
        ))));
        let up = settle(|ok, no| {
            steam::upload_score_with_details("laps", 61.0, &[20.0, 19.6, 21.4], true, true, ok, no)
        })
        .unwrap();
        assert!(up.contains("\"changed\":true"));
        // Bytes in the cloud come back as they were.
        assert!(steam::cloud_write_bytes("thumb.bin", &[1, 2, 3, 250]));
        assert_eq!(steam::cloud_read_bytes("thumb.bin"), [1, 2, 3, 250]);
        assert_eq!(steam::cloud_read_bytes("missing"), Vec::<u8>::new());
        // A replay in the cloud, attached to the entry.
        assert!(steam::cloud_write("replay.txt", "L1 R2 L3"));
        assert_eq!(
            settle(|ok, no| steam::attach_score_file("laps", "replay.txt", ok, no)),
            Ok("{}".to_string())
        );
        assert!(
            settle(|ok, no| steam::attach_score_file("laps", "nothing.bin", ok, no)).is_err(),
            "a missing file"
        );
        // Another player sees the details and fetches the replay.
        install(Some(Box::new(MemoryBackend::in_world(world, 301, "Bo"))));
        let top = download("laps", "", 1.0, 5.0).unwrap();
        assert_eq!(top[0]["details"], json!([20, 20, 21]), "whole numbers");
        let file = top[0]["file"].as_str().unwrap().to_owned();
        assert!(!file.is_empty());
        let replay = settle(|ok, no| steam::download_score_file(&file, ok, no));
        assert_eq!(replay, Ok("L1 R2 L3".to_string()));
        assert!(settle(|ok, no| steam::download_score_file("0", ok, no)).is_err());
        install(None);
    }

    // M11-STM-06
    #[test]
    fn a_workshop_item_is_published_updated_by_its_author_and_subscribed_from_the_game() {
        let world = MemoryWorld::new();
        install(Some(Box::new(MemoryBackend::in_world(
            world.clone(),
            MEMORY_USER,
            "Ada",
        ))));
        let made = settle(|ok, no| {
            steam::publish_workshop_item(
                "",
                "Tall ships",
                "Twelve new ships",
                "C:/mods/ships",
                "C:/mods/ships/preview.png",
                "public",
                "first",
                ok,
                no,
            )
        })
        .unwrap();
        let made: Value = serde_json::from_str(&made).unwrap();
        let id = made["id"].as_str().unwrap().to_owned();
        assert_eq!(made["needsAgreement"], false);
        // An update changes what it is given and keeps the rest.
        let again = settle(|ok, no| {
            steam::publish_workshop_item(&id, "Tall ships II", "", "", "", "", "fixes", ok, no)
        });
        assert!(again.is_ok());
        let (item, author) = world.item(id.parse().unwrap()).unwrap();
        assert_eq!(
            (
                item.title.as_str(),
                item.description.as_str(),
                item.note.as_str()
            ),
            ("Tall ships II", "Twelve new ships", "fixes")
        );
        assert_eq!(author, MEMORY_USER);
        assert_eq!(steam::publish_progress(), 1.0, "nothing uploading");
        // Someone else subscribes from their game; it shows among their items; they can't update it.
        install(Some(Box::new(MemoryBackend::in_world(world, 302, "Cy"))));
        assert!(
            settle(|ok, no| {
                steam::publish_workshop_item(&id, "Mine now", "", "", "", "", "", ok, no)
            })
            .is_err()
        );
        assert_eq!(
            settle(|ok, no| steam::subscribe_workshop_item(&id, ok, no)),
            Ok("{}".to_string())
        );
        let items: Value = serde_json::from_str(&steam::workshop_items()).unwrap();
        assert_eq!(items[0]["id"], id);
        assert_eq!(items[0]["folder"], "C:/mods/ships");
        assert!(settle(|ok, no| steam::unsubscribe_workshop_item(&id, ok, no)).is_ok());
        assert_eq!(steam::workshop_items(), "[]");
        assert!(settle(|ok, no| steam::subscribe_workshop_item("99", ok, no)).is_err());
        install(None);
    }
}

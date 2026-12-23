// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The real Steam backend of the script `Steam` namespace
//! (`platypus_engine_api::steam`): initialising with an app id (so Steam shows the game as running
//! and achievements and lobbies work), rich presence, achievements and stats, and matchmaking
//! lobbies. The Steam library is loaded at run time (`api.rs`), on Windows, Linux and macOS alike:
//! a program without it starts, and [`install`] just returns why Steam is off.
//!
//! The host calls [`install`] at start with the game's app id and
//! `platypus_engine_api::steam::pump` each frame. Steam must be running on the same user.
//!
//! A game opts in with `"steam": { "appId": N }` in `project.json`. There is no default id: using
//! another game's would put lobbies and searches among that game's real players.

mod api;
mod events;
#[cfg(test)]
mod fake_wire;
mod hub;
mod scores;
mod sockets;
mod transport;

pub use api::{LIBRARY_NAME, library_candidates};
pub use hub::{Hub, current as current_hub};
pub use sockets::{RealWire, Wire};
pub use transport::{MAX_MESSAGE, SteamTransport};

use api::{Api, LOBBY_CREATED, LOBBY_ENTER, LOBBY_MATCH_LIST, Polled};
use events::Raw;
use platypus_engine_api::steam::{
    Answer, Backend, Event, LobbyInfo, LobbyKind, LobbyState, LobbyStatus, Member, ScoreRange,
    SearchState, SearchStatus, install as install_backend,
};
use platypus_engine_api::steam_events::emit;
use std::path::PathBuf;
use std::rc::Rc;

/// What an asynchronous Steam call was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    Create,
    Join,
    Search,
}

impl Pending {
    fn callback(self) -> i32 {
        match self {
            Pending::Create => LOBBY_CREATED,
            Pending::Join => LOBBY_ENTER,
            Pending::Search => LOBBY_MATCH_LIST,
        }
    }
}

pub struct SteamBackend {
    api: Rc<Hub>,
    app_id: u32,
    pending: Vec<(u64, Pending)>,
    lobby: LobbyState,
    search: SearchState,
    /// Leaderboard requests (`scores.rs`).
    scores: scores::Scores,
    /// `PLATYPUS_STEAM_TRACE=1`: print every callback Steam sends (for finding out what it does).
    trace: bool,
}

/// Loads the Steam library and connects to the running Steam client as `app_id`.
///
/// `search` are folders to look for the library in after the program's own (the game's `steam/`
/// folder and the game folder).
pub fn connect(app_id: u32, search: &[PathBuf]) -> Result<SteamBackend, String> {
    // Steam reads the app id from the environment. Nothing else reads or writes the environment
    // concurrently here: this runs once at start-up, before the game's threads.
    unsafe {
        std::env::set_var("SteamAppId", app_id.to_string());
        std::env::set_var("SteamGameId", app_id.to_string());
    }
    let api = Rc::new(Hub::new(Api::load(search)?));
    hub::set_current(Some(api.clone()));
    Ok(SteamBackend {
        api,
        app_id,
        pending: Vec::new(),
        lobby: LobbyState::default(),
        search: SearchState::default(),
        scores: scores::Scores::for_app(app_id),
        trace: std::env::var_os("PLATYPUS_STEAM_TRACE").is_some_and(|v| v != "0"),
    })
}

/// Drops the connection: the script API goes back to no-ops and the library is shut down once the
/// last user of it (a Steam transport still running) lets go.
pub fn shutdown() {
    hub::set_current(None);
    install_backend(None);
}

/// Connects as `app_id` and installs it as the script API's backend.
/// On failure (no Steam library, Steam not running, no licence for the id) nothing is installed
/// and the reason returns.
pub fn install(app_id: u32, search: &[PathBuf]) -> Result<u32, String> {
    let backend = connect(app_id, search)?;
    install_backend(Some(Box::new(backend)));
    Ok(app_id)
}

/// Steam's lobby type number.
fn lobby_type(kind: LobbyKind) -> i32 {
    match kind {
        LobbyKind::Private => 0,
        LobbyKind::FriendsOnly => 1,
        LobbyKind::Public => 2,
        LobbyKind::Invisible => 3,
    }
}

impl SteamBackend {
    /// Reads the lobby the player is in from Steam (members, owner, data).
    fn refresh_lobby(&mut self) {
        if self.lobby.status != LobbyStatus::In {
            return;
        }
        let id = self.lobby.id;
        self.lobby.owner = self.api.lobby_owner(id);
        self.lobby.max_members = self.api.member_limit(id);
        self.lobby.members = self
            .api
            .members(id)
            .into_iter()
            .map(|m| Member {
                id: m,
                name: self.api.friend_name(m),
            })
            .collect();
        self.lobby.data = self.api.lobby_data(id);
    }

    fn entered(&mut self, id: u64) {
        self.lobby = LobbyState {
            status: LobbyStatus::In,
            id,
            ..Default::default()
        };
        self.refresh_lobby();
    }

    fn failed(&mut self, error: String) {
        self.lobby = LobbyState {
            status: LobbyStatus::Failed,
            error,
            ..Default::default()
        };
    }

    fn finish(&mut self, what: Pending, result: Option<Vec<u8>>) {
        match what {
            Pending::Create | Pending::Join => {
                let decoded = match (what, result) {
                    (_, None) => Err("the request to Steam failed".to_string()),
                    (Pending::Create, Some(b)) => api::lobby_created(&b),
                    (_, Some(b)) => api::lobby_enter(&b),
                };
                match decoded {
                    Ok(id) => self.entered(id),
                    Err(e) => self.failed(e),
                }
            }
            Pending::Search => {
                let count = result.as_deref().and_then(api::lobby_match_count);
                self.search = match count {
                    Some(count) => SearchState {
                        status: SearchStatus::Done,
                        results: self
                            .api
                            .found_lobbies(count)
                            .into_iter()
                            .map(|id| LobbyInfo {
                                id,
                                owner: self.api.lobby_owner(id),
                                members: self.api.member_count(id),
                                max_members: self.api.member_limit(id),
                                data: self.api.lobby_data(id),
                            })
                            .collect(),
                    },
                    None => SearchState {
                        status: SearchStatus::Failed,
                        results: Vec::new(),
                    },
                };
            }
        }
    }
}

impl Backend for SteamBackend {
    fn available(&self) -> bool {
        true
    }

    fn app_id(&self) -> u32 {
        self.app_id
    }

    fn user_name(&self) -> String {
        self.api.user_name()
    }

    fn user_id(&self) -> u64 {
        self.api.user_id()
    }

    fn set_rich_presence(&mut self, key: &str, value: Option<&str>) -> bool {
        self.api.set_rich_presence(key, value)
    }

    fn clear_rich_presence(&mut self) {
        self.api.clear_rich_presence();
    }

    fn achievement(&mut self, name: &str) -> Option<bool> {
        self.api.achievement(name)
    }

    fn set_achievement(&mut self, name: &str, unlocked: bool) -> bool {
        self.api.set_achievement(name, unlocked)
    }

    fn stat(&mut self, name: &str) -> Option<f64> {
        self.api.stat(name)
    }

    fn set_stat(&mut self, name: &str, value: f64) -> bool {
        self.api.set_stat(name, value)
    }

    fn store_stats(&mut self) -> bool {
        self.api.store_stats()
    }

    fn create_lobby(&mut self, kind: LobbyKind, max_members: u32) {
        self.lobby = LobbyState {
            status: LobbyStatus::Creating,
            ..Default::default()
        };
        let call = self
            .api
            .create_lobby(lobby_type(kind), max_members.min(250) as i32);
        self.pending.push((call, Pending::Create));
    }

    fn find_lobbies(&mut self, filters: &[(String, String)]) {
        self.search = SearchState {
            status: SearchStatus::Searching,
            results: Vec::new(),
        };
        let call = self.api.request_lobby_list(filters);
        self.pending.push((call, Pending::Search));
    }

    fn join_lobby(&mut self, id: u64) {
        self.lobby = LobbyState {
            status: LobbyStatus::Joining,
            id,
            ..Default::default()
        };
        let call = self.api.join_lobby(id);
        self.pending.push((call, Pending::Join));
    }

    fn leave_lobby(&mut self) {
        if self.lobby.status == LobbyStatus::In {
            self.api.leave_lobby(self.lobby.id);
        }
        self.lobby = LobbyState::default();
    }

    fn set_lobby_data(&mut self, key: &str, value: &str) -> bool {
        if self.lobby.status != LobbyStatus::In {
            return false;
        }
        let ok = self.api.set_lobby_data(self.lobby.id, key, value);
        if ok {
            self.lobby.data.insert(key.to_string(), value.to_string());
        }
        ok
    }

    fn set_lobby_joinable(&mut self, joinable: bool) -> bool {
        self.lobby.status == LobbyStatus::In && self.api.set_joinable(self.lobby.id, joinable)
    }

    fn lobby(&self) -> LobbyState {
        self.lobby.clone()
    }

    fn search(&self) -> SearchState {
        self.search.clone()
    }

    fn send_lobby_message(&mut self, text: &str) -> bool {
        self.lobby.status == LobbyStatus::In
            && !text.is_empty()
            && self.api.send_lobby_chat(self.lobby.id, text)
    }

    fn invite_to_lobby(&mut self, user: u64) -> bool {
        self.lobby.status == LobbyStatus::In && self.api.invite_user(self.lobby.id, user)
    }

    fn open_overlay(&mut self, dialog: &str) -> bool {
        self.api.open_overlay(dialog)
    }

    fn open_invite_dialog(&mut self) -> bool {
        self.lobby.status == LobbyStatus::In && self.api.open_invite_dialog(self.lobby.id)
    }

    fn overlay_enabled(&self) -> bool {
        self.api.overlay_enabled()
    }

    fn upload_score(
        &mut self,
        board: &str,
        score: i32,
        details: &[i32],
        keep_best: bool,
        ascending: bool,
    ) -> Option<u64> {
        self.scores
            .upload(&self.api, board, score, details, keep_best, ascending)
    }

    fn download_scores(
        &mut self,
        board: &str,
        range: ScoreRange,
        start: i32,
        end: i32,
    ) -> Option<u64> {
        self.scores.download(&self.api, board, range, start, end)
    }

    fn take_answers(&mut self) -> Vec<(u64, Result<Answer, String>)> {
        self.scores.take()
    }

    fn attach_score_file(&mut self, board: &str, name: &str) -> Option<u64> {
        self.scores.attach(&self.api, board, name)
    }

    fn download_file(&mut self, file: u64) -> Option<u64> {
        self.scores.download_file(&self.api, file)
    }

    fn publish_item(
        &mut self,
        item: Option<u64>,
        update: &platypus_engine_api::steam::ItemUpdate,
    ) -> Option<u64> {
        self.scores.publish(&self.api, item, update)
    }

    fn publish_progress(&mut self) -> Option<(u64, u64)> {
        self.scores.progress(&self.api)
    }

    fn subscribe_item(&mut self, item: u64, on: bool) -> Option<u64> {
        self.scores.subscribe(&self.api, item, on)
    }

    fn cloud_enabled(&self) -> bool {
        scores::cloud::enabled(&self.api)
    }

    fn cloud_write(&mut self, name: &str, data: &[u8]) -> bool {
        scores::cloud::write(&self.api, name, data)
    }

    fn cloud_read(&mut self, name: &str) -> Option<Vec<u8>> {
        scores::cloud::read(&self.api, name)
    }

    fn cloud_delete(&mut self, name: &str) -> bool {
        scores::cloud::delete(&self.api, name)
    }

    fn cloud_files(&self) -> Vec<(String, u64)> {
        scores::cloud::files(&self.api)
    }

    fn workshop_items(&mut self) -> Vec<platypus_engine_api::steam::WorkshopItem> {
        scores::workshop::items(&self.api)
    }

    fn pump(&mut self) {
        self.api.pump();
        for polled in self.api.take_lobby_events() {
            match polled {
                Polled::Call { handle, id, result }
                    if self
                        .scores
                        .finished(&self.api, handle, id, result.as_deref()) => {}
                Polled::Call { handle, id, result } => {
                    // A call counts only for the kind of result it was started for.
                    if let Some(at) = self
                        .pending
                        .iter()
                        .position(|(c, what)| *c == handle && what.callback() == id)
                    {
                        let (_, what) = self.pending.remove(at);
                        self.finish(what, result);
                    }
                }
                Polled::Callback { id, data } => {
                    if self.trace {
                        eprintln!(
                            "steam callback {id}: {} bytes {:02x?}",
                            data.len(),
                            &data[..data.len().min(40)]
                        );
                    }
                    if let Some(raw) = events::decode(id, &data) {
                        self.on_callback(raw);
                    }
                }
            }
        }
        self.refresh_lobby();
    }
}

impl SteamBackend {
    /// Turns a callback into the event the script reads. Lobby callbacks only count for the
    /// lobby the player is in: Steam also sends them for the lobbies a search found.
    fn on_callback(&mut self, raw: Raw) {
        let in_lobby = |lobby: u64, me: &SteamBackend| {
            me.lobby.id == lobby && me.lobby.status == LobbyStatus::In
        };
        match raw {
            Raw::Invite { from, lobby } => emit(Event::Invited { from, lobby }),
            Raw::JoinRequested { lobby, friend } => emit(Event::JoinRequested { lobby, friend }),
            Raw::ConnectRequested { friend, connect } => {
                emit(Event::ConnectRequested { friend, connect })
            }
            Raw::Overlay { active } => emit(Event::Overlay { active }),
            Raw::DataUpdate {
                lobby,
                member,
                success,
            } if success && in_lobby(lobby, self) => emit(Event::LobbyData {
                lobby,
                // Steam says the lobby itself by its own id as the member.
                member: if member == lobby { 0 } else { member },
            }),
            Raw::ChatMsg { lobby, chat_id, .. } if in_lobby(lobby, self) => {
                if let Some((user, text)) = self.api.chat_entry(lobby, chat_id) {
                    let name = self.api.friend_name(user);
                    emit(Event::Chat {
                        lobby,
                        user,
                        name,
                        text,
                    });
                }
            }
            Raw::ChatUpdate { lobby, user, state } if in_lobby(lobby, self) => {
                let name = self.api.friend_name(user);
                if state & events::MEMBER_ENTERED != 0 {
                    // The player is not told about their own arrival: they asked for it.
                    if user != self.api.user_id() {
                        emit(Event::MemberJoined { lobby, user, name });
                    }
                } else {
                    let reason = events::left_reason(state);
                    emit(Event::MemberLeft {
                        lobby,
                        user,
                        name,
                        reason,
                    });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // M8-STM-07
    #[test]
    fn lobby_kinds_map_to_steams_lobby_type_numbers() {
        assert_eq!(lobby_type(LobbyKind::Private), 0);
        assert_eq!(lobby_type(LobbyKind::FriendsOnly), 1);
        assert_eq!(lobby_type(LobbyKind::Public), 2);
        assert_eq!(lobby_type(LobbyKind::Invisible), 3);
    }

    // M8-STM-12
    #[test]
    fn each_pending_call_expects_its_own_result_type() {
        assert_eq!(Pending::Create.callback(), 513);
        assert_eq!(Pending::Join.callback(), 504);
        assert_eq!(Pending::Search.callback(), 510);
    }

    // M8-STM-08: runs only with the Steam client up, its library beside the test program or on the
    // loader's path, and your own app id in `PLATYPUS_STEAM_APP_ID`
    // (`cargo test -p platypus_steam -- --ignored`); without the variable it does nothing.
    #[test]
    #[ignore = "needs the Steam client, its library and PLATYPUS_STEAM_APP_ID"]
    fn connecting_reports_the_app_and_user() {
        let Some(id) = std::env::var("PLATYPUS_STEAM_APP_ID")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
        else {
            return;
        };
        let b = connect(id, &[]).expect("Steam is running and its library is found");
        assert_eq!(b.app_id(), id);
        assert_ne!(b.user_id(), 0);
    }

    /// Pumps `b` for up to `ms` milliseconds, or until `done` is true; returns the events.
    fn pump_until(
        b: &mut SteamBackend,
        ms: u64,
        mut done: impl FnMut(&SteamBackend, &[Event]) -> bool,
    ) -> Vec<Event> {
        let start = std::time::Instant::now();
        let mut all = Vec::new();
        while start.elapsed() < std::time::Duration::from_millis(ms) {
            b.pump();
            all.extend(platypus_engine_api::steam_events::take());
            if done(b, &all) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        all
    }

    // M8-STM-26: against the real Steam client, a private lobby of one: its own chat message comes
    // back as an event, a data change is announced, and leaving is quiet. Needs the Steam client, its
    // library on the path and `PLATYPUS_STEAM_APP_ID` (a test app such as Valve's 480).
    #[test]
    #[ignore = "needs the Steam client, its library and PLATYPUS_STEAM_APP_ID"]
    fn a_private_lobby_of_one_reports_its_own_chat_and_data_changes() {
        let Some(id) = std::env::var("PLATYPUS_STEAM_APP_ID")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
        else {
            return;
        };
        let mut b = connect(id, &[]).expect("Steam is running and its library is found");
        println!("overlay enabled: {}", b.overlay_enabled());
        b.create_lobby(LobbyKind::Private, 2);
        pump_until(&mut b, 8000, |b, _| b.lobby.status == LobbyStatus::In);
        assert_eq!(b.lobby.status, LobbyStatus::In, "{}", b.lobby.error);
        let lobby = b.lobby.id;

        assert!(b.set_lobby_data("platypus", "test"));
        assert!(b.send_lobby_message("hello from the test"));
        let events = pump_until(&mut b, 4000, |_, e| {
            e.iter().any(|e| matches!(e, Event::Chat { .. }))
                && e.iter().any(|e| matches!(e, Event::LobbyData { .. }))
        });
        println!("events while in the lobby: {events:#?}");
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Chat { text, .. } if text == "hello from the test")),
            "a sender gets its own chat message back"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::LobbyData { lobby: l, member: 0 } if *l == lobby))
        );

        // Steam has no one to invite here, and no overlay unless it started the game.
        println!("invite nobody: {}", b.invite_to_lobby(0));
        println!("open Friends: {}", b.open_overlay("Friends"));
        b.leave_lobby();
        let after = pump_until(&mut b, 1500, |_, _| false);
        println!("events after leaving: {after:#?}");
        assert_eq!(b.lobby.status, LobbyStatus::None);
    }
}

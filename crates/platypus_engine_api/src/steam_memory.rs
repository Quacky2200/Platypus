// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! A stand-in for Steam that keeps everything in the process: tests, and running a game without
//! Steam on purpose. [`MemoryBackend::new`] is one player alone. [`MemoryWorld`] is the shared
//! "Steam" several players live in: each [`MemoryBackend::in_world`] is one player, and because the
//! script API is thread-local, each player runs on its own thread. Lobbies, data, chat, invites and
//! the events they cause go through the world as they would through Steam, so a lobby with a second
//! member can be tested without a second Steam account.
//!
//! Where it differs from Steam (which delays things and has real friends): every request finishes at
//! once, every player counts as everyone's friend, and a search sees a lobby the moment it exists.

use crate::steam::{
    Backend, LobbyInfo, LobbyKind, LobbyState, LobbyStatus, Member, SearchState, SearchStatus,
};
use crate::steam_events::{Event, LeftReason, emit};
use crate::steam_scores::{Answer, ItemUpdate, ScoreEntry, ScoreRange, WorkshopItem, ranked};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// The player [`MemoryBackend::new`] is.
pub const MEMORY_USER: u64 = 76561190000000001;

const FIRST_LOBBY: u64 = 109775240000000000;

struct WorldLobby {
    owner: u64,
    max_members: u32,
    kind: LobbyKind,
    joinable: bool,
    members: Vec<u64>,
    data: BTreeMap<String, String>,
}

#[derive(Default)]
struct World {
    next_lobby: u64,
    lobbies: BTreeMap<u64, WorldLobby>,
    names: BTreeMap<u64, String>,
    /// Events waiting for each player's next `pump`.
    inboxes: BTreeMap<u64, Vec<Event>>,
    /// Leaderboards by name: lowest first or not, and each player's score in the order they came.
    boards: BTreeMap<String, (bool, Vec<(u64, i32)>)>,
    /// Each entry's details and attached file, by (board, player).
    extras: BTreeMap<(String, u64), (Vec<i32>, u64)>,
    /// Files shared from players' clouds, by handle (from 1).
    shared: BTreeMap<u64, Vec<u8>>,
    /// Published Workshop items by id (from 1): what they were given and their author.
    items: BTreeMap<u64, (ItemUpdate, u64)>,
}

impl World {
    fn name(&self, user: u64) -> String {
        self.names.get(&user).cloned().unwrap_or_default()
    }

    fn tell(&mut self, user: u64, event: Event) {
        self.inboxes.entry(user).or_default().push(event);
    }

    /// Tells every member of `lobby` (the one in `except` excluded) about `event`.
    fn tell_members(&mut self, lobby: u64, except: Option<u64>, event: Event) {
        let members = self
            .lobbies
            .get(&lobby)
            .map(|l| l.members.clone())
            .unwrap_or_default();
        for m in members.into_iter().filter(|m| Some(*m) != except) {
            self.tell(m, event.clone());
        }
    }

    /// Takes `user` out of `lobby`: ownership passes to the next member, an empty lobby is gone.
    fn remove_member(&mut self, lobby: u64, user: u64, reason: LeftReason) {
        let name = self.name(user);
        let Some(l) = self.lobbies.get_mut(&lobby) else {
            return;
        };
        l.members.retain(|m| *m != user);
        if l.members.is_empty() {
            self.lobbies.remove(&lobby);
            return;
        }
        if l.owner == user {
            l.owner = l.members[0];
        }
        self.tell_members(
            lobby,
            None,
            Event::MemberLeft {
                lobby,
                user,
                name,
                reason,
            },
        );
    }
}

/// The shared stand-in for Steam.
#[derive(Default)]
pub struct MemoryWorld {
    state: Mutex<World>,
}

impl MemoryWorld {
    pub fn new() -> Arc<MemoryWorld> {
        Arc::new(MemoryWorld::default())
    }

    fn lock(&self) -> MutexGuard<'_, World> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Queues an event for `user` as if Steam had sent it (a join request, the overlay opening).
    pub fn inject(&self, user: u64, event: Event) {
        self.lock().tell(user, event);
    }

    /// The ids of the lobbies that exist.
    pub fn lobby_ids(&self) -> Vec<u64> {
        self.lock().lobbies.keys().copied().collect()
    }

    /// A published Workshop item: what it was given and its author.
    pub fn item(&self, id: u64) -> Option<(ItemUpdate, u64)> {
        self.lock().items.get(&id).cloned()
    }
}

/// One player in a [`MemoryWorld`].
pub struct MemoryBackend {
    world: Arc<MemoryWorld>,
    user: u64,
    name: String,
    pub presence: BTreeMap<String, String>,
    achievements: BTreeMap<String, bool>,
    stats: BTreeMap<String, f64>,
    /// Achievements the last `store_stats` sent (what "Steam" would show).
    pub stored: Vec<String>,
    status: LobbyStatus,
    lobby_id: u64,
    error: String,
    search: SearchState,
    /// The overlay dialogs the game opened, in order.
    pub opened: Vec<String>,
    /// What `is_overlay_enabled` says.
    pub overlay_on: bool,
    /// The player's cloud files.
    pub cloud: BTreeMap<String, Vec<u8>>,
    /// The Workshop items the player is subscribed to (a test sets them).
    pub workshop: Vec<crate::steam_scores::WorkshopItem>,
    /// Leaderboard answers waiting for the next `take_answers`, and the last request id.
    answers: Vec<(u64, Result<Answer, String>)>,
    requests: u64,
}

impl Default for MemoryBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryBackend {
    /// One player alone in a world of their own.
    pub fn new() -> Self {
        Self::in_world(MemoryWorld::new(), MEMORY_USER, "Player")
    }

    /// A player (`user` is their Steam id) in a shared world.
    pub fn in_world(world: Arc<MemoryWorld>, user: u64, name: &str) -> Self {
        world.lock().names.insert(user, name.to_string());
        MemoryBackend {
            world,
            user,
            name: name.to_string(),
            presence: BTreeMap::new(),
            achievements: BTreeMap::new(),
            stats: BTreeMap::new(),
            stored: Vec::new(),
            status: LobbyStatus::None,
            lobby_id: 0,
            error: String::new(),
            search: SearchState::default(),
            opened: Vec::new(),
            overlay_on: false,
            cloud: BTreeMap::new(),
            workshop: Vec::new(),
            answers: Vec::new(),
            requests: 0,
        }
    }

    /// Queues `answer` as a new request's (it arrives with the next `take_answers`).
    fn answer(&mut self, answer: Result<Answer, String>) -> Option<u64> {
        self.requests += 1;
        self.answers.push((self.requests, answer));
        Some(self.requests)
    }

    fn fail(&mut self, error: &str) {
        self.status = LobbyStatus::Failed;
        self.lobby_id = 0;
        self.error = error.to_string();
    }

    /// Leaves the current lobby, whatever the reason (a dropped player disconnects).
    fn depart(&mut self, reason: LeftReason) {
        if self.status == LobbyStatus::In {
            self.world
                .lock()
                .remove_member(self.lobby_id, self.user, reason);
        }
        self.status = LobbyStatus::None;
        self.lobby_id = 0;
        self.error.clear();
    }
}

impl Drop for MemoryBackend {
    fn drop(&mut self) {
        self.depart(LeftReason::Disconnected);
    }
}

impl Backend for MemoryBackend {
    fn available(&self) -> bool {
        true
    }
    fn app_id(&self) -> u32 {
        1
    }
    fn user_name(&self) -> String {
        self.name.clone()
    }
    fn user_id(&self) -> u64 {
        self.user
    }
    fn set_rich_presence(&mut self, key: &str, value: Option<&str>) -> bool {
        match value {
            Some(v) => self.presence.insert(key.to_string(), v.to_string()),
            None => self.presence.remove(key),
        };
        true
    }
    fn clear_rich_presence(&mut self) {
        self.presence.clear();
    }
    fn achievement(&mut self, name: &str) -> Option<bool> {
        self.achievements.get(name).copied()
    }
    fn set_achievement(&mut self, name: &str, unlocked: bool) -> bool {
        self.achievements.insert(name.to_string(), unlocked);
        true
    }
    fn stat(&mut self, name: &str) -> Option<f64> {
        self.stats.get(name).copied()
    }
    fn set_stat(&mut self, name: &str, value: f64) -> bool {
        self.stats.insert(name.to_string(), value);
        true
    }
    fn store_stats(&mut self) -> bool {
        self.stored = self
            .achievements
            .iter()
            .filter(|(_, on)| **on)
            .map(|(n, _)| n.clone())
            .collect();
        true
    }

    fn create_lobby(&mut self, kind: LobbyKind, max_members: u32) {
        self.depart(LeftReason::Left);
        let mut w = self.world.lock();
        let id = FIRST_LOBBY + w.next_lobby + 1;
        w.next_lobby += 1;
        w.lobbies.insert(
            id,
            WorldLobby {
                owner: self.user,
                max_members,
                kind,
                joinable: true,
                members: vec![self.user],
                data: BTreeMap::new(),
            },
        );
        drop(w);
        self.status = LobbyStatus::In;
        self.lobby_id = id;
    }

    fn find_lobbies(&mut self, filters: &[(String, String)]) {
        let w = self.world.lock();
        let results = w
            .lobbies
            .iter()
            // Private and invisible lobbies are not searchable; a friends-only one is not listed to
            // its own members (as Steam does not list it to its owner).
            .filter(|(_, l)| match l.kind {
                LobbyKind::Public => true,
                LobbyKind::FriendsOnly => !l.members.contains(&self.user),
                LobbyKind::Private | LobbyKind::Invisible => false,
            })
            .filter(|(_, l)| filters.iter().all(|(k, v)| l.data.get(k) == Some(v)))
            .map(|(id, l)| LobbyInfo {
                id: *id,
                owner: l.owner,
                members: l.members.len() as u32,
                max_members: l.max_members,
                data: l.data.clone(),
            })
            .collect();
        self.search = SearchState {
            status: SearchStatus::Done,
            results,
        };
    }

    fn join_lobby(&mut self, id: u64) {
        // Joining the lobby you are in keeps you in it (Steam answers success).
        if self.status == LobbyStatus::In && self.lobby_id == id {
            return;
        }
        self.depart(LeftReason::Left);
        let mut w = self.world.lock();
        let name = self.name.clone();
        let outcome = match w.lobbies.get_mut(&id) {
            None => Err("the lobby is gone"),
            Some(l) if !l.joinable => Err("the lobby is closed"),
            Some(l) if l.members.len() as u32 >= l.max_members => Err("the lobby is full"),
            Some(l) => {
                l.members.push(self.user);
                Ok(())
            }
        };
        match outcome {
            Ok(()) => {
                w.tell_members(
                    id,
                    Some(self.user),
                    Event::MemberJoined {
                        lobby: id,
                        user: self.user,
                        name,
                    },
                );
                drop(w);
                self.status = LobbyStatus::In;
                self.lobby_id = id;
            }
            Err(e) => {
                drop(w);
                self.fail(e);
            }
        }
    }

    fn leave_lobby(&mut self) {
        self.depart(LeftReason::Left);
    }

    fn set_lobby_data(&mut self, key: &str, value: &str) -> bool {
        if self.status != LobbyStatus::In {
            return false;
        }
        let mut w = self.world.lock();
        let id = self.lobby_id;
        match w.lobbies.get_mut(&id) {
            Some(l) if l.owner == self.user => {
                l.data.insert(key.to_string(), value.to_string());
            }
            _ => return false,
        }
        w.tell_members(
            id,
            None,
            Event::LobbyData {
                lobby: id,
                member: 0,
            },
        );
        true
    }

    fn set_lobby_joinable(&mut self, joinable: bool) -> bool {
        if self.status != LobbyStatus::In {
            return false;
        }
        match self.world.lock().lobbies.get_mut(&self.lobby_id) {
            Some(l) if l.owner == self.user => {
                l.joinable = joinable;
                true
            }
            _ => false,
        }
    }

    fn send_lobby_message(&mut self, text: &str) -> bool {
        if self.status != LobbyStatus::In || text.is_empty() {
            return false;
        }
        let mut w = self.world.lock();
        let (lobby, user) = (self.lobby_id, self.user);
        let name = self.name.clone();
        // Steam delivers a chat message to every member, the sender included.
        w.tell_members(
            lobby,
            None,
            Event::Chat {
                lobby,
                user,
                name,
                text: text.to_string(),
            },
        );
        true
    }

    fn invite_to_lobby(&mut self, user: u64) -> bool {
        if self.status != LobbyStatus::In || user == self.user {
            return false;
        }
        let mut w = self.world.lock();
        let known = w.names.contains_key(&user);
        let inside = w
            .lobbies
            .get(&self.lobby_id)
            .is_some_and(|l| l.members.contains(&user));
        if !known || inside {
            return false;
        }
        w.tell(
            user,
            Event::Invited {
                from: self.user,
                lobby: self.lobby_id,
            },
        );
        true
    }

    fn open_overlay(&mut self, dialog: &str) -> bool {
        self.opened.push(dialog.to_string());
        self.overlay_on
    }

    fn open_invite_dialog(&mut self) -> bool {
        if self.status != LobbyStatus::In {
            return false;
        }
        self.opened.push("invite".to_string());
        self.overlay_on
    }

    fn overlay_enabled(&self) -> bool {
        self.overlay_on
    }

    fn lobby(&self) -> LobbyState {
        if self.status != LobbyStatus::In {
            return LobbyState {
                status: self.status,
                error: self.error.clone(),
                ..Default::default()
            };
        }
        let w = self.world.lock();
        match w.lobbies.get(&self.lobby_id) {
            Some(l) => LobbyState {
                status: LobbyStatus::In,
                id: self.lobby_id,
                owner: l.owner,
                max_members: l.max_members,
                members: l
                    .members
                    .iter()
                    .map(|m| Member {
                        id: *m,
                        name: w.name(*m),
                    })
                    .collect(),
                data: l.data.clone(),
                error: String::new(),
            },
            None => LobbyState::default(),
        }
    }

    fn search(&self) -> SearchState {
        self.search.clone()
    }

    fn upload_score(
        &mut self,
        board: &str,
        score: i32,
        details: &[i32],
        keep_best: bool,
        ascending: bool,
    ) -> Option<u64> {
        let user = self.user;
        let answer = {
            let mut world = self.world.lock();
            let world = &mut *world;
            let (ascending, scores) = world
                .boards
                .entry(board.to_string())
                .or_insert_with(|| (ascending, Vec::new()));
            let rank_of = |scores: &[(u64, i32)]| {
                ranked(scores, *ascending)
                    .into_iter()
                    .find(|r| r.1 == user)
                    .map_or(0, |r| r.0)
            };
            let previous_rank = rank_of(scores);
            let better = |old: i32| if *ascending { score < old } else { score > old };
            let changed = match scores.iter_mut().find(|s| s.0 == user) {
                Some(s) if !keep_best || better(s.1) => {
                    s.1 = score;
                    true
                }
                Some(_) => false,
                None => {
                    scores.push((user, score));
                    true
                }
            };
            if changed {
                let extra = world.extras.entry((board.to_string(), user)).or_default();
                extra.0 = details.to_vec();
            }
            Answer::Uploaded {
                changed,
                rank: rank_of(scores),
                previous_rank,
            }
        };
        self.answer(Ok(answer))
    }

    fn download_scores(
        &mut self,
        board: &str,
        range: ScoreRange,
        start: i32,
        end: i32,
    ) -> Option<u64> {
        let answer = {
            let world = self.world.lock();
            match world.boards.get(board) {
                None => Err(format!("no leaderboard `{board}`")),
                Some((ascending, scores)) => {
                    let all = ranked(scores, *ascending);
                    let mine = all.iter().find(|r| r.1 == self.user).map(|r| r.0 as i32);
                    let (from, to) = match (range, mine) {
                        (ScoreRange::Global, _) => (start.max(1), end),
                        (ScoreRange::AroundUser, Some(me)) => (me + start, me + end),
                        (ScoreRange::AroundUser, None) => (1, 0),
                        // Everyone in a memory world is everyone's friend.
                        (ScoreRange::Friends, _) => (1, i32::MAX),
                    };
                    Ok(Answer::Scores(
                        all.into_iter()
                            .filter(|r| (from..=to).contains(&(r.0 as i32)))
                            .map(|(rank, user, score)| {
                                let (details, file) = world
                                    .extras
                                    .get(&(board.to_string(), user))
                                    .cloned()
                                    .unwrap_or_default();
                                ScoreEntry {
                                    rank,
                                    score,
                                    user,
                                    name: world.name(user),
                                    details,
                                    file,
                                }
                            })
                            .collect(),
                    ))
                }
            }
        };
        self.answer(answer)
    }

    fn take_answers(&mut self) -> Vec<(u64, Result<Answer, String>)> {
        std::mem::take(&mut self.answers)
    }

    fn attach_score_file(&mut self, board: &str, name: &str) -> Option<u64> {
        let Some(bytes) = self.cloud.get(name).cloned() else {
            return self.answer(Err(format!("no cloud file `{name}`")));
        };
        let user = self.user;
        let answer = {
            let mut world = self.world.lock();
            let world = &mut *world;
            let on_board = world
                .boards
                .get(board)
                .is_some_and(|(_, s)| s.iter().any(|s| s.0 == user));
            if on_board {
                let handle = world.shared.len() as u64 + 1;
                world.shared.insert(handle, bytes);
                world.extras.entry((board.to_string(), user)).or_default().1 = handle;
                Ok(Answer::Done)
            } else {
                Err(format!("no entry of yours on `{board}`"))
            }
        };
        self.answer(answer)
    }

    fn download_file(&mut self, file: u64) -> Option<u64> {
        let found = self.world.lock().shared.get(&file).cloned();
        self.answer(
            found
                .map(Answer::Data)
                .ok_or_else(|| "no such file".to_string()),
        )
    }

    fn publish_item(&mut self, item: Option<u64>, update: &ItemUpdate) -> Option<u64> {
        let user = self.user;
        let answer = {
            let mut world = self.world.lock();
            match item {
                None => {
                    let id = world.items.len() as u64 + 1;
                    world.items.insert(id, (update.clone(), user));
                    Ok(id)
                }
                Some(id) => match world.items.get_mut(&id) {
                    Some((old, author)) if *author == user => {
                        let keep = |new: &String, old: &mut String| {
                            if !new.is_empty() {
                                old.clone_from(new);
                            }
                        };
                        keep(&update.title, &mut old.title);
                        keep(&update.description, &mut old.description);
                        keep(&update.folder, &mut old.folder);
                        keep(&update.preview, &mut old.preview);
                        keep(&update.visibility, &mut old.visibility);
                        old.note.clone_from(&update.note);
                        Ok(id)
                    }
                    Some(_) => Err("the item is someone else's".to_string()),
                    None => Err(format!("no Workshop item {id}")),
                },
            }
        };
        self.answer(answer.map(|item| Answer::Published {
            item,
            needs_agreement: false,
        }))
    }

    fn subscribe_item(&mut self, item: u64, on: bool) -> Option<u64> {
        let folder = self
            .world
            .lock()
            .items
            .get(&item)
            .map(|i| i.0.folder.clone());
        let Some(folder) = folder else {
            return self.answer(Err(format!("no Workshop item {item}")));
        };
        self.workshop.retain(|w| w.id != item);
        if on {
            // Subscribed and installed (1 | 4), its files where its author published them from.
            self.workshop.push(WorkshopItem {
                id: item,
                folder,
                size: 0,
                updated: 0,
                state: 5,
            });
        }
        self.answer(Ok(Answer::Done))
    }

    fn cloud_enabled(&self) -> bool {
        true
    }

    fn cloud_write(&mut self, name: &str, data: &[u8]) -> bool {
        self.cloud.insert(name.to_string(), data.to_vec());
        true
    }

    fn cloud_read(&mut self, name: &str) -> Option<Vec<u8>> {
        self.cloud.get(name).cloned()
    }

    fn cloud_delete(&mut self, name: &str) -> bool {
        self.cloud.remove(name).is_some()
    }

    fn workshop_items(&mut self) -> Vec<crate::steam_scores::WorkshopItem> {
        self.workshop.clone()
    }

    fn cloud_files(&self) -> Vec<(String, u64)> {
        self.cloud
            .iter()
            .map(|(n, d)| (n.clone(), d.len() as u64))
            .collect()
    }

    fn pump(&mut self) {
        let events = self
            .world
            .lock()
            .inboxes
            .remove(&self.user)
            .unwrap_or_default();
        for e in events {
            emit(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam_events::take;

    const ADA: u64 = 101;
    const BOB: u64 = 102;
    const CY: u64 = 103;

    fn player(world: &Arc<MemoryWorld>, id: u64, name: &str) -> MemoryBackend {
        MemoryBackend::in_world(world.clone(), id, name)
    }

    /// What `p` is told by the world at its next pump (the events queue is per thread, so a
    /// test that drives several players takes theirs one at a time).
    fn events_of(p: &mut MemoryBackend) -> Vec<Event> {
        take();
        p.pump();
        take()
    }

    fn open_lobby(host: &mut MemoryBackend, kind: LobbyKind, max: u32) -> u64 {
        host.create_lobby(kind, max);
        host.lobby().id
    }

    // M8-STM-16
    #[test]
    fn a_second_player_joins_chats_and_leaves_with_events_for_everyone() {
        let world = MemoryWorld::new();
        let (mut ada, mut bob) = (player(&world, ADA, "Ada"), player(&world, BOB, "Bob"));
        let id = open_lobby(&mut ada, LobbyKind::Public, 4);
        assert!(ada.set_lobby_data("mode", "ctf"));
        events_of(&mut ada);

        bob.find_lobbies(&[("mode".into(), "ctf".into())]);
        assert_eq!(bob.search().results.len(), 1);
        assert_eq!(bob.search().results[0].members, 1);
        bob.join_lobby(id);
        assert_eq!(bob.lobby().status, LobbyStatus::In);
        assert_eq!(
            bob.lobby().data.get("mode").map(String::as_str),
            Some("ctf")
        );
        assert_eq!(ada.lobby().members.len(), 2);

        // The host is told Bob came in; Bob is not told about himself.
        assert_eq!(
            events_of(&mut ada),
            vec![Event::MemberJoined {
                lobby: id,
                user: BOB,
                name: "Bob".into()
            }]
        );
        assert!(events_of(&mut bob).is_empty());

        // A chat message reaches every member, the sender included.
        assert!(bob.send_lobby_message("hello"));
        let chat = Event::Chat {
            lobby: id,
            user: BOB,
            name: "Bob".into(),
            text: "hello".into(),
        };
        assert_eq!(events_of(&mut ada), vec![chat.clone()]);
        assert_eq!(events_of(&mut bob), vec![chat]);

        // Lobby data changes are announced to all, and only the owner may change them.
        assert!(!bob.set_lobby_data("map", "dust"));
        assert!(ada.set_lobby_data("map", "dust"));
        let changed = Event::LobbyData {
            lobby: id,
            member: 0,
        };
        assert_eq!(events_of(&mut bob), vec![changed.clone()]);
        assert_eq!(events_of(&mut ada), vec![changed]);

        bob.leave_lobby();
        assert_eq!(
            events_of(&mut ada),
            vec![Event::MemberLeft {
                lobby: id,
                user: BOB,
                name: "Bob".into(),
                reason: LeftReason::Left
            }]
        );
        assert_eq!(ada.lobby().members.len(), 1);
    }

    // M8-STM-17
    #[test]
    fn ownership_passes_on_when_the_owner_leaves_and_an_empty_lobby_is_gone() {
        let world = MemoryWorld::new();
        let (mut ada, mut bob) = (player(&world, ADA, "Ada"), player(&world, BOB, "Bob"));
        let id = open_lobby(&mut ada, LobbyKind::Public, 4);
        bob.join_lobby(id);
        events_of(&mut ada);
        assert_eq!(bob.lobby().owner, ADA);

        ada.leave_lobby();
        assert_eq!(bob.lobby().owner, BOB, "the next member takes over");
        assert!(
            bob.set_lobby_data("mode", "dm"),
            "and may now change the data"
        );
        assert_eq!(
            events_of(&mut bob).len(),
            2,
            "Ada left, then the data changed"
        );

        bob.leave_lobby();
        assert!(
            world.lobby_ids().is_empty(),
            "nobody left: the lobby is gone"
        );
    }

    // M8-STM-18
    #[test]
    fn a_full_or_closed_or_missing_lobby_turns_a_player_away_with_a_reason() {
        let world = MemoryWorld::new();
        let mut ada = player(&world, ADA, "Ada");
        let (mut bob, mut cy) = (player(&world, BOB, "Bob"), player(&world, CY, "Cy"));
        let id = open_lobby(&mut ada, LobbyKind::Public, 2);
        bob.join_lobby(id);
        cy.join_lobby(id);
        assert_eq!(cy.lobby().status, LobbyStatus::Failed);
        assert_eq!(cy.lobby().error, "the lobby is full");

        bob.leave_lobby();
        assert!(!bob.set_lobby_joinable(true), "only members can");
        assert!(ada.set_lobby_joinable(false));
        cy.join_lobby(id);
        assert_eq!(cy.lobby().error, "the lobby is closed");
        assert!(ada.set_lobby_joinable(true));
        cy.join_lobby(id);
        assert_eq!(cy.lobby().status, LobbyStatus::In);

        bob.join_lobby(9);
        assert_eq!(bob.lobby().error, "the lobby is gone");
    }

    // M8-STM-19
    #[test]
    fn an_invite_reaches_the_friend_and_can_be_accepted() {
        let world = MemoryWorld::new();
        let (mut ada, mut bob) = (player(&world, ADA, "Ada"), player(&world, BOB, "Bob"));
        assert!(!ada.invite_to_lobby(BOB), "not in a lobby yet");
        let id = open_lobby(&mut ada, LobbyKind::Private, 4);
        assert!(!ada.invite_to_lobby(ADA), "not yourself");
        assert!(!ada.invite_to_lobby(999), "not someone Steam does not know");
        assert!(ada.invite_to_lobby(BOB));
        assert_eq!(
            events_of(&mut bob),
            vec![Event::Invited {
                from: ADA,
                lobby: id
            }]
        );

        // A private lobby cannot be searched for but can be joined by id, which is what an invite gives.
        bob.find_lobbies(&[]);
        assert!(bob.search().results.is_empty());
        bob.join_lobby(id);
        assert_eq!(bob.lobby().status, LobbyStatus::In);
        assert!(!ada.invite_to_lobby(BOB), "already inside");
    }

    // M8-STM-20
    #[test]
    fn a_player_who_drops_is_reported_as_disconnected() {
        let world = MemoryWorld::new();
        let (mut ada, mut bob) = (player(&world, ADA, "Ada"), player(&world, BOB, "Bob"));
        let id = open_lobby(&mut ada, LobbyKind::Public, 4);
        bob.join_lobby(id);
        events_of(&mut ada);
        drop(bob);
        assert_eq!(
            events_of(&mut ada),
            vec![Event::MemberLeft {
                lobby: id,
                user: BOB,
                name: "Bob".into(),
                reason: LeftReason::Disconnected
            }]
        );
    }

    // M8-STM-21
    #[test]
    fn visibility_decides_who_can_search_for_a_lobby() {
        let world = MemoryWorld::new();
        let (mut ada, mut bob) = (player(&world, ADA, "Ada"), player(&world, BOB, "Bob"));
        open_lobby(&mut ada, LobbyKind::FriendsOnly, 4);
        ada.find_lobbies(&[]);
        assert!(
            ada.search().results.is_empty(),
            "a friends-only lobby is not listed to its own owner"
        );
        bob.find_lobbies(&[]);
        assert_eq!(bob.search().results.len(), 1, "but its friends find it");
        let mut hosts = Vec::new();
        for (i, kind) in [LobbyKind::Private, LobbyKind::Invisible]
            .into_iter()
            .enumerate()
        {
            let mut host = player(&world, 200 + i as u64, "Host");
            open_lobby(&mut host, kind, 4);
            hosts.push(host);
        }
        bob.find_lobbies(&[]);
        assert_eq!(
            bob.search().results.len(),
            1,
            "private and invisible ones are never listed"
        );
    }

    // M8-STM-22
    #[test]
    fn events_sent_by_steam_itself_arrive_through_pump() {
        let world = MemoryWorld::new();
        let mut bob = player(&world, BOB, "Bob");
        world.inject(
            BOB,
            Event::JoinRequested {
                lobby: 5,
                friend: ADA,
            },
        );
        world.inject(
            BOB,
            Event::ConnectRequested {
                friend: ADA,
                connect: "room42".into(),
            },
        );
        world.inject(BOB, Event::Overlay { active: true });
        let events = events_of(&mut bob);
        assert_eq!(events.len(), 3);
        assert_eq!(
            events[0],
            Event::JoinRequested {
                lobby: 5,
                friend: ADA
            }
        );
        assert!(events_of(&mut bob).is_empty(), "delivered once");
    }

    // M8-STM-23
    #[test]
    fn the_overlay_calls_say_whether_there_is_an_overlay() {
        let mut p = MemoryBackend::new();
        assert!(!p.overlay_enabled());
        assert!(!p.open_overlay("Friends"));
        assert!(!p.open_invite_dialog(), "not in a lobby");
        p.overlay_on = true;
        assert!(p.overlay_enabled() && p.open_overlay("Friends"));
        p.create_lobby(LobbyKind::Public, 2);
        assert!(p.open_invite_dialog());
        assert_eq!(p.opened, vec!["Friends", "Friends", "invite"]);
    }
}

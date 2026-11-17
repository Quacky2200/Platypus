// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The callbacks Steam sends on its own, decoded from their bytes (`Api::poll`'s
//! `Polled::Callback`). The structs are small and their fields sit at the same offsets on Windows
//! and on Linux / macOS (checked against the SDK's bindings for both), so one decoder serves all.
//! Ids are the SDK's callback numbers.

use crate::api::{u32_at, u64_at};
use platypus_engine_api::steam::LeftReason;

pub const LOBBY_INVITE: i32 = 503;
pub const LOBBY_DATA_UPDATE: i32 = 505;
pub const LOBBY_CHAT_UPDATE: i32 = 506;
pub const LOBBY_CHAT_MSG: i32 = 507;
pub const GAME_OVERLAY_ACTIVATED: i32 = 331;
pub const GAME_LOBBY_JOIN_REQUESTED: i32 = 333;
pub const GAME_RICH_PRESENCE_JOIN_REQUESTED: i32 = 337;
/// `SteamNetConnectionStatusChangedCallback_t`: the sockets' connection state changed.
pub const CONNECTION_STATUS: i32 = 1221;

/// `LobbyChatUpdate_t.m_rgfChatMemberStateChange` bits (`0x02` is "left", which is what any
/// change that is not entering, disconnecting, kicking or banning means).
pub const MEMBER_ENTERED: u32 = 0x01;
pub const MEMBER_DISCONNECTED: u32 = 0x04;
pub const MEMBER_KICKED: u32 = 0x08;
pub const MEMBER_BANNED: u32 = 0x10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Raw {
    /// `LobbyInvite_t`: `from` invited the player to `lobby`.
    Invite { from: u64, lobby: u64 },
    /// `LobbyDataUpdate_t`: the lobby's (`member == lobby`) or one member's data changed.
    DataUpdate {
        lobby: u64,
        member: u64,
        success: bool,
    },
    /// `LobbyChatUpdate_t`: `user` entered, left, disconnected or was removed (`state` bits).
    ChatUpdate { lobby: u64, user: u64, state: u32 },
    /// `LobbyChatMsg_t`: a chat message is waiting (read it with `Api::chat_entry`).
    ChatMsg { lobby: u64, user: u64, chat_id: u32 },
    /// `GameLobbyJoinRequested_t`.
    JoinRequested { lobby: u64, friend: u64 },
    /// `GameRichPresenceJoinRequested_t`.
    ConnectRequested { friend: u64, connect: String },
    /// `GameOverlayActivated_t`.
    Overlay { active: bool },
}

/// Why a member who is not entering is gone: the strongest reason the change bits carry.
pub fn left_reason(state: u32) -> LeftReason {
    if state & MEMBER_BANNED != 0 {
        LeftReason::Banned
    } else if state & MEMBER_KICKED != 0 {
        LeftReason::Kicked
    } else if state & MEMBER_DISCONNECTED != 0 {
        LeftReason::Disconnected
    } else {
        LeftReason::Left
    }
}

/// Decodes one callback; `None` for an id this crate doesn't read or bytes that are too short.
pub fn decode(id: i32, d: &[u8]) -> Option<Raw> {
    Some(match id {
        LOBBY_INVITE => Raw::Invite {
            from: u64_at(d, 0)?,
            lobby: u64_at(d, 8)?,
        },
        LOBBY_DATA_UPDATE => Raw::DataUpdate {
            lobby: u64_at(d, 0)?,
            member: u64_at(d, 8)?,
            success: *d.get(16)? != 0,
        },
        LOBBY_CHAT_UPDATE => Raw::ChatUpdate {
            lobby: u64_at(d, 0)?,
            user: u64_at(d, 8)?,
            state: u32_at(d, 24)?,
        },
        LOBBY_CHAT_MSG => Raw::ChatMsg {
            lobby: u64_at(d, 0)?,
            user: u64_at(d, 8)?,
            chat_id: u32_at(d, 20)?,
        },
        GAME_LOBBY_JOIN_REQUESTED => Raw::JoinRequested {
            lobby: u64_at(d, 0)?,
            friend: u64_at(d, 8)?,
        },
        GAME_RICH_PRESENCE_JOIN_REQUESTED => {
            let text = d.get(8..)?;
            let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
            Raw::ConnectRequested {
                friend: u64_at(d, 0)?,
                connect: String::from_utf8_lossy(&text[..end]).into_owned(),
            }
        }
        GAME_OVERLAY_ACTIVATED => Raw::Overlay {
            active: *d.first()? != 0,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(buf: &mut [u8], at: usize, bytes: &[u8]) {
        buf[at..at + bytes.len()].copy_from_slice(bytes);
    }

    // M8-STM-25
    #[test]
    fn lobby_callbacks_decode_from_their_bytes() {
        let mut invite = [0u8; 24];
        put(&mut invite, 0, &101u64.to_le_bytes());
        put(&mut invite, 8, &555u64.to_le_bytes());
        assert_eq!(
            decode(LOBBY_INVITE, &invite),
            Some(Raw::Invite {
                from: 101,
                lobby: 555
            })
        );

        let mut data = [0u8; 20];
        put(&mut data, 0, &555u64.to_le_bytes());
        put(&mut data, 8, &555u64.to_le_bytes());
        data[16] = 1;
        assert_eq!(
            decode(LOBBY_DATA_UPDATE, &data),
            Some(Raw::DataUpdate {
                lobby: 555,
                member: 555,
                success: true
            })
        );

        let mut update = [0u8; 32];
        put(&mut update, 0, &555u64.to_le_bytes());
        put(&mut update, 8, &102u64.to_le_bytes());
        put(&mut update, 16, &101u64.to_le_bytes());
        put(&mut update, 24, &MEMBER_KICKED.to_le_bytes());
        assert_eq!(
            decode(LOBBY_CHAT_UPDATE, &update),
            Some(Raw::ChatUpdate {
                lobby: 555,
                user: 102,
                state: MEMBER_KICKED
            })
        );

        let mut msg = [0u8; 24];
        put(&mut msg, 0, &555u64.to_le_bytes());
        put(&mut msg, 8, &102u64.to_le_bytes());
        msg[16] = 1;
        put(&mut msg, 20, &7u32.to_le_bytes());
        assert_eq!(
            decode(LOBBY_CHAT_MSG, &msg),
            Some(Raw::ChatMsg {
                lobby: 555,
                user: 102,
                chat_id: 7
            })
        );
    }

    // M8-STM-25
    #[test]
    fn friends_callbacks_decode_from_their_bytes() {
        let mut join = [0u8; 16];
        put(&mut join, 0, &555u64.to_le_bytes());
        put(&mut join, 8, &101u64.to_le_bytes());
        assert_eq!(
            decode(GAME_LOBBY_JOIN_REQUESTED, &join),
            Some(Raw::JoinRequested {
                lobby: 555,
                friend: 101
            })
        );

        let mut connect = [0u8; 8 + 256];
        put(&mut connect, 0, &101u64.to_le_bytes());
        put(&mut connect, 8, b"room42\0junk");
        assert_eq!(
            decode(GAME_RICH_PRESENCE_JOIN_REQUESTED, &connect),
            Some(Raw::ConnectRequested {
                friend: 101,
                connect: "room42".into()
            })
        );

        let overlay = [1u8, 0, 0, 0, 0xAA, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            decode(GAME_OVERLAY_ACTIVATED, &overlay),
            Some(Raw::Overlay { active: true })
        );
        assert_eq!(
            decode(GAME_OVERLAY_ACTIVATED, &[0u8; 12]),
            Some(Raw::Overlay { active: false })
        );
    }

    // M8-STM-25
    #[test]
    fn the_strongest_reason_a_member_is_gone_wins() {
        assert_eq!(left_reason(0x02), LeftReason::Left);
        assert_eq!(left_reason(MEMBER_DISCONNECTED), LeftReason::Disconnected);
        assert_eq!(left_reason(MEMBER_KICKED), LeftReason::Kicked);
        assert_eq!(
            left_reason(MEMBER_BANNED | MEMBER_KICKED),
            LeftReason::Banned
        );
        assert_eq!(left_reason(0), LeftReason::Left);
    }

    // M8-STM-25
    #[test]
    fn short_bytes_and_unknown_ids_decode_to_nothing() {
        assert_eq!(decode(LOBBY_CHAT_UPDATE, &[0u8; 10]), None);
        assert_eq!(decode(GAME_OVERLAY_ACTIVATED, &[]), None);
        assert_eq!(decode(99999, &[0u8; 64]), None);
        assert_eq!(
            decode(CONNECTION_STATUS, &[0u8; 64]),
            None,
            "the transport reads that one"
        );
    }
}

// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Steam's networking sockets (`ISteamNetworkingSockets`) through the flat C API of the library the
//! hub loaded: peer-to-peer connections to a Steam id, relayed by Steam when a direct path is not
//! possible. This file is the real implementation of [`Wire`], the handful of calls the transport
//! makes; `transport.rs` is the logic on top and is tested against a fake wire.
//!
//! The functions are looked up when first used, so a library without the sockets only disables the
//! transport. Layouts were measured from the SDK's bindings for Windows and Linux: the connection
//! status callback holds a large connection-info struct that starts at byte 8 on Windows and byte 4
//! elsewhere (the SDK packs it to 4 bytes off Windows), the received-message fields sit at the
//! same offsets everywhere.

use crate::api::{Api, Ptr};
use crate::events::CONNECTION_STATUS;
use crate::hub::Hub;
use std::ffi::{CString, c_char, c_int, c_void};
use std::ptr;
use std::rc::Rc;

pub type Conn = u32;
pub type Listen = u32;
pub type PollGroup = u32;

/// `ESteamNetworkingConnectionState`.
pub const STATE_CONNECTING: i32 = 1;
pub const STATE_CONNECTED: i32 = 3;
pub const STATE_CLOSED_BY_PEER: i32 = 4;
pub const STATE_PROBLEM_LOCALLY: i32 = 5;

/// `k_nSteamNetworkingSend_Unreliable | NoNagle`, and `Reliable | NoNagle`: the game batches its
/// sends per frame already, so Steam need not wait to merge more.
const SEND_UNRELIABLE: c_int = 1;
const SEND_RELIABLE: c_int = 9;
/// `k_ESteamNetConnectionEnd_App_Min`: the first reason number a game may use.
const END_APP: c_int = 1000;

/// Where the connection info starts inside `SteamNetConnectionStatusChangedCallback_t`.
const INFO_AT: usize = if cfg!(windows) { 8 } else { 4 };
/// Offsets inside `SteamNetConnectionInfo_t`.
const INFO_IDENTITY: usize = 0;
const INFO_LISTEN: usize = 144;
const INFO_STATE: usize = 176;
const INFO_END_REASON: usize = 180;
const INFO_END_DEBUG: usize = 184;
const INFO_END_DEBUG_LEN: usize = 128;
const IDENTITY_SIZE: usize = 136;

/// `SteamNetworkingIdentity`: 136 bytes the library fills and reads.
#[repr(C, align(8))]
pub struct Identity([u8; IDENTITY_SIZE]);

/// A connection changed state: the parts of `SteamNetConnectionStatusChangedCallback_t` the
/// transport reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub conn: Conn,
    /// The listen socket the connection came in on, 0 for one we made.
    pub listen: Listen,
    pub state: i32,
    pub end_reason: i32,
    /// Steam's note on why a connection ended.
    pub debug: String,
    /// The remote's `SteamNetworkingIdentity`, as the library wrote it.
    pub identity: Vec<u8>,
}

/// Decodes a connection-status callback; `None` when the bytes are too short.
pub fn decode_status(d: &[u8]) -> Option<Status> {
    use crate::api::u32_at;
    let conn = u32_at(d, 0)?;
    let info = INFO_AT;
    let listen = u32_at(d, info + INFO_LISTEN)?;
    let state = u32_at(d, info + INFO_STATE)? as i32;
    let end_reason = u32_at(d, info + INFO_END_REASON)? as i32;
    let debug = d.get(info + INFO_END_DEBUG..info + INFO_END_DEBUG + INFO_END_DEBUG_LEN)?;
    let end = debug.iter().position(|b| *b == 0).unwrap_or(debug.len());
    Some(Status {
        conn,
        listen,
        state,
        end_reason,
        debug: String::from_utf8_lossy(&debug[..end]).into_owned(),
        identity: d
            .get(info + INFO_IDENTITY..info + INFO_IDENTITY + IDENTITY_SIZE)?
            .to_vec(),
    })
}

/// The calls the transport makes on Steam. The real one is [`RealWire`]; the tests use a fake.
pub trait Wire {
    /// Runs Steam's callbacks.
    fn pump(&self);
    /// Takes the connection-status changes `claims` says are the caller's; others stay for their owner.
    fn take_status(&self, claims: &mut dyn FnMut(&Status) -> bool) -> Vec<Status>;
    /// Starts listening for peer-to-peer connections on a virtual port.
    fn listen(&self, virtual_port: i32) -> Result<Listen, String>;
    /// Starts a connection to a Steam id's virtual port.
    fn connect(&self, remote: u64, virtual_port: i32) -> Result<Conn, String>;
    fn accept(&self, conn: Conn) -> bool;
    /// Closes a connection; with `linger` what was sent is flushed first.
    fn close(&self, conn: Conn, debug: &str, linger: bool);
    fn close_listen(&self, listen: Listen);
    /// Sends one message; `Err` carries Steam's result code.
    fn send(&self, conn: Conn, bytes: &[u8], reliable: bool) -> Result<(), i32>;
    fn create_poll_group(&self) -> PollGroup;
    fn destroy_poll_group(&self, group: PollGroup);
    fn set_poll_group(&self, conn: Conn, group: PollGroup) -> bool;
    /// The messages that arrived on the group's connections, in order.
    fn receive(&self, group: PollGroup) -> Vec<(Conn, Vec<u8>)>;
    /// The Steam id in a connection's remote identity, 0 when it is not one.
    fn remote_steam_id(&self, identity: &[u8]) -> u64;
}

/// The library's networking functions (flat API), looked up from the loaded library.
pub struct Sockets {
    sockets: Ptr,
    listen_p2p: unsafe extern "C" fn(Ptr, c_int, c_int, *const c_void) -> Listen,
    connect_p2p: unsafe extern "C" fn(Ptr, *const Identity, c_int, c_int, *const c_void) -> Conn,
    accept: unsafe extern "C" fn(Ptr, Conn) -> c_int,
    close: unsafe extern "C" fn(Ptr, Conn, c_int, *const c_char, bool) -> bool,
    close_listen: unsafe extern "C" fn(Ptr, Listen) -> bool,
    send: unsafe extern "C" fn(Ptr, Conn, *const c_void, u32, c_int, *mut i64) -> c_int,
    create_poll_group: unsafe extern "C" fn(Ptr) -> PollGroup,
    destroy_poll_group: unsafe extern "C" fn(Ptr, PollGroup) -> bool,
    set_poll_group: unsafe extern "C" fn(Ptr, Conn, PollGroup) -> bool,
    receive: unsafe extern "C" fn(Ptr, PollGroup, *mut *mut c_void, c_int) -> c_int,
    release: unsafe extern "C" fn(*mut c_void),
    identity_set: unsafe extern "C" fn(*mut Identity, u64),
    identity_get: unsafe extern "C" fn(*mut Identity) -> u64,
}

impl Sockets {
    pub fn load(api: &Api) -> Result<Sockets, String> {
        let sockets = api.interface_of(&["SteamAPI_SteamNetworkingSockets_SteamAPI_v012"])?;
        // Steam needs to reach its relay network before a peer-to-peer connection can start.
        let utils = api.interface_of(&["SteamAPI_SteamNetworkingUtils_SteamAPI_v004"])?;
        let init_relay: unsafe extern "C" fn(Ptr) =
            api.symbol("SteamAPI_ISteamNetworkingUtils_InitRelayNetworkAccess")?;
        unsafe { init_relay(utils) };
        Ok(Sockets {
            sockets,
            listen_p2p: api.symbol("SteamAPI_ISteamNetworkingSockets_CreateListenSocketP2P")?,
            connect_p2p: api.symbol("SteamAPI_ISteamNetworkingSockets_ConnectP2P")?,
            accept: api.symbol("SteamAPI_ISteamNetworkingSockets_AcceptConnection")?,
            close: api.symbol("SteamAPI_ISteamNetworkingSockets_CloseConnection")?,
            close_listen: api.symbol("SteamAPI_ISteamNetworkingSockets_CloseListenSocket")?,
            send: api.symbol("SteamAPI_ISteamNetworkingSockets_SendMessageToConnection")?,
            create_poll_group: api.symbol("SteamAPI_ISteamNetworkingSockets_CreatePollGroup")?,
            destroy_poll_group: api.symbol("SteamAPI_ISteamNetworkingSockets_DestroyPollGroup")?,
            set_poll_group: api
                .symbol("SteamAPI_ISteamNetworkingSockets_SetConnectionPollGroup")?,
            receive: api.symbol("SteamAPI_ISteamNetworkingSockets_ReceiveMessagesOnPollGroup")?,
            release: api.symbol("SteamAPI_SteamNetworkingMessage_t_Release")?,
            identity_set: api.symbol("SteamAPI_SteamNetworkingIdentity_SetSteamID64")?,
            identity_get: api.symbol("SteamAPI_SteamNetworkingIdentity_GetSteamID64")?,
        })
    }
}

/// [`Wire`] over the real library.
pub struct RealWire {
    hub: Rc<Hub>,
    sockets: Sockets,
}

impl RealWire {
    pub fn new(hub: Rc<Hub>) -> Result<RealWire, String> {
        let sockets = Sockets::load(&hub)?;
        Ok(RealWire { hub, sockets })
    }
}

impl Wire for RealWire {
    fn pump(&self) {
        self.hub.pump();
    }

    fn take_status(&self, claims: &mut dyn FnMut(&Status) -> bool) -> Vec<Status> {
        self.hub
            .take_connection_events(&mut |bytes| decode_status(bytes).is_some_and(|s| claims(&s)))
            .iter()
            .filter_map(|bytes| decode_status(bytes))
            .collect()
    }

    fn listen(&self, virtual_port: i32) -> Result<Listen, String> {
        let s = &self.sockets;
        let handle = unsafe { (s.listen_p2p)(s.sockets, virtual_port, 0, ptr::null()) };
        if handle == 0 {
            Err("Steam would not open a listen socket".to_string())
        } else {
            Ok(handle)
        }
    }

    fn connect(&self, remote: u64, virtual_port: i32) -> Result<Conn, String> {
        let s = &self.sockets;
        let mut identity = Identity([0; IDENTITY_SIZE]);
        unsafe { (s.identity_set)(&mut identity, remote) };
        let handle = unsafe { (s.connect_p2p)(s.sockets, &identity, virtual_port, 0, ptr::null()) };
        if handle == 0 {
            Err(format!("Steam would not start a connection to {remote}"))
        } else {
            Ok(handle)
        }
    }

    fn accept(&self, conn: Conn) -> bool {
        // k_EResultOK
        unsafe { (self.sockets.accept)(self.sockets.sockets, conn) == 1 }
    }

    fn close(&self, conn: Conn, debug: &str, linger: bool) {
        let note = CString::new(debug).unwrap_or_default();
        let s = &self.sockets;
        unsafe { (s.close)(s.sockets, conn, END_APP, note.as_ptr(), linger) };
    }

    fn close_listen(&self, listen: Listen) {
        let s = &self.sockets;
        unsafe { (s.close_listen)(s.sockets, listen) };
    }

    fn send(&self, conn: Conn, bytes: &[u8], reliable: bool) -> Result<(), i32> {
        let s = &self.sockets;
        let flags = if reliable {
            SEND_RELIABLE
        } else {
            SEND_UNRELIABLE
        };
        let result = unsafe {
            (s.send)(
                s.sockets,
                conn,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                flags,
                ptr::null_mut(),
            )
        };
        // k_EResultOK
        if result == 1 { Ok(()) } else { Err(result) }
    }

    fn create_poll_group(&self) -> PollGroup {
        let s = &self.sockets;
        unsafe { (s.create_poll_group)(s.sockets) }
    }

    fn destroy_poll_group(&self, group: PollGroup) {
        let s = &self.sockets;
        unsafe { (s.destroy_poll_group)(s.sockets, group) };
    }

    fn set_poll_group(&self, conn: Conn, group: PollGroup) -> bool {
        let s = &self.sockets;
        unsafe { (s.set_poll_group)(s.sockets, conn, group) }
    }

    fn receive(&self, group: PollGroup) -> Vec<(Conn, Vec<u8>)> {
        const BATCH: usize = 32;
        let s = &self.sockets;
        let mut out = Vec::new();
        loop {
            let mut messages = [ptr::null_mut::<c_void>(); BATCH];
            let n = unsafe { (s.receive)(s.sockets, group, messages.as_mut_ptr(), BATCH as c_int) };
            for message in messages.iter().take(n.max(0) as usize) {
                // SteamNetworkingMessage_t: data pointer @0, size i32 @8, connection u32 @12.
                let base = *message as *const u8;
                let (data, size, conn) = unsafe {
                    (
                        ptr::read_unaligned(base as *const *const u8),
                        ptr::read_unaligned(base.add(8) as *const i32),
                        ptr::read_unaligned(base.add(12) as *const u32),
                    )
                };
                if !data.is_null() && size >= 0 {
                    let bytes = unsafe { std::slice::from_raw_parts(data, size as usize) }.to_vec();
                    out.push((conn, bytes));
                }
                unsafe { (s.release)(*message) };
            }
            if (n as usize) < BATCH {
                return out;
            }
        }
    }

    fn remote_steam_id(&self, identity: &[u8]) -> u64 {
        if identity.len() < IDENTITY_SIZE {
            return 0;
        }
        let mut copy = Identity([0; IDENTITY_SIZE]);
        copy.0.copy_from_slice(&identity[..IDENTITY_SIZE]);
        unsafe { (self.sockets.identity_get)(&mut copy) }
    }
}

// The status callback id the hub filters on, re-stated so a change shows in one place.
const _: () = assert!(CONNECTION_STATUS == 1221);

#[cfg(test)]
mod tests {
    use super::*;

    fn status_bytes(conn: u32, listen: u32, state: i32, reason: i32, debug: &str) -> Vec<u8> {
        let mut d = vec![0u8; 712];
        d[0..4].copy_from_slice(&conn.to_le_bytes());
        d[INFO_AT + INFO_LISTEN..INFO_AT + INFO_LISTEN + 4].copy_from_slice(&listen.to_le_bytes());
        d[INFO_AT + INFO_STATE..INFO_AT + INFO_STATE + 4].copy_from_slice(&state.to_le_bytes());
        d[INFO_AT + INFO_END_REASON..INFO_AT + INFO_END_REASON + 4]
            .copy_from_slice(&reason.to_le_bytes());
        let text = debug.as_bytes();
        d[INFO_AT + INFO_END_DEBUG..INFO_AT + INFO_END_DEBUG + text.len()].copy_from_slice(text);
        d
    }

    // M8-STM-27
    #[test]
    fn the_connection_info_starts_where_the_sdk_puts_it_on_each_platform() {
        // Measured from the SDK's bindings: the state sits at 184 on Windows and 180 elsewhere, and
        // the previous state (after the 696-byte info) at 704 and 700.
        assert_eq!(INFO_AT + INFO_STATE, if cfg!(windows) { 184 } else { 180 });
        assert_eq!(INFO_AT + 696, if cfg!(windows) { 704 } else { 700 });
    }

    // M8-STM-27
    #[test]
    fn a_status_callback_decodes_its_connection_state_and_reason() {
        let d = status_bytes(77, 5, STATE_CLOSED_BY_PEER, 1001, "bye");
        let s = decode_status(&d).expect("a whole callback");
        assert_eq!((s.conn, s.listen, s.state), (77, 5, STATE_CLOSED_BY_PEER));
        assert_eq!((s.end_reason, s.debug.as_str()), (1001, "bye"));
        assert_eq!(s.identity.len(), IDENTITY_SIZE);
        assert_eq!(decode_status(&d[..100]), None, "too short");
    }
}

// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The Steam half of `Network`: a server over Steam's networking (`Network.startSteamServer`) and
//! clients that connect to a Steam id (`Network.connect("steam:<id>")`). The transport is
//! `platypus_steam`'s; this file only turns the script's words into one, and says so plainly when
//! the build or the run has no Steam. Everything above the transport (sessions, replication, RPCs)
//! is the same as over QUIC.

use platypus_net::Transport;

/// `steam:<Steam id>` or `steam:<Steam id>:<virtual port>`: `None` when `text` is not a Steam
/// address at all (it is a QUIC one), `Some(Err(..))` when it is one that cannot be read.
pub(crate) fn parse_address(text: &str) -> Option<Result<(u64, i32), String>> {
    let rest = text.strip_prefix("steam:")?;
    let (id, port) = match rest.split_once(':') {
        Some((id, port)) => (id, Some(port)),
        None => (rest, None),
    };
    let id = match id.parse::<u64>() {
        Ok(id) if id != 0 => id,
        _ => {
            return Some(Err(format!(
                "steam:<Steam id>: {id:?} is not a Steam id (a number, as Steam.userId() or a lobby's owner gives)"
            )));
        }
    };
    let port = match port {
        None => 0,
        Some(p) => match p.parse::<i32>() {
            Ok(p) if p >= 0 => p,
            _ => {
                return Some(Err(format!(
                    "steam:<Steam id>:<virtual port>: {p:?} is not a port number"
                )));
            }
        },
    };
    Some(Ok((id, port)))
}

#[cfg(feature = "steam")]
pub(crate) fn listen(virtual_port: i32) -> Result<Box<dyn Transport>, String> {
    Ok(Box::new(platypus_steam::SteamTransport::listen_steam(
        virtual_port,
    )?))
}

#[cfg(feature = "steam")]
pub(crate) fn connect(remote: u64, virtual_port: i32) -> Result<Box<dyn Transport>, String> {
    let (transport, _server) = platypus_steam::SteamTransport::connect_steam(remote, virtual_port)?;
    Ok(Box::new(transport))
}

#[cfg(not(feature = "steam"))]
pub(crate) fn listen(_virtual_port: i32) -> Result<Box<dyn Transport>, String> {
    Err(NO_STEAM.to_string())
}

#[cfg(not(feature = "steam"))]
pub(crate) fn connect(_remote: u64, _virtual_port: i32) -> Result<Box<dyn Transport>, String> {
    Err(NO_STEAM.to_string())
}

#[cfg(not(feature = "steam"))]
const NO_STEAM: &str = "this build has no Steam support (the `steam` feature)";

#[cfg(test)]
mod tests {
    use super::*;

    // M8-STM-42
    #[test]
    fn steam_addresses_are_told_apart_from_quic_ones_and_read_with_an_optional_port() {
        assert_eq!(parse_address("127.0.0.1:7777"), None);
        assert_eq!(parse_address("localhost:1"), None);
        assert_eq!(
            parse_address("steam:76561198057423572"),
            Some(Ok((76561198057423572, 0)))
        );
        assert_eq!(
            parse_address("steam:76561198057423572:9"),
            Some(Ok((76561198057423572, 9)))
        );
        for bad in [
            "steam:",
            "steam:abc",
            "steam:0",
            "steam:12:x",
            "steam:12:-1",
        ] {
            assert!(matches!(parse_address(bad), Some(Err(_))), "{bad}");
        }
    }

    // M8-STM-42
    #[cfg(not(feature = "steam"))]
    #[test]
    fn without_the_steam_feature_a_steam_server_is_a_plain_error() {
        assert!(err(listen(0)).contains("no Steam support"));
        assert!(err(connect(1, 0)).contains("no Steam support"));
    }

    // M8-STM-42
    #[cfg(feature = "steam")]
    #[test]
    fn without_a_steam_connection_a_steam_server_is_a_plain_error() {
        assert!(err(listen(0)).contains("Steam is not connected"));
        assert!(err(connect(1, 0)).contains("Steam is not connected"));
    }

    /// The error of a transport that was not made (a `Box<dyn Transport>` has no `Debug`).
    fn err(r: Result<Box<dyn Transport>, String>) -> String {
        match r {
            Err(e) => e,
            Ok(_) => panic!("expected an error"),
        }
    }
}

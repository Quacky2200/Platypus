// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The loaded Steam library, shared by everything on the game thread that talks to Steam: the lobby
//! backend and the networking transport. Steam hands its callbacks out once, through one manual
//! dispatch loop, so the hub runs that loop ([`Hub::pump`]) and keeps what came in until its owner
//! takes it: the connection-status callbacks go to the transport, everything else to the backend.
//! Either side may pump; a second pump in the same frame finds nothing new.
//!
//! The hub is not `Send`: Steam's callback loop belongs to one thread, the game's.

use crate::api::{Api, Polled};
use crate::events::CONNECTION_STATUS;
use std::cell::RefCell;
use std::ops::Deref;
use std::rc::Rc;

pub struct Hub {
    api: Api,
    pending: RefCell<Vec<Polled>>,
}

impl Hub {
    pub fn new(api: Api) -> Hub {
        Hub {
            api,
            pending: RefCell::new(Vec::new()),
        }
    }

    /// Runs Steam's callbacks and keeps what came in.
    pub fn pump(&self) {
        let polled = self.api.poll();
        self.pending.borrow_mut().extend(polled);
    }

    /// Takes the connection-status callbacks (for the transport).
    pub fn take_connection_events(&self) -> Vec<Vec<u8>> {
        let mut pending = self.pending.borrow_mut();
        let mut taken = Vec::new();
        pending.retain(|p| match p {
            Polled::Callback { id, data } if *id == CONNECTION_STATUS => {
                taken.push(data.clone());
                false
            }
            _ => true,
        });
        taken
    }

    /// Takes everything but the connection-status callbacks (for the lobby backend).
    pub fn take_lobby_events(&self) -> Vec<Polled> {
        let mut pending = self.pending.borrow_mut();
        let (connections, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut *pending)
            .into_iter()
            .partition(|p| matches!(p, Polled::Callback { id, .. } if *id == CONNECTION_STATUS));
        *pending = connections;
        rest
    }
}

impl Deref for Hub {
    type Target = Api;
    fn deref(&self) -> &Api {
        &self.api
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Hub>>> = const { RefCell::new(None) };
}

/// The hub of this thread's Steam connection, if there is one (the transport asks for it).
pub fn current() -> Option<Rc<Hub>> {
    CURRENT.with(|c| c.borrow().clone())
}

pub(crate) fn set_current(hub: Option<Rc<Hub>>) {
    CURRENT.with(|c| *c.borrow_mut() = hub);
}

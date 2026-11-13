// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! A fake Steam for the transport's tests: [`FakeNet`] is the network, a [`FakeWire`] is one player's
//! view of it (their Steam id). Connecting finds a listener by Steam id and virtual port, the
//! listener's `accept` brings both ends up, a close tells the other end, and messages queue on the
//! receiving connection. Everything is in-process and finishes at once, so the tests drive it with a
//! few polls.

use crate::sockets::{
    Conn, Listen, PollGroup, STATE_CLOSED_BY_PEER, STATE_CONNECTED, STATE_CONNECTING,
    STATE_PROBLEM_LOCALLY, Status, Wire,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

struct FakeConn {
    owner: u64,
    peer: Option<Conn>,
    group: PollGroup,
    inbox: VecDeque<Vec<u8>>,
}

#[derive(Default)]
struct Net {
    next: u32,
    listens: BTreeMap<Listen, (u64, i32)>,
    conns: BTreeMap<Conn, FakeConn>,
    /// Status changes waiting for each player.
    status: BTreeMap<u64, Vec<Status>>,
    /// Unreliable messages are dropped while this is on (the transport must not depend on them).
    drop_unreliable: bool,
    /// Accepting fails (a full listener).
    refuse_accept: bool,
    /// What the fake counts: how many `accept`, `close` and `send` calls it saw.
    pub accepts: u32,
    pub closes: Vec<(Conn, bool)>,
    pub sent: Vec<(Conn, bool)>,
}

impl Net {
    fn handle(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    fn push(&mut self, to: u64, conn: Conn, listen: Listen, state: i32, peer_id: u64, debug: &str) {
        let mut identity = vec![0u8; 136];
        identity[..8].copy_from_slice(&peer_id.to_le_bytes());
        self.status.entry(to).or_default().push(Status {
            conn,
            listen,
            state,
            end_reason: 0,
            debug: debug.to_string(),
            identity,
        });
    }
}

/// The shared fake network.
#[derive(Clone, Default)]
pub struct FakeNet(Rc<RefCell<Net>>);

impl FakeNet {
    pub fn wire(&self, player: u64) -> Box<dyn Wire> {
        Box::new(FakeWire {
            net: self.clone(),
            me: player,
        })
    }

    pub fn set_drop_unreliable(&self, on: bool) {
        self.0.borrow_mut().drop_unreliable = on;
    }

    pub fn set_refuse_accept(&self, on: bool) {
        self.0.borrow_mut().refuse_accept = on;
    }

    pub fn closes(&self) -> Vec<(Conn, bool)> {
        self.0.borrow().closes.clone()
    }

    /// How many connections (and listen sockets) are still open.
    pub fn open(&self) -> (usize, usize) {
        let n = self.0.borrow();
        (n.conns.len(), n.listens.len())
    }

    /// Makes Steam report a local problem on `conn` to its owner (a path that never came up).
    pub fn break_connection(&self, conn: Conn, why: &str) {
        let mut n = self.0.borrow_mut();
        let owner = n.conns[&conn].owner;
        n.push(owner, conn, 0, STATE_PROBLEM_LOCALLY, 0, why);
    }

    /// The messages of the unreliable kind sent so far on every connection.
    pub fn unreliable_sent(&self) -> usize {
        self.0.borrow().sent.iter().filter(|(_, r)| !r).count()
    }
}

pub struct FakeWire {
    net: FakeNet,
    me: u64,
}

impl Wire for FakeWire {
    fn pump(&self) {}

    fn take_status(&self, claims: &mut dyn FnMut(&Status) -> bool) -> Vec<Status> {
        let mut n = self.net.0.borrow_mut();
        let all = n.status.remove(&self.me).unwrap_or_default();
        let (mine, keep): (Vec<_>, Vec<_>) = all.into_iter().partition(|s| claims(s));
        if !keep.is_empty() {
            n.status.insert(self.me, keep);
        }
        mine
    }

    fn listen(&self, virtual_port: i32) -> Result<Listen, String> {
        let mut n = self.net.0.borrow_mut();
        let h = n.handle();
        n.listens.insert(h, (self.me, virtual_port));
        Ok(h)
    }

    fn connect(&self, remote: u64, virtual_port: i32) -> Result<Conn, String> {
        let mut n = self.net.0.borrow_mut();
        let mine = n.handle();
        let found = n
            .listens
            .iter()
            .find(|(_, (owner, port))| *owner == remote && *port == virtual_port)
            .map(|(l, _)| *l);
        n.conns.insert(
            mine,
            FakeConn {
                owner: self.me,
                peer: None,
                group: 0,
                inbox: VecDeque::new(),
            },
        );
        match found {
            None => n.push(
                self.me,
                mine,
                0,
                STATE_PROBLEM_LOCALLY,
                remote,
                "no one is listening there",
            ),
            Some(listen) => {
                let theirs = n.handle();
                n.conns.get_mut(&mine).unwrap().peer = Some(theirs);
                n.conns.insert(
                    theirs,
                    FakeConn {
                        owner: remote,
                        peer: Some(mine),
                        group: 0,
                        inbox: VecDeque::new(),
                    },
                );
                n.push(remote, theirs, listen, STATE_CONNECTING, self.me, "");
                n.push(self.me, mine, 0, STATE_CONNECTING, remote, "");
            }
        }
        Ok(mine)
    }

    fn accept(&self, conn: Conn) -> bool {
        let mut n = self.net.0.borrow_mut();
        n.accepts += 1;
        if n.refuse_accept {
            return false;
        }
        let Some(c) = n.conns.get(&conn) else {
            return false;
        };
        let (owner, peer) = (c.owner, c.peer);
        n.push(owner, conn, 0, STATE_CONNECTED, 0, "");
        if let Some(p) = peer {
            let po = n.conns[&p].owner;
            n.push(po, p, 0, STATE_CONNECTED, owner, "");
        }
        true
    }

    fn close(&self, conn: Conn, _debug: &str, linger: bool) {
        let mut n = self.net.0.borrow_mut();
        n.closes.push((conn, linger));
        let Some(c) = n.conns.remove(&conn) else {
            return;
        };
        if let Some(p) = c.peer
            && let Some(other) = n.conns.get_mut(&p)
        {
            other.peer = None;
            let po = other.owner;
            n.push(
                po,
                p,
                0,
                STATE_CLOSED_BY_PEER,
                c.owner,
                "the other side closed",
            );
        }
        // Steam is done with the closed connection: tell its owner, as it does.
        n.push(c.owner, conn, 0, -3, 0, "");
    }

    fn close_listen(&self, listen: Listen) {
        self.net.0.borrow_mut().listens.remove(&listen);
    }

    fn send(&self, conn: Conn, bytes: &[u8], reliable: bool) -> Result<(), i32> {
        let mut n = self.net.0.borrow_mut();
        n.sent.push((conn, reliable));
        let peer = n.conns.get(&conn).ok_or(3)?.peer;
        let Some(p) = peer else {
            return Err(3);
        };
        if !reliable && n.drop_unreliable {
            return Ok(());
        }
        if let Some(other) = n.conns.get_mut(&p) {
            other.inbox.push_back(bytes.to_vec());
        }
        Ok(())
    }

    fn create_poll_group(&self) -> PollGroup {
        self.net.0.borrow_mut().handle()
    }

    fn destroy_poll_group(&self, _group: PollGroup) {}

    fn set_poll_group(&self, conn: Conn, group: PollGroup) -> bool {
        match self.net.0.borrow_mut().conns.get_mut(&conn) {
            Some(c) => {
                c.group = group;
                true
            }
            None => false,
        }
    }

    fn receive(&self, group: PollGroup) -> Vec<(Conn, Vec<u8>)> {
        let mut n = self.net.0.borrow_mut();
        let mut out = Vec::new();
        for (h, c) in n.conns.iter_mut() {
            if c.group == group {
                out.extend(c.inbox.drain(..).map(|m| (*h, m)));
            }
        }
        out
    }

    fn remote_steam_id(&self, identity: &[u8]) -> u64 {
        identity
            .get(..8)
            .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()))
    }
}

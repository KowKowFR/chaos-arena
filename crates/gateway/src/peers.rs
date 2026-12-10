//! The copies of `tasks`, called one by one: a preventive defence
//! (`TASKS_PEERS=<host>:<port>`, the headless service of every copy of
//! `tasks`, the spare one included).
//!
//! Without it, the gateway calls the `tasks` service and Kubernetes picks a
//! copy: a copy that is slow or failing, but still ready, keeps getting its
//! share of requests. With it, the gateway knows each copy (refreshed from
//! DNS every [`REFRESH_EVERY`]), sends each request to the next one in turn,
//! gives a copy [`ATTEMPT_TIMEOUT`] to answer, and on a failure (no answer,
//! a `5xx`) sets that copy aside for [`EJECTED_FOR`] and tries the next one.
//! That is a circuit breaker with outlier ejection.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Environment variable naming the copies of `tasks`, `host:port`.
pub const TASKS_PEERS_VAR: &str = "TASKS_PEERS";
/// How often the list of copies is read again from DNS.
pub const REFRESH_EVERY: Duration = Duration::from_secs(2);
/// How long one copy has to answer before the next one is tried.
pub const ATTEMPT_TIMEOUT: Duration = Duration::from_millis(300);
/// How long a failing copy is left aside.
pub const EJECTED_FOR: Duration = Duration::from_secs(10);
/// The most copies one request tries.
pub const MAX_ATTEMPTS: usize = 3;

#[derive(Debug, Default)]
struct State {
    peers: Vec<SocketAddr>,
    ejected: Vec<(SocketAddr, Instant)>,
}

/// The copies of `tasks` and which of them are set aside.
#[derive(Debug, Default)]
pub struct PeerPool {
    state: Mutex<State>,
    next: AtomicUsize,
}

impl PeerPool {
    /// A pool that reads `host_port` from DNS every [`REFRESH_EVERY`].
    /// Must be called in a Tokio runtime.
    pub fn start(host_port: String) -> Arc<Self> {
        let pool = Arc::new(Self::default());
        let refreshed = Arc::clone(&pool);
        tokio::spawn(async move {
            loop {
                match tokio::net::lookup_host(host_port.as_str()).await {
                    Ok(found) => refreshed.set_peers(found.collect()),
                    Err(error) => tracing::warn!(%error, "cannot resolve the copies of tasks"),
                }
                tokio::time::sleep(REFRESH_EVERY).await;
            }
        });
        pool
    }

    /// Replaces the list of copies, sorted so that the order is stable.
    pub fn set_peers(&self, mut peers: Vec<SocketAddr>) {
        peers.sort();
        peers.dedup();
        if let Ok(mut state) = self.state.lock() {
            state.peers = peers;
        }
    }

    /// The copies to try for one request, in order: the healthy ones from
    /// the next in turn, at most [`MAX_ATTEMPTS`]. When every copy is set
    /// aside, all of them, as a last resort. Empty when no copy is known.
    pub fn candidates(&self, now: Instant) -> Vec<SocketAddr> {
        let Ok(mut state) = self.state.lock() else {
            return Vec::new();
        };
        state.ejected.retain(|(_, until)| *until > now);
        let count = state.peers.len();
        if count == 0 {
            return Vec::new();
        }
        let start = self.next.fetch_add(1, Ordering::Relaxed) % count;
        let ordered = state.peers[start..]
            .iter()
            .chain(&state.peers[..start])
            .copied();
        let healthy: Vec<SocketAddr> = ordered
            .clone()
            .filter(|peer| !state.ejected.iter().any(|(gone, _)| gone == peer))
            .collect();
        let chosen = if healthy.is_empty() {
            ordered.collect()
        } else {
            healthy
        };
        chosen.into_iter().take(MAX_ATTEMPTS).collect()
    }

    /// Sets `peer` aside until `now` + [`EJECTED_FOR`].
    pub fn eject(&self, peer: SocketAddr, now: Instant) {
        if let Ok(mut state) = self.state.lock() {
            state.ejected.retain(|(gone, _)| *gone != peer);
            state.ejected.push((peer, now + EJECTED_FOR));
        }
        tracing::warn!(%peer, "copy of tasks set aside");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(last: u8) -> SocketAddr {
        SocketAddr::from(([10, 0, 0, last], 8080))
    }

    #[test]
    fn takes_the_copies_in_turn() {
        let pool = PeerPool::default();
        pool.set_peers(vec![addr(2), addr(1)]);
        let now = Instant::now();

        assert_eq!(pool.candidates(now), vec![addr(1), addr(2)]);
        assert_eq!(pool.candidates(now), vec![addr(2), addr(1)]);
    }

    #[test]
    fn leaves_a_failing_copy_aside_for_a_while() {
        let pool = PeerPool::default();
        pool.set_peers(vec![addr(1), addr(2)]);
        let now = Instant::now();
        pool.eject(addr(1), now);

        assert_eq!(pool.candidates(now), vec![addr(2)]);
        assert_eq!(pool.candidates(now), vec![addr(2)]);
        let later = now + EJECTED_FOR + Duration::from_millis(1);
        assert_eq!(pool.candidates(later).len(), 2);
    }

    #[test]
    fn tries_every_copy_when_all_are_aside_and_none_when_none_is_known() {
        let pool = PeerPool::default();
        assert!(pool.candidates(Instant::now()).is_empty());

        pool.set_peers(vec![addr(1), addr(2)]);
        let now = Instant::now();
        pool.eject(addr(1), now);
        pool.eject(addr(2), now);
        assert_eq!(pool.candidates(now).len(), 2);
    }
}

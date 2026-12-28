//! Whether the name of a tunnel exists (US-060). It is asked at the name servers
//! of the domain, never at a resolver: a resolver remembers "not found", also
//! for the visitor. The queries are not encrypted.
use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::{UdpSocket, lookup_host};
use tokio::time::{sleep, timeout};

/// The name servers of `trycloudflare.com`.
const SERVERS: [&str; 2] = ["marjory.ns.cloudflare.com", "kevin.ns.cloudflare.com"];
const PORT: u16 = 53;
const POLL: Duration = Duration::from_millis(500);
const QUERY: Duration = Duration::from_secs(1);
const LIMIT: Duration = Duration::from_secs(25);
/// Waited after both servers have the name.
const SETTLE: Duration = Duration::from_secs(1);

/// `true` when both name servers have `host`, `false` if 25 seconds pass before.
/// `host` was checked by `valid_host`.
pub(super) async fn exists(host: String) -> bool {
    wait(async {
        let servers = tokio::join!(address(SERVERS[0]), address(SERVERS[1]));
        both(servers.into(), &host).await;
    })
    .await
}

pub(super) async fn wait(found: impl Future<Output = ()>) -> bool {
    let found = timeout(LIMIT, found).await.is_ok();
    if found {
        sleep(SETTLE).await;
    }
    found
}

/// The IPv4 address of a name server, asked again until there is one.
async fn address(server: &str) -> SocketAddr {
    loop {
        if let Ok(mut found) = lookup_host((server, PORT)).await
            && let Some(address) = found.find(SocketAddr::is_ipv4)
        {
            return address;
        }
        sleep(POLL).await;
    }
}

/// Ask the two servers in turn, until each has said that the name exists.
async fn both(servers: [SocketAddr; 2], host: &str) {
    let mut said = [false; 2];
    for (turn, server) in servers.into_iter().enumerate().cycle() {
        said[turn] |= ask(server, host).await;
        if said == [true; 2] {
            return;
        }
        sleep(POLL).await;
    }
}

/// One query on a socket of its own, which receives only from `server`.
async fn ask(server: SocketAddr, host: &str) -> bool {
    let mut id = [0; 2];
    if getrandom::fill(&mut id).is_err() {
        return false;
    }
    let Some(query) = query(id, host) else {
        return false;
    };
    let answered = timeout(QUERY, async {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
        socket.connect(server).await?;
        socket.send(&query).await?;
        let mut reply = [0; 512];
        let length = socket.recv(&mut reply).await?;
        Ok::<_, io::Error>(reply.get(..length).is_some_and(|reply| answers(reply, id)))
    });
    matches!(answered.await, Ok(Ok(true)))
}

/// One question for the address (type A, class IN), without recursion.
fn query(id: [u8; 2], host: &str) -> Option<Vec<u8>> {
    let mut query = vec![id[0], id[1], 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in host.split('.') {
        query.push(u8::try_from(label.len()).ok()?);
        query.extend_from_slice(label.as_bytes());
    }
    query.extend_from_slice(&[0, 0, 1, 0, 1]);
    Some(query)
}

/// Only the header is read: a response to this query, without an error and with
/// an answer. Anything else means "not yet".
fn answers(reply: &[u8], id: [u8; 2]) -> bool {
    let Some(&[first, second, flags, code, _, _, high, low, ..]) = reply.first_chunk::<12>() else {
        return false;
    };
    [first, second] == id
        && flags & 0x80 != 0
        && code & 0x0f == 0
        && u16::from_be_bytes([high, low]) > 0
}

#[cfg(test)]
#[path = "name_tests.rs"]
mod tests;

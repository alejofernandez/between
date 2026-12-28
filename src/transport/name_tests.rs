//! Offline tests. Every query goes to a stand-in on 127.0.0.1.
use super::*;
use tokio::time::Instant;

const HOST: &str = "synthetic-demo.trycloudflare.com";

/// A response with one answer. Only its header is read.
fn found(query: &[u8]) -> Vec<u8> {
    let mut reply = query.to_vec();
    reply[2] = 0x84;
    reply[7] = 1;
    reply
}

fn missing(query: &[u8]) -> Vec<u8> {
    let mut reply = found(query);
    reply[3] = 3;
    reply
}

/// A name server. `reply` gets each query and its number, from 0.
async fn server(reply: impl Fn(&[u8], usize) -> Option<Vec<u8>> + Send + 'static) -> SocketAddr {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = socket.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buffer = [0; 512];
        for number in 0..=usize::MAX {
            let (length, from) = socket.recv_from(&mut buffer).await.unwrap();
            if let Some(reply) = reply(&buffer[..length], number) {
                socket.send_to(&reply, from).await.unwrap();
            }
        }
    });
    address
}

async fn finds(servers: [SocketAddr; 2], seconds: u64) -> bool {
    timeout(Duration::from_secs(seconds), both(servers, HOST))
        .await
        .is_ok()
}

#[tokio::test]
async fn both_servers_must_have_the_name() {
    let yes = server(|query, _| Some(found(query))).await;
    let other = server(|query, _| Some(found(query))).await;
    let silent = server(|_, _| None).await;
    let no = server(|query, _| Some(missing(query))).await;
    assert!(finds([yes, other], 3).await);
    for servers in [[yes, silent], [silent, yes], [yes, no], [no, yes]] {
        assert!(!finds(servers, 4).await);
    }
}

#[tokio::test]
async fn a_lost_query_or_a_later_name_is_asked_again() {
    let lost = server(|query, number| (number > 0).then(|| found(query))).await;
    let later = server(|query, number| {
        Some(if number > 0 {
            found(query)
        } else {
            missing(query)
        })
    })
    .await;
    assert!(finds([lost, later], 6).await);
}

#[tokio::test]
async fn an_answer_from_another_address_is_not_received() {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = socket.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buffer = [0; 512];
        let (length, from) = socket.recv_from(&mut buffer).await.unwrap();
        let other = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        other
            .send_to(&found(&buffer[..length]), from)
            .await
            .unwrap();
    });
    assert!(!ask(address, HOST).await);
}

#[test]
fn the_query_asks_one_address_without_recursion() {
    let mut expected = vec![7, 9, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    expected.extend_from_slice(b"\x0esynthetic-demo\x0dtrycloudflare\x03com\0\0\x01\0\x01");
    assert_eq!(query([7, 9], HOST), Some(expected));
    assert_eq!(query([7, 9], &"a".repeat(256)), None);
}

#[test]
fn only_a_response_to_this_query_with_an_answer_counts() {
    let id = [7, 9];
    let query = query(id, HOST).unwrap();
    let good = found(&query);
    assert!(answers(&good, id));
    assert!(answers(&good[..12], id));
    let changed = |at: usize, byte: u8| {
        let mut reply = good.clone();
        reply[at] = byte;
        reply
    };
    let mut without_response_bit = query.clone();
    without_response_bit[7] = 1;
    for reply in [
        changed(0, 8),
        changed(1, 8),
        missing(&query),
        changed(3, 2),
        changed(7, 0),
        query.clone(),
        without_response_bit,
        good[..11].to_vec(),
        good[..2].to_vec(),
        Vec::new(),
    ] {
        assert!(!answers(&reply, id), "{reply:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_wait_ends_after_25_seconds_or_1_second_after_the_name() {
    let start = Instant::now();
    assert!(!wait(std::future::pending()).await);
    assert_eq!(start.elapsed(), Duration::from_secs(25));

    let start = Instant::now();
    assert!(wait(sleep(Duration::from_secs(3))).await);
    assert_eq!(start.elapsed(), Duration::from_secs(4));
}

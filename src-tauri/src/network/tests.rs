//! Looking for a server one of Phyle's own daemons advertises, over the
//! loopback interface alone and on a port that isn't mDNS's, so nothing
//! reaches the network, Avahi or resolved.

use std::net::UdpSocket;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mdns_sd::{IfKind, ServiceDaemon, ServiceInfo};

use super::*;

/// A UDP port nothing is using, for this test's mDNS.
fn free_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .and_then(|socket| socket.local_addr())
        .map(|address| address.port())
        .expect("a free port")
}

/// A daemon on `port` that uses the loopback interface and nothing else.
fn loopback_daemon(port: u16) -> ServiceDaemon {
    let daemon = ServiceDaemon::new_with_port(port).expect("a daemon");
    daemon
        .disable_interface(IfKind::All)
        .expect("no interfaces");
    daemon
        .enable_interface(IfKind::LoopbackV4)
        .expect("the loopback interface");
    daemon
}

/// Waits up to five seconds for `done`.
fn eventually(mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    done()
}

#[test]
fn a_server_advertised_on_the_link_is_found_and_then_lost() {
    let port = free_port();
    let advertiser = loopback_daemon(port);
    let discovery = Discovery::default();
    let changes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&changes);
    discovery
        .start(
            || Ok(loopback_daemon(port)),
            move || {
                counted.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("start looking");
    assert!(discovery.is_looking());

    let advert = ServiceInfo::new(
        "_smb._tcp.local.",
        "Phyle Test",
        "phyle-test.local.",
        "127.0.0.1",
        4450,
        None,
    )
    .expect("an advert");
    let fullname = advert.get_fullname().to_string();
    advertiser.register(advert).expect("advertise");

    let found = |discovery: &Discovery| discovery.list(&[]);
    assert!(
        eventually(|| !found(&discovery).is_empty()),
        "the advertised server wasn't found"
    );
    assert_eq!(
        found(&discovery),
        vec![NetworkServer {
            id: "phyle-test.local".to_string(),
            name: "Phyle Test".to_string(),
            host: "phyle-test.local".to_string(),
            addresses: vec!["127.0.0.1".to_string()],
            services: vec![NetworkService {
                kind: ServiceKind::Smb,
                port: 4450,
                address: "smb://127.0.0.1:4450".to_string(),
                remote: None,
            }],
        }]
    );
    assert!(
        eventually(|| changes.load(Ordering::SeqCst) > 0),
        "the change wasn't reported"
    );

    advertiser.unregister(&fullname).expect("stop advertising");
    assert!(
        eventually(|| found(&discovery).is_empty()),
        "the server that went was still listed"
    );

    // Started twice is still the one search, and stopped is nothing.
    discovery
        .start(|| panic!("a second daemon"), || {})
        .expect("start again");
    discovery.stop();
    assert!(!discovery.is_looking());
    assert!(found(&discovery).is_empty());
    let _ = advertiser.shutdown();
}

#[test]
fn a_daemon_that_cant_start_is_an_error() {
    let discovery = Discovery::default();
    let error = discovery
        .start(
            || Err(Error::new(ErrorKind::Io, "no network".to_string())),
            || {},
        )
        .expect_err("it can't start");
    assert_eq!(error.message, "no network");
    assert!(!discovery.is_looking());
}

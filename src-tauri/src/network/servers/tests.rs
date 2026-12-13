use std::collections::HashMap;
use std::net::IpAddr;

use super::*;

fn ip(text: &str) -> IpAddr {
    text.parse().expect("an address")
}

fn resolved(instance: &str, kind: ServiceKind, host: &str, port: u16, addresses: &[&str]) -> Seen {
    Seen::Resolved {
        instance: instance.to_string(),
        kind,
        name: instance.split('.').next().unwrap_or(instance).to_string(),
        host: host.to_string(),
        port,
        addresses: addresses.iter().map(|text| ip(text)).collect(),
    }
}

fn removed(instance: &str) -> Seen {
    Seen::Removed {
        instance: instance.to_string(),
    }
}

fn smb(id: &str, endpoint: &str) -> RemoteConfig {
    RemoteConfig {
        id: id.to_string(),
        name: id.to_string(),
        scheme: "smb".to_string(),
        root: None,
        options: HashMap::from([("endpoint".to_string(), endpoint.to_string())]),
    }
}

fn sftp(id: &str, host: &str, port: Option<&str>) -> RemoteConfig {
    let mut options = HashMap::from([("host".to_string(), host.to_string())]);
    if let Some(port) = port {
        options.insert("port".to_string(), port.to_string());
    }
    RemoteConfig {
        id: id.to_string(),
        name: id.to_string(),
        scheme: "sftp".to_string(),
        root: None,
        options,
    }
}

const NAS: &str = "truenas._smb._tcp.local.";

/// The NAS as the spike saw it: its addresses arriving over three replies.
fn the_nas() -> Servers {
    let mut servers = Servers::default();
    assert!(servers.apply(resolved(NAS, ServiceKind::Smb, "truenas.local.", 445, &[])));
    assert!(servers.apply(resolved(
        NAS,
        ServiceKind::Smb,
        "truenas.local.",
        445,
        &["fd07:5a95:439c:4a61:38e0:4cff:fe68:11d6"]
    )));
    assert!(servers.apply(resolved(
        NAS,
        ServiceKind::Smb,
        "truenas.local.",
        445,
        &["10.0.0.20", "fe80::38e0:4cff:fe68:11d6"]
    )));
    servers
}

#[test]
fn the_types_phyle_reaches_are_known_and_others_are_not() {
    assert_eq!(
        ServiceKind::of_type("_smb._tcp.local."),
        Some(ServiceKind::Smb)
    );
    assert_eq!(
        ServiceKind::of_type("_SMB._tcp.local"),
        Some(ServiceKind::Smb)
    );
    assert_eq!(
        ServiceKind::of_type("_ssh._tcp.local."),
        Some(ServiceKind::Sftp)
    );
    assert_eq!(
        ServiceKind::of_type("_sftp-ssh._tcp.local."),
        Some(ServiceKind::Sftp)
    );
    assert_eq!(ServiceKind::of_type("_device-info._tcp.local."), None);
}

#[test]
fn a_service_resolved_as_its_addresses_arrive_is_one_server() {
    let servers = the_nas().list(&[]);

    assert_eq!(
        servers,
        vec![NetworkServer {
            id: "truenas.local".to_string(),
            name: "truenas".to_string(),
            host: "truenas.local".to_string(),
            addresses: vec![
                "10.0.0.20".to_string(),
                "fd07:5a95:439c:4a61:38e0:4cff:fe68:11d6".to_string(),
                "fe80::38e0:4cff:fe68:11d6".to_string(),
            ],
            services: vec![NetworkService {
                kind: ServiceKind::Smb,
                port: 445,
                address: "smb://10.0.0.20".to_string(),
                remote: None,
            }],
        }]
    );
}

#[test]
fn the_same_details_again_change_nothing() {
    let mut servers = the_nas();
    assert!(!servers.apply(resolved(
        NAS,
        ServiceKind::Smb,
        "truenas.local.",
        445,
        &["10.0.0.20"]
    )));
}

#[test]
fn smb_and_ssh_on_one_host_are_one_server_with_both() {
    let mut servers = the_nas();
    servers.apply(resolved(
        "truenas._ssh._tcp.local.",
        ServiceKind::Sftp,
        "TrueNAS.local.",
        22,
        &["10.0.0.20"],
    ));
    // The same SSH server advertised for SFTP too is listed once.
    servers.apply(resolved(
        "truenas._sftp-ssh._tcp.local.",
        ServiceKind::Sftp,
        "truenas.local.",
        22,
        &["10.0.0.20"],
    ));

    let listed = servers.list(&[]);
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0]
            .services
            .iter()
            .map(|service| (service.kind, service.address.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (ServiceKind::Smb, "smb://10.0.0.20"),
            (ServiceKind::Sftp, "sftp://10.0.0.20"),
        ]
    );
}

#[test]
fn a_removed_service_goes_and_then_its_server() {
    let mut servers = the_nas();
    servers.apply(resolved(
        "truenas._ssh._tcp.local.",
        ServiceKind::Sftp,
        "truenas.local.",
        22,
        &["10.0.0.20"],
    ));

    assert!(servers.apply(removed(NAS)));
    let listed = servers.list(&[]);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].services.len(), 1);
    assert_eq!(listed[0].services[0].kind, ServiceKind::Sftp);

    assert!(servers.apply(removed("truenas._ssh._tcp.local.")));
    assert!(servers.list(&[]).is_empty());
    assert!(!servers.apply(removed(NAS)), "nothing left to remove");
}

#[test]
fn a_service_that_moves_host_forgets_its_old_addresses() {
    let mut servers = the_nas();
    servers.apply(resolved(
        NAS,
        ServiceKind::Smb,
        "nas.local.",
        445,
        &["10.0.0.21"],
    ));

    let listed = servers.list(&[]);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "nas.local");
    assert_eq!(listed[0].addresses, vec!["10.0.0.21".to_string()]);
}

#[test]
fn addresses_are_ipv4_then_ipv6_then_link_local_then_the_name() {
    let mut servers = Servers::default();
    servers.apply(resolved(
        "box._ssh._tcp.local.",
        ServiceKind::Sftp,
        "box.local.",
        2222,
        &["fe80::1", "2001:db8::5"],
    ));
    let listed = servers.list(&[]);
    assert_eq!(listed[0].addresses, vec!["2001:db8::5", "fe80::1"]);
    assert_eq!(listed[0].services[0].address, "sftp://[2001:db8::5]:2222");

    // Link-local alone needs an interface to reach, so the name is used.
    let mut servers = Servers::default();
    servers.apply(resolved(
        "box._smb._tcp.local.",
        ServiceKind::Smb,
        "box.local.",
        445,
        &["fe80::1"],
    ));
    assert_eq!(servers.list(&[])[0].services[0].address, "smb://box.local");

    let mut servers = Servers::default();
    servers.apply(resolved(
        "box._smb._tcp.local.",
        ServiceKind::Smb,
        "box.local.",
        445,
        &[],
    ));
    assert_eq!(servers.list(&[])[0].services[0].address, "smb://box.local");
}

#[test]
fn servers_are_listed_by_name() {
    let mut servers = Servers::default();
    for (name, host) in [
        ("zeta", "z.local."),
        ("Alpha", "a.local."),
        ("beta", "b.local."),
    ] {
        servers.apply(Seen::Resolved {
            instance: format!("{name}._smb._tcp.local."),
            kind: ServiceKind::Smb,
            name: name.to_string(),
            host: host.to_string(),
            port: 445,
            addresses: vec![],
        });
    }
    let names: Vec<String> = servers
        .list(&[])
        .into_iter()
        .map(|server| server.name)
        .collect();
    assert_eq!(names, vec!["Alpha", "beta", "zeta"]);
}

#[test]
fn what_anything_on_the_network_can_advertise_is_capped() {
    let mut servers = Servers::default();
    servers.apply(Seen::Resolved {
        instance: "long._smb._tcp.local.".to_string(),
        kind: ServiceKind::Smb,
        name: "x".repeat(500),
        host: "long.local.".to_string(),
        port: 445,
        addresses: vec![],
    });
    assert_eq!(servers.list(&[])[0].name.chars().count(), NAME_MAX);

    let mut servers = Servers::default();
    for n in 0..(MAX_ADVERTS + 50) {
        servers.apply(resolved(
            &format!("s{n}._smb._tcp.local."),
            ServiceKind::Smb,
            &format!("s{n}.local."),
            445,
            &[],
        ));
    }
    assert_eq!(servers.adverts.len(), MAX_ADVERTS);
    assert_eq!(servers.list(&[]).len(), MAX_SERVERS);

    // A host with no name can't be told apart, so it isn't kept.
    let mut servers = Servers::default();
    assert!(!servers.apply(resolved(
        "x._smb._tcp.local.",
        ServiceKind::Smb,
        ".",
        445,
        &[]
    )));
}

#[test]
fn a_saved_remote_for_the_whole_server_matches_and_a_share_does_not() {
    let servers = the_nas();
    let remote_of = |saved: &[RemoteConfig]| servers.list(saved)[0].services[0].remote.clone();

    // A share is one folder of the server, not the server.
    assert_eq!(
        remote_of(&[smb("nas-media", "smb://10.0.0.20/Media")]),
        None
    );
    assert_eq!(
        remote_of(&[
            smb("nas-media", "smb://10.0.0.20/Media"),
            smb("nas", "smb://justin@10.0.0.20")
        ]),
        Some("nas".to_string())
    );
    // By its name, with or without .local, in any case.
    assert_eq!(
        remote_of(&[smb("by-name", "smb://TrueNAS")]),
        Some("by-name".to_string())
    );
    assert_eq!(
        remote_of(&[smb("by-local", "smb://truenas.local/")]),
        Some("by-local".to_string())
    );
    // By its IPv6 address.
    assert_eq!(
        remote_of(&[smb(
            "by-v6",
            "smb://[fd07:5a95:439c:4a61:38e0:4cff:fe68:11d6]"
        )]),
        Some("by-v6".to_string())
    );
    // Another server, another port or another protocol isn't this one.
    assert_eq!(remote_of(&[smb("other", "smb://10.0.0.21")]), None);
    assert_eq!(remote_of(&[smb("port", "smb://10.0.0.20:4450")]), None);
    assert_eq!(remote_of(&[sftp("ssh", "10.0.0.20", None)]), None);
    // When two match, the answer is the same every time.
    assert_eq!(
        remote_of(&[smb("b", "smb://10.0.0.20"), smb("a", "smb://truenas")]),
        Some("a".to_string())
    );
}

#[test]
fn a_saved_sftp_remote_matches_by_host_and_port() {
    let mut servers = Servers::default();
    servers.apply(resolved(
        "music._ssh._tcp.local.",
        ServiceKind::Sftp,
        "music.local.",
        22,
        &["10.0.0.62"],
    ));
    let remote_of = |saved: &[RemoteConfig]| servers.list(saved)[0].services[0].remote.clone();

    assert_eq!(
        remote_of(&[sftp("music", "10.0.0.62", None)]),
        Some("music".to_string())
    );
    assert_eq!(
        remote_of(&[sftp("music", "music", Some("22"))]),
        Some("music".to_string())
    );
    assert_eq!(
        remote_of(&[sftp("other-port", "10.0.0.62", Some("2222"))]),
        None
    );
    assert_eq!(remote_of(&[smb("smb", "smb://10.0.0.62")]), None);
}

#[test]
fn a_saved_sftp_remote_matches_where_its_ssh_settings_send_it() {
    let mut servers = Servers::default();
    servers.apply(resolved(
        "hermes._ssh._tcp.local.",
        ServiceKind::Sftp,
        "hermes.local.",
        22,
        &["10.0.0.152"],
    ));
    let agents = sftp("agents", "agents", None);
    let remote_of = |ssh: &SshHosts| {
        servers.list_with(std::slice::from_ref(&agents), ssh)[0].services[0]
            .remote
            .clone()
    };
    let learned = |hostname: &str, port: u16, asked: Asked| {
        SshHosts::from([(
            "agents".to_string(),
            SshHost {
                asked,
                hostname: hostname.to_string(),
                port,
            },
        )])
    };
    let as_saved: Asked = ("agents".to_string(), None, None);

    assert_eq!(
        remote_of(&SshHosts::new()),
        None,
        "an alias alone names nothing here"
    );
    assert_eq!(
        remote_of(&learned("10.0.0.152", 22, as_saved.clone())),
        Some("agents".to_string())
    );
    assert_eq!(
        remote_of(&learned("hermes.local", 22, as_saved.clone())),
        Some("agents".to_string())
    );
    assert_eq!(
        remote_of(&learned("10.0.0.152", 2222, as_saved)),
        None,
        "the settings' port counts"
    );
    assert_eq!(
        remote_of(&learned("10.0.0.152", 22, ("box".to_string(), None, None))),
        None,
        "an answer for what the remote saved before an edit doesn't count"
    );
}

#[test]
fn a_found_server_is_named_by_its_local_name_only_where_it_resolves_to_it() {
    let addresses = ["10.0.0.20".to_string(), "fd07::1".to_string()];
    assert_eq!(
        named_address(
            ServiceKind::Smb,
            445,
            "truenas.local.",
            &addresses,
            &[ip("10.0.0.20")]
        ),
        Some("smb://truenas.local".to_string())
    );
    assert_eq!(
        named_address(
            ServiceKind::Sftp,
            2222,
            "box.local",
            &addresses,
            &[ip("fd07::1")]
        ),
        Some("sftp://box.local:2222".to_string())
    );
    assert_eq!(
        named_address(ServiceKind::Smb, 445, "truenas.local", &addresses, &[]),
        None,
        "a name that doesn't resolve"
    );
    assert_eq!(
        named_address(
            ServiceKind::Smb,
            445,
            "truenas.local",
            &addresses,
            &[ip("10.0.0.99")]
        ),
        None,
        "a name that resolves somewhere else"
    );
}

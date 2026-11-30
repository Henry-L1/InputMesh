//! Integration test that runs two isolated InputMesh nodes against each
//! other over a real TCP connection.
//!
//! The nodes keep their own identity files, complete a Noise XX handshake,
//! exchange protocol messages and record each other as a trusted peer. The
//! test does not use mDNS so that it stays deterministic.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use inputmesh_lib::config::{AppConfig, TrustedPeerConfig};
use inputmesh_lib::crypto::{
    NoiseStaticKeypair, generate_static_keypair, perform_initiator_handshake,
    perform_responder_handshake, read_wire_message, write_wire_message,
};
use inputmesh_lib::model::SharingSettings;
use inputmesh_lib::protocol::{
    Hello, Message, Platform, Pong, ScreenDescriptor, Screens, WireMessage,
};
use tempfile::tempdir;
use tokio::net::{TcpListener, TcpStream};
use uuid::Uuid;

/// One isolated InputMesh node with its own identity file.
struct Node {
    device_id: Uuid,
    keys: NoiseStaticKeypair,
    config_path: PathBuf,
}

impl Node {
    fn create(directory: &Path, name: &str) -> Self {
        let device_id = Uuid::new_v4();
        let keys = generate_static_keypair().expect("a static key pair is generated");
        let config = AppConfig::new(device_id, keys.private);
        let config_path = directory.join(format!("{name}.json"));
        config
            .save_atomic(&config_path)
            .expect("the config is written");
        Self {
            device_id,
            keys,
            config_path,
        }
    }

    fn hello(&self, version: &str) -> WireMessage {
        WireMessage::new(Message::Hello(Hello {
            device_id: self.device_id.to_string(),
            device_name: "Test node".into(),
            platform: Platform::Macos,
            os_version: "15.6".into(),
            app_version: version.into(),
            capabilities: vec!["screens-v1".into(), "layout-v1".into(), "input-v1".into()],
        }))
    }

    fn trust(&self, peer: &Node, fingerprint: &str) -> Result<(), String> {
        let mut config = AppConfig::load(&self.config_path).map_err(|error| error.to_string())?;
        config.upsert_trusted_peer(TrustedPeerConfig {
            device_id: peer.device_id,
            name: "Test node".into(),
            noise_static_public_key: peer.keys.public,
            fingerprint: fingerprint.into(),
            trusted_at: 1_725_000_000_000,
            last_seen_at: None,
            last_known_address: None,
        });
        config
            .save_atomic(&self.config_path)
            .map_err(|error| error.to_string())
    }

    fn load(&self) -> AppConfig {
        AppConfig::load(&self.config_path).expect("the config is readable")
    }
}

#[tokio::test]
async fn two_isolated_nodes_handshake_and_exchange_messages() {
    let directory = tempdir().expect("a temporary directory");
    let initiator = Node::create(directory.path(), "initiator");
    let responder = Node::create(directory.path(), "responder");

    // Every node keeps its own identity file.
    let initiator_config = initiator.load();
    let responder_config = responder.load();
    assert_ne!(initiator_config.device_id, responder_config.device_id);
    assert_ne!(
        initiator_config.noise_static_private_key,
        responder_config.noise_static_private_key
    );

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a loopback port");
    let address: SocketAddr = listener.local_addr().expect("the bound address");

    let initiator_device_id = initiator.device_id;
    let responder_private = responder.keys.private;
    let responder_hello = responder.hello("0.1.6");
    let responder_device_id = responder.device_id;
    let responder_public_key = responder.keys.public;

    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("the client connects");
        let mut session = perform_responder_handshake(&mut stream, &responder_private)
            .await
            .expect("the responder handshake completes");

        let hello = read_wire_message(&mut session, &mut stream)
            .await
            .expect("the client hello arrives");
        let WireMessage {
            message: Message::Hello(client_hello),
            ..
        } = hello
        else {
            panic!("the client introduces itself with a hello");
        };
        assert_eq!(client_hello.device_id, initiator_device_id.to_string());
        write_wire_message(&mut session, &mut stream, &responder_hello)
            .await
            .expect("the server hello is sent");
        write_wire_message(
            &mut session,
            &mut stream,
            &WireMessage::new(Message::Screens(Screens {
                revision: 1,
                screens: vec![ScreenDescriptor {
                    screen_id: "responder:display-1".into(),
                    name: "Display".into(),
                    origin_x: 0,
                    origin_y: 0,
                    width_px: 2560,
                    height_px: 1440,
                    scale_factor: 2.0,
                    primary: true,
                    enabled: true,
                }],
            })),
        )
        .await
        .expect("the screen inventory is sent");

        let ping = read_wire_message(&mut session, &mut stream)
            .await
            .expect("the ping arrives");
        let WireMessage {
            message: Message::Ping(ping),
            ..
        } = ping
        else {
            panic!("the client sends a ping");
        };
        write_wire_message(
            &mut session,
            &mut stream,
            &WireMessage::new(Message::Pong(Pong { nonce: ping.nonce })),
        )
        .await
        .expect("the pong is sent");

        (
            session.handshake_hash().to_vec(),
            session.pairing_code().to_string(),
        )
    });

    let mut client_stream = TcpStream::connect(address)
        .await
        .expect("the client connects");
    let mut client_session =
        perform_initiator_handshake(&mut client_stream, &initiator.keys.private)
            .await
            .expect("the initiator handshake completes");

    write_wire_message(
        &mut client_session,
        &mut client_stream,
        &initiator.hello("0.1.6"),
    )
    .await
    .expect("the client hello is sent");

    let hello = read_wire_message(&mut client_session, &mut client_stream)
        .await
        .expect("the server hello arrives");
    let WireMessage {
        message: Message::Hello(hello),
        ..
    } = hello
    else {
        panic!("the server answers with a hello");
    };
    assert_eq!(hello.device_id, responder_device_id.to_string());

    let screens = read_wire_message(&mut client_session, &mut client_stream)
        .await
        .expect("the screen inventory arrives");
    let WireMessage {
        message: Message::Screens(screens),
        ..
    } = screens
    else {
        panic!("the server sends its screens");
    };
    assert_eq!(screens.screens.len(), 1);
    assert_eq!(screens.screens[0].screen_id, "responder:display-1");

    write_wire_message(
        &mut client_session,
        &mut client_stream,
        &WireMessage::new(Message::Ping(inputmesh_lib::protocol::Ping { nonce: 42 })),
    )
    .await
    .expect("the ping is sent");
    let pong = read_wire_message(&mut client_session, &mut client_stream)
        .await
        .expect("the pong arrives");
    let WireMessage {
        message: Message::Pong(pong),
        ..
    } = pong
    else {
        panic!("the server answers with a pong");
    };
    assert_eq!(pong.nonce, 42);

    let (server_hash, server_code) = server.await.expect("the server task finishes");

    // Both sides derive the same short authentication string.
    assert_eq!(client_session.handshake_hash(), server_hash.as_slice());
    assert_eq!(client_session.pairing_code(), server_code);
    assert_eq!(client_session.pairing_code().len(), 8);

    // The static keys are the ones both nodes recorded on disk.
    assert_eq!(client_session.remote_static_key(), &responder_public_key);

    // Pairing records the peer, and the record survives a restart.
    let fingerprint = format!("{:02X?}", client_session.remote_static_key());
    initiator
        .trust(&responder, &fingerprint)
        .expect("the peer is trusted");
    let reloaded = initiator.load();
    let trusted = reloaded
        .trusted_peer(responder.device_id)
        .expect("the peer is still trusted");
    assert_eq!(trusted.noise_static_public_key, responder.keys.public);
    assert_eq!(trusted.fingerprint, fingerprint);
    assert_eq!(reloaded.settings, SharingSettings::default());
}

//! TLS and plain HTTP on one port.

mod common;

use std::io::Write;
use std::net::TcpStream;
use std::sync::Arc;

use common::{Server, ok};
use mnemosyne::server::Certificate;
use rcgen::{CertifiedKey, generate_simple_self_signed};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

/// The serial number of the certificate `server` shows whoever trusts `trusted`.
fn handshake(server: &Server, trusted: &CertifiedKey<rcgen::KeyPair>) -> Result<Vec<u8>, String> {
    let mut roots = RootCertStore::empty();
    roots.add(trusted.cert.der().clone()).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from("localhost").unwrap();
    let connection = ClientConnection::new(Arc::new(config), name).unwrap();
    let address = server.url.strip_prefix("http://").unwrap();
    let mut stream = StreamOwned::new(connection, TcpStream::connect(address).unwrap());
    let request = "GET /healthz HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n";
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut answer = String::new();
    let _ = std::io::Read::read_to_string(&mut stream, &mut answer);
    assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
    let shown = stream.conn.peer_certificates().unwrap()[0].to_vec();
    Ok(shown)
}

#[test]
fn one_port_speaks_tls_and_plain_http_and_takes_up_a_renewed_certificate() {
    let dir = tempfile::tempdir().unwrap();
    let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
    let write = || {
        let made = generate_simple_self_signed(["localhost".to_owned()]).unwrap();
        std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
        std::fs::write(&cert, made.cert.pem()).unwrap();
        made
    };
    let first = write();
    let server = Server::with_tls(Certificate::load(&cert, &key).unwrap());
    assert_eq!(
        handshake(&server, &first).unwrap(),
        first.cert.der().to_vec()
    );
    ok(server.client("bank").init().unwrap());

    // a peer that says nothing holds up nobody
    let _silent = TcpStream::connect(server.url.strip_prefix("http://").unwrap()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let renewed = write();
    assert_eq!(
        handshake(&server, &renewed).unwrap(),
        renewed.cert.der().to_vec()
    );
    assert!(handshake(&server, &first).is_err(), "the old one is gone");
}

#[test]
fn a_key_that_is_not_the_certificates_is_refused_at_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
    let make = || generate_simple_self_signed(["localhost".to_owned()]).unwrap();
    std::fs::write(&cert, make().cert.pem()).unwrap();
    std::fs::write(&key, make().signing_key.serialize_pem()).unwrap();
    assert!(Certificate::load(&cert, &key).is_err());
    assert!(Certificate::load(&cert, &dir.path().join("none")).is_err());
}

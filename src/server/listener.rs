//! Connections, with TLS where the peer asks for it. One port serves both: a TLS connection
//! starts with a handshake record, and no HTTP request starts with that byte.

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::extract::connect_info::Connected;
use axum::serve::IncomingStream;
use rustls::ServerConfig;
use rustls::crypto::{CryptoProvider, ring};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_util::either::Either;

/// The first byte of a TLS handshake record.
const HANDSHAKE_RECORD: u8 = 0x16;

/// How long a peer may take to say its first byte and finish its handshake.
const PATIENCE: Duration = Duration::from_secs(10);

/// A certificate chain and its key, as PEM files. They are read again whenever they change, so
/// a renewal needs no restart.
#[derive(Debug)]
pub struct Certificate {
    cert: PathBuf,
    key: PathBuf,
    provider: Arc<CryptoProvider>,
    current: Mutex<Loaded>,
}

#[derive(Debug)]
struct Loaded {
    /// Both files' modification times when last read.
    stamp: Option<[SystemTime; 2]>,
    key: Arc<CertifiedKey>,
}

impl Certificate {
    pub fn load(cert: &Path, key: &Path) -> Result<Self, String> {
        let provider = Arc::new(ring::default_provider());
        let current = Mutex::new(Loaded {
            stamp: stamp(cert, key),
            key: read(cert, key, &provider)?,
        });
        Ok(Self {
            cert: cert.to_owned(),
            key: key.to_owned(),
            provider,
            current,
        })
    }

    pub(super) fn acceptor(self) -> TlsAcceptor {
        let mut config = ServerConfig::builder_with_provider(Arc::clone(&self.provider))
            .with_safe_default_protocol_versions()
            .expect("ring supports the default versions")
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(self));
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        TlsAcceptor::from(Arc::new(config))
    }
}

impl ResolvesServerCert for Certificate {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let stamp = stamp(&self.cert, &self.key);
        let mut current = self
            .current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if stamp != current.stamp {
            match read(&self.cert, &self.key, &self.provider) {
                Ok(key) => *current = Loaded { stamp, key },
                // likely half written: the next handshake reads it again
                Err(error) => eprintln!("mnemosyned: keeping the certificate in use: {error}"),
            }
        }
        Some(Arc::clone(&current.key))
    }
}

fn stamp(cert: &Path, key: &Path) -> Option<[SystemTime; 2]> {
    let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    Some([modified(cert)?, modified(key)?])
}

fn read(cert: &Path, key: &Path, provider: &CryptoProvider) -> Result<Arc<CertifiedKey>, String> {
    let chain = CertificateDer::pem_file_iter(cert)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|error| format!("{}: {error}", cert.display()))?;
    if chain.is_empty() {
        return Err(format!("{} holds no certificate", cert.display()));
    }
    let private =
        PrivateKeyDer::from_pem_file(key).map_err(|error| format!("{}: {error}", key.display()))?;
    let certified = CertifiedKey::from_der(chain, private, provider)
        .map_err(|error| format!("{} and {}: {error}", cert.display(), key.display()))?;
    Ok(Arc::new(certified))
}

type Connection = Either<TcpStream, TlsStream<TcpStream>>;

/// Connections ready to serve. Each gets ready in a task of its own, so a peer that stalls in
/// its handshake holds up nobody else.
pub struct Listener {
    ready: mpsc::Receiver<(Connection, SocketAddr)>,
    local: SocketAddr,
}

impl Listener {
    pub fn new(listener: TcpListener, tls: Option<TlsAcceptor>) -> io::Result<Self> {
        let local = listener.local_addr()?;
        let (sender, ready) = mpsc::channel(16);
        tokio::spawn(async move {
            loop {
                let (stream, peer) = tokio::select! {
                    accepted = listener.accept() => match accepted {
                        Ok(accepted) => accepted,
                        Err(error) => {
                            eprintln!("mnemosyned: cannot accept on {local}: {error}");
                            tokio::time::sleep(Duration::from_secs(1)).await;
                            continue;
                        }
                    },
                    () = sender.closed() => return,
                };
                let _ = stream.set_nodelay(true);
                let (sender, tls) = (sender.clone(), tls.clone());
                tokio::spawn(async move {
                    if let Ok(Ok(connection)) = timeout(PATIENCE, prepare(stream, tls)).await {
                        let _ = sender.send((connection, peer)).await;
                    }
                });
            }
        });
        Ok(Self { ready, local })
    }
}

async fn prepare(stream: TcpStream, tls: Option<TlsAcceptor>) -> io::Result<Connection> {
    let Some(tls) = tls else {
        return Ok(Either::Left(stream));
    };
    let mut first = [0];
    stream.peek(&mut first).await?;
    match first {
        [HANDSHAKE_RECORD] => tls.accept(stream).await.map(Either::Right),
        _ => Ok(Either::Left(stream)),
    }
}

impl axum::serve::Listener for Listener {
    type Io = Connection;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.ready.recv().await {
            Some(ready) => ready,
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok(self.local)
    }
}

/// The other end of a request's connection.
#[derive(Clone, Copy, Debug)]
pub struct Peer {
    pub address: SocketAddr,
    pub tls: bool,
}

impl Connected<IncomingStream<'_, Listener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, Listener>) -> Self {
        Self {
            address: *stream.remote_addr(),
            tls: matches!(stream.io(), Either::Right(_)),
        }
    }
}

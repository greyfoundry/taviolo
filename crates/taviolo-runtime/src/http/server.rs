//! Owned, bounded TLS connections over maintained Rustls/Hyper implementations.
use super::{BrowserAuth, TlsIdentity};
use axum::Router;
use futures_util::{StreamExt, stream::FuturesUnordered};
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use std::{fmt, net::SocketAddr, num::NonZeroU16, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpListener,
    time::timeout,
};
use tokio_rustls::TlsAcceptor;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const HEADER_TIMEOUT: Duration = Duration::from_secs(5);
const DRAIN_TIMEOUT: Duration = Duration::from_secs(10);

/// Fixed failures without addresses or underlying networking errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerError {
    InvalidLimits,
    Bind,
    LocalAddress,
    Accept,
}
impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLimits => "invalid TLS connection limit",
            Self::Bind => "TLS listener bind failed",
            Self::LocalAddress => "TLS listener address unavailable",
            Self::Accept => "TLS listener accept failed",
        })
    }
}
impl std::error::Error for ServerError {}

/// A bound TLS-only listener. No connection is serviced until `serve_until`.
///
/// This is native host composition, not a CLI/configuration or deployment
/// profile. The host retains its StoreOwner throughout serving, then awaits
/// native shutdown after this transport finishes. Network cancellation never
/// proves native password/SQLite work was rolled back or never committed.
pub struct BrowserServer {
    listener: TcpListener,
    identity: TlsIdentity,
    max_connections: u16,
}
impl fmt::Debug for BrowserServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BrowserServer([REDACTED])")
    }
}
impl BrowserServer {
    /// Binds an explicit numeric address with an already-validated identity.
    ///
    /// `max_connections` is 1..=1024. It bounds all owned connection futures,
    /// including TLS handshakes. Excess accepted sockets close immediately;
    /// no waiting admission queue is created. The kernel backlog is OS-managed.
    /// Port zero is allowed for caller-controlled ephemeral listeners.
    ///
    /// Requires a Tokio runtime with I/O and timers enabled. No DNS, implicit
    /// listen defaults, HTTP listener or proxy trust is installed.
    ///
    /// # Errors
    /// Invalid limits or bind failures return fixed, address-free errors.
    pub async fn bind(
        address: SocketAddr,
        identity: TlsIdentity,
        max_connections: NonZeroU16,
    ) -> Result<Self, ServerError> {
        if max_connections.get() > 1024 {
            return Err(ServerError::InvalidLimits);
        }
        let listener = TcpListener::bind(address)
            .await
            .map_err(|_| ServerError::Bind)?;
        Ok(Self {
            listener,
            identity,
            max_connections: max_connections.get(),
        })
    }

    /// Explicit caller access to the bound address, including an ephemeral port.
    ///
    /// # Errors
    /// Underlying networking diagnostics are omitted.
    pub fn local_addr(&self) -> Result<SocketAddr, ServerError> {
        self.listener
            .local_addr()
            .map_err(|_| ServerError::LocalAddress)
    }

    /// Serves only the native-backed BrowserAuth routes until shutdown.
    ///
    /// Connections are owned futures, with no detached networking tasks. TLS
    /// handshakes have 5s, followed by at most 30s for HTTP. Hyper limits header
    /// reading to 5s, 32 fields and a 16KiB parser buffer; BrowserAuth adds its
    /// stricter decoded header/body/admission policy. HTTP/1.1 only, one request
    /// per connection, no upgrades, implicit forwarding or plaintext fallback.
    ///
    /// Shutdown first drops the listener, drains for at most 10s, then drops
    /// remaining connection futures/sockets before returning. Forced closure
    /// may interrupt response delivery without a graceful TLS close. Dropping
    /// this future also drops its network state; the caller must still retain
    /// native ownership until separately acknowledged StoreOwner shutdown.
    ///
    /// # Errors
    /// Accept failure also stops and drains before returning a fixed error.
    /// Individual TLS/HTTP failures close only that connection, without logs.
    pub async fn serve_until(
        self,
        auth: BrowserAuth,
        shutdown: impl Future<Output = ()>,
    ) -> Result<(), ServerError> {
        let Self {
            listener,
            identity,
            max_connections,
        } = self;
        let acceptor = identity.acceptor();
        let router = auth.router();
        let mut active = FuturesUnordered::new();
        tokio::pin!(shutdown);
        let result = loop {
            tokio::select! {
                biased;
                _ = &mut shutdown => break Ok(()),
                _ = active.next(), if !active.is_empty() => {},
                accepted = listener.accept() => {
                    let (stream, _) = match accepted {
                        Ok(accepted) => accepted,
                        Err(_) => break Err(ServerError::Accept),
                    };
                    if active.len() < usize::from(max_connections) {
                        active.push(connection(stream, acceptor.clone(), router.clone()));
                    }
                }
            }
        };
        drop(listener);
        drain(active).await;
        result
    }
}

async fn drain<F: Future<Output = ()>>(mut active: FuturesUnordered<F>) {
    let _ = timeout(DRAIN_TIMEOUT, async {
        while active.next().await.is_some() {}
    })
    .await;
    drop(active);
}

async fn connection<I: AsyncRead + AsyncWrite + Unpin>(
    stream: I,
    acceptor: TlsAcceptor,
    router: Router,
) {
    let Ok(Ok(stream)) = timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await else {
        return;
    };
    let mut builder = hyper::server::conn::http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_TIMEOUT)
        .max_headers(32)
        .max_buf_size(16_384)
        .keep_alive(false);
    let _ = timeout(
        HTTP_TIMEOUT,
        builder.serve_connection(TokioIo::new(stream), TowerToHyperService::new(router)),
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::{ClientConfig, RootCertStore};
    use rustls_pki_types::ServerName;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use tokio::{io::AsyncWriteExt, time::Instant};
    use tokio_rustls::TlsConnector;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap()
    }
    fn tls() -> (TlsAcceptor, TlsConnector) {
        let root = tempfile::tempdir().unwrap();
        let generated = rcgen::generate_simple_self_signed(vec!["taviolo.test".into()]).unwrap();
        let cert = root.path().join("cert.pem");
        let key = root.path().join("key.pem");
        std::fs::write(&cert, generated.cert.pem()).unwrap();
        std::fs::write(&key, generated.signing_key.serialize_pem()).unwrap();
        let identity = TlsIdentity::from_files(&cert, &key).unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(generated.cert.der().clone()).unwrap();
        let config = ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
        (identity.acceptor(), TlsConnector::from(Arc::new(config)))
    }
    #[test]
    fn pending_handshake_is_closed_at_its_deadline() {
        let (acceptor, _) = tls();
        runtime().block_on(async {
            let (stream, _peer) = tokio::io::duplex(16384);
            let start = Instant::now();
            timeout(
                Duration::from_secs(6),
                connection(stream, acceptor, Router::new()),
            )
            .await
            .expect("handshake deadline missing");
            assert_eq!(Instant::now() - start, HANDSHAKE_TIMEOUT);
        });
    }
    #[test]
    fn tls_header_and_total_http_deadlines_are_enforced() {
        for pending_handler in [false, true] {
            let (acceptor, connector) = tls();
            runtime().block_on(async {
                let (stream,peer)=tokio::io::duplex(16384);
                let app=Router::new().route("/",axum::routing::get(|| async {std::future::pending::<&'static str>().await}));
                let serving=connection(stream,acceptor,app);
                let client=async move {
                    let mut stream=connector.connect(ServerName::try_from("taviolo.test").unwrap(),peer).await.unwrap();
                    let request: &[u8]=if pending_handler {b"GET / HTTP/1.1\r\nHost: taviolo.test\r\n\r\n"} else {b"GET / HTTP/1.1\r\nHost:"};
                    stream.write_all(request).await.unwrap();
                    stream.flush().await.unwrap();
                    std::future::pending::<()>().await;
                };
                let start=Instant::now();
                tokio::pin!(client);
                timeout(Duration::from_secs(32),async {
                    tokio::select! { _=serving=>{}, _=&mut client=>panic!("client unexpectedly ended") }
                }).await.expect("HTTP deadline missing");
                assert_eq!(Instant::now()-start,if pending_handler {HTTP_TIMEOUT} else {HEADER_TIMEOUT});
            });
        }
    }
    #[test]
    fn forced_drain_drops_every_owned_future_before_return() {
        struct Marker(Arc<AtomicBool>);
        impl Drop for Marker {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        runtime().block_on(async {
            let dropped = Arc::new(AtomicBool::new(false));
            let marker = Marker(dropped.clone());
            let active = FuturesUnordered::new();
            active.push(async move {
                let _marker = marker;
                std::future::pending::<()>().await
            });
            let start = Instant::now();
            timeout(Duration::from_secs(11), drain(active))
                .await
                .expect("drain deadline missing");
            assert_eq!(Instant::now() - start, DRAIN_TIMEOUT);
            assert!(
                dropped.load(Ordering::SeqCst),
                "connection future leaked after shutdown"
            );
        });
    }
}

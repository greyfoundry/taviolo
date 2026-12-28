use super::{
    Authorization, Event, HttpCompletion, HttpDns, HttpError, HttpLimits, HttpPhase,
    HttpResponseInfo, NetworkPolicy, Output, SourceUri, policy::Target,
};
use hickory_resolver::{
    Resolver,
    config::{LookupIpStrategy, NameServerConfig, ResolveHosts, ResolverConfig},
    net::runtime::TokioRuntimeProvider,
};
use http_body_util::{BodyExt, Empty};
use hyper::{Request, body::Bytes, header};
use hyper_util::rt::TokioIo;
use rustls::ClientConfig;
use rustls_pki_types::ServerName;
use std::{
    future::Future,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, SystemTime},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    time::timeout,
};
use tokio_rustls::TlsConnector;

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

pub(super) struct Network {
    policy: Arc<NetworkPolicy>,
    tls: Arc<ClientConfig>,
    limits: HttpLimits,
    resolver: Result<Resolver<TokioRuntimeProvider>, HttpError>,
}
impl Network {
    pub fn new(
        policy: Arc<NetworkPolicy>,
        tls: Arc<ClientConfig>,
        limits: HttpLimits,
        dns: HttpDns,
    ) -> Self {
        // Trusted host configuration is read once at worker startup. Numeric and
        // pinned endpoints remain usable when system DNS configuration is absent.
        let resolver = (|| {
            let mut builder = match dns.0 {
                Some(address) => {
                    let mut server = NameServerConfig::udp_and_tcp(address.ip());
                    for connection in &mut server.connections {
                        connection.port = address.port();
                    }
                    Resolver::builder_with_config(
                        ResolverConfig::from_name_servers(vec![server]),
                        TokioRuntimeProvider::default(),
                    )
                }
                None => Resolver::builder_tokio().map_err(|_| HttpError::DnsUnavailable)?,
            };
            let options = builder.options_mut();
            options.timeout = limits.phase;
            options.attempts = 1;
            options.num_concurrent_reqs = 1;
            options.max_active_requests = usize::from(limits.max_active) * 2;
            options.cache_size = 128;
            options.use_hosts_file = ResolveHosts::Never;
            options.ip_strategy = LookupIpStrategy::Ipv4AndIpv6;
            builder.build().map_err(|_| HttpError::DnsUnavailable)
        })();
        Self {
            policy,
            tls,
            limits,
            resolver,
        }
    }
    pub async fn fetch(
        &self,
        target: &Target,
        max: u64,
        output: &Output,
        authorization: Option<&Authorization>,
    ) -> Result<HttpCompletion, HttpError> {
        let work = async {
            if let Some(authorization) = authorization {
                let current = authorization
                    .client
                    .current_http_claim(authorization.lease)
                    .await
                    .map_err(|error| match error {
                        crate::persistence::store::RequestError::Operation(
                            crate::persistence::acquisitions::AcquisitionError::Denied,
                        ) => HttpError::PermissionDenied,
                        crate::persistence::store::RequestError::Operation(
                            crate::persistence::acquisitions::AcquisitionError::StaleAttempt,
                        ) => HttpError::StaleAttempt,
                        _ => HttpError::AuthorityUnavailable,
                    })?;
                let original = Target::parse(current.source.expose_secret())?;
                if current.record != authorization.record
                    || current.record.max_bytes != max
                    || original.url != target.url
                {
                    return Err(HttpError::ClaimMismatch);
                }
            }
            let completion = self.follow(target, max, output, authorization).await?;
            output.send(Event::End).await?;
            Ok(completion)
        };
        let work = deadline(HttpPhase::Total, self.limits.total, work);
        match authorization {
            Some(authorization) => {
                let heartbeat = async {
                    loop {
                        tokio::time::sleep(Duration::from_secs(20).min(self.limits.phase)).await;
                        if let Err(error) = authorization.check().await {
                            break error;
                        }
                    }
                };
                tokio::select! { result=work=>result, error=heartbeat=>Err(error) }
            }
            None => work.await,
        }
    }
    async fn follow(
        &self,
        initial: &Target,
        max: u64,
        output: &Output,
        authorization: Option<&Authorization>,
    ) -> Result<HttpCompletion, HttpError> {
        let mut target = initial.clone();
        let mut redirects = 0;
        loop {
            if let Some(authorization) = authorization {
                authorization.check().await?;
            }
            self.policy.check_target(&target)?;
            if let Some(authorization) = authorization {
                authorization.source_gate(&target).await?;
            }
            let addresses = self.addresses(&target).await?;
            self.policy.check_addresses(&target, &addresses)?;
            let stream = self.connect(&target, &addresses, authorization).await?;
            match self
                .exchange(&target, stream, max, redirects, output)
                .await?
            {
                Hop::Complete(length, status) => {
                    return Ok(HttpCompletion {
                        byte_length: length,
                        status,
                        redirects,
                    });
                }
                Hop::Rejected {
                    status,
                    diagnostic,
                    feedback,
                } => {
                    if let (Some(authorization), Some(feedback)) = (authorization, feedback) {
                        authorization
                            .observe_cooldown(
                                &target,
                                redirects,
                                status,
                                feedback.received_at,
                                feedback.delay,
                            )
                            .await?;
                    }
                    return Err(HttpError::HttpStatus {
                        status,
                        retry_after: diagnostic,
                    });
                }
                Hop::Redirect {
                    next,
                    status,
                    feedback,
                } => {
                    if redirects >= self.limits.redirects
                        || (target.origin.scheme == "https" && next.origin.scheme != "https")
                    {
                        return Err(HttpError::Redirect);
                    }
                    self.policy.check_target(&next)?;
                    if let Some(feedback) = feedback {
                        if let Some(authorization) = authorization {
                            authorization
                                .observe_cooldown(
                                    &target,
                                    redirects,
                                    status,
                                    feedback.received_at,
                                    feedback.delay,
                                )
                                .await?;
                        }
                        return Err(HttpError::RedirectDeferred {
                            not_before: feedback.delay.not_before(),
                        });
                    }
                    redirects += 1;
                    target = next;
                }
            }
        }
    }
    async fn addresses(&self, target: &Target) -> Result<Vec<IpAddr>, HttpError> {
        if let Some(pins) = self.policy.pin(target) {
            return Ok(pins.to_vec());
        }
        if let Some(address) = target.origin.address() {
            return Ok(vec![address]);
        }
        let resolver = self.resolver.as_ref().map_err(|e| *e)?;
        let name = format!("{}.", target.origin.host_name());
        let answer = deadline(HttpPhase::Dns, self.limits.phase, async {
            resolver
                .lookup_ip(name)
                .await
                .map_err(|_| HttpError::Resolve)
        })
        .await?;
        let mut addresses = Vec::new();
        for (count, address) in answer.iter().enumerate() {
            if count >= 16 {
                return Err(HttpError::TooManyAddresses);
            }
            let address = address.to_canonical();
            if !addresses.contains(&address) {
                addresses.push(address);
            }
        }
        Ok(addresses)
    }
    async fn connect(
        &self,
        target: &Target,
        addresses: &[IpAddr],
        authorization: Option<&Authorization>,
    ) -> Result<Box<dyn Io>, HttpError> {
        let mut last = HttpError::Connect;
        for &address in addresses {
            if let Some(authorization) = authorization {
                authorization.check().await?;
                authorization.source_gate(target).await?;
            }
            let expected = SocketAddr::new(address, target.origin.port);
            let stream = match deadline(HttpPhase::Connect, self.limits.phase, async {
                TcpStream::connect(expected)
                    .await
                    .map_err(|_| HttpError::Connect)
            })
            .await
            {
                Ok(stream) => stream,
                Err(error) => {
                    last = error;
                    continue;
                }
            };
            verify_peer(
                expected,
                stream.peer_addr().map_err(|_| HttpError::Connect)?,
            )?;
            if target.origin.scheme == "https" {
                let name = ServerName::try_from(target.origin.host_name())
                    .map_err(|_| HttpError::InvalidSource)?;
                let connector = TlsConnector::from(Arc::clone(&self.tls));
                match deadline(HttpPhase::Tls, self.limits.phase, async {
                    connector
                        .connect(name, stream)
                        .await
                        .map_err(|_| HttpError::Tls)
                })
                .await
                {
                    Ok(tls) => return Ok(Box::new(tls)),
                    Err(error) => last = error,
                }
            } else {
                return Ok(Box::new(stream));
            }
        }
        Err(last)
    }
    async fn exchange(
        &self,
        target: &Target,
        stream: Box<dyn Io>,
        max: u64,
        redirects: u8,
        output: &Output,
    ) -> Result<Hop, HttpError> {
        let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
            .max_headers(64)
            .max_header_size(16384)
            .max_buf_size(65536)
            .handshake::<_, Empty<Bytes>>(TokioIo::new(stream))
            .await
            .map_err(|_| HttpError::Protocol)?;
        let work = async {
            let path = &target.url[url::Position::BeforePath..url::Position::AfterQuery];
            let request = Request::builder()
                .method("GET")
                .uri(path)
                .header(header::HOST, target.origin.authority())
                .header(header::USER_AGENT, "Taviolo")
                .header(header::ACCEPT_ENCODING, "identity")
                .header(header::CONNECTION, "close")
                .body(Empty::<Bytes>::new())
                .map_err(|_| HttpError::InvalidSource)?;
            let response = deadline(HttpPhase::Headers, self.limits.phase, async {
                sender
                    .send_request(request)
                    .await
                    .map_err(|_| HttpError::Protocol)
            })
            .await?;
            let status = response.status().as_u16();
            let received = SystemTime::now();
            let feedback = response_cooldown(response.headers(), status, received)?;
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let location = response
                    .headers()
                    .get(header::LOCATION)
                    .ok_or(HttpError::Redirect)?;
                if location.as_bytes().len() > 8192 {
                    return Err(HttpError::Redirect);
                }
                let next = target
                    .url
                    .join(location.to_str().map_err(|_| HttpError::Redirect)?)
                    .map_err(|_| HttpError::Redirect)?;
                return Ok(Hop::Redirect {
                    next: Target::parse(next.as_str())?,
                    status,
                    feedback,
                });
            }
            if !(200..300).contains(&status) {
                let wait = response
                    .headers()
                    .get(header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| retry_after(v, received));
                return Ok(Hop::Rejected {
                    status,
                    diagnostic: wait,
                    feedback,
                });
            }
            if status == 206 {
                return Err(HttpError::Protocol);
            }
            for coding in response.headers().get_all(header::CONTENT_ENCODING) {
                if !coding.as_bytes().eq_ignore_ascii_case(b"identity") {
                    return Err(HttpError::Encoding);
                }
            }
            let length = response
                .headers()
                .get(header::CONTENT_LENGTH)
                .map(|v| {
                    v.to_str()
                        .map_err(|_| HttpError::Protocol)?
                        .parse::<u64>()
                        .map_err(|_| HttpError::Protocol)
                })
                .transpose()?;
            if length.is_some_and(|length| length > max) {
                return Err(HttpError::TooLarge);
            }
            let response_location = SourceUri::from_owned(target.url.as_str().to_owned())
                .map_err(|_| HttpError::InvalidSource)?;
            output
                .send(Event::Headers(
                    HttpResponseInfo {
                        status,
                        content_length: length,
                        redirects,
                    },
                    response_location,
                ))
                .await?;
            let mut body = response.into_body();
            let mut bytes = 0u64;
            while let Some(frame) = deadline(HttpPhase::Body, self.limits.idle, async {
                body.frame()
                    .await
                    .transpose()
                    .map_err(|_| HttpError::Protocol)
            })
            .await?
            {
                if let Ok(data) = frame.into_data() {
                    bytes = bytes
                        .checked_add(data.len() as u64)
                        .ok_or(HttpError::TooLarge)?;
                    if bytes > max {
                        return Err(HttpError::TooLarge);
                    }
                    for chunk in data.chunks(crate::content::MAX_CHUNK) {
                        if !chunk.is_empty() {
                            output.send(Event::Data(chunk.to_vec())).await?;
                        }
                    }
                }
            }
            if length.is_some_and(|length| length != bytes) {
                return Err(HttpError::Protocol);
            }
            Ok(Hop::Complete(bytes, status))
        };
        tokio::pin!(work, connection);
        // Both futures are owned here. Dropping a cancelled exchange closes its
        // actual transport; no detached HTTP connection task can keep reading.
        tokio::select! {
            result=&mut work=>result,
            result=&mut connection=>match result {Ok(())=>work.await,Err(_)=>Err(HttpError::Protocol)},
        }
    }
}
enum Hop {
    Redirect {
        next: Target,
        status: u16,
        feedback: Option<ResponseCooldown>,
    },
    Rejected {
        status: u16,
        diagnostic: Option<u32>,
        feedback: Option<ResponseCooldown>,
    },
    Complete(u64, u16),
}

#[derive(Clone, Copy)]
struct ResponseCooldown {
    received_at: i64,
    delay: crate::persistence::acquisitions::SourceCooldownDelay,
}
fn enforced_retry_after(
    value: &str,
    now: SystemTime,
) -> Result<Option<ResponseCooldown>, HttpError> {
    use crate::persistence::acquisitions::SourceCooldownDelay::{Paused, Until};
    let elapsed = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| HttpError::SourcePolicyUnavailable)?;
    let received_at =
        i64::try_from(elapsed.as_secs()).map_err(|_| HttpError::SourcePolicyUnavailable)?;
    let ceiling = received_at.checked_add(i64::from(elapsed.subsec_nanos() != 0));
    let delay = if value.len() > 128 {
        Paused
    } else if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        let seconds = value.bytes().try_fold(0i64, |n, b| {
            n.checked_mul(10)?.checked_add(i64::from(b - b'0'))
        });
        match seconds {
            Some(0) => Until(received_at),
            Some(n) => ceiling.and_then(|t| t.checked_add(n)).map_or(Paused, Until),
            None => Paused,
        }
    } else if let Ok(date) = httpdate::parse_http_date(value) {
        match date.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(t) => i64::try_from(t.as_secs()).map_or(Paused, |t| Until(t.max(received_at))),
            Err(_) => Until(received_at),
        }
    } else {
        return Ok(None);
    };
    Ok(Some(ResponseCooldown { received_at, delay }))
}
fn response_cooldown(
    headers: &hyper::HeaderMap,
    status: u16,
    now: SystemTime,
) -> Result<Option<ResponseCooldown>, HttpError> {
    use crate::persistence::acquisitions::SourceCooldownDelay::Paused;
    let rejected = matches!(status, 429 | 503);
    let redirect = matches!(status, 301 | 302 | 303 | 307 | 308);
    if !rejected && !redirect {
        return Ok(None);
    }
    let mut values = headers.get_all(header::RETRY_AFTER).iter();
    let first = values.next();
    let feedback = if values.next().is_some() {
        let mut value =
            enforced_retry_after("0", now)?.ok_or(HttpError::SourcePolicyUnavailable)?;
        value.delay = Paused;
        Some(value)
    } else {
        match first.and_then(|v| v.to_str().ok()) {
            Some(value) => enforced_retry_after(value, now)?,
            None => None,
        }
    };
    let feedback = if rejected && feedback.is_none() {
        enforced_retry_after("60", now)?
    } else {
        feedback
    };
    Ok(feedback.filter(|f| rejected || f.delay.not_before().is_none_or(|t| t > f.received_at)))
}
async fn deadline<T>(
    phase: HttpPhase,
    wait: Duration,
    future: impl Future<Output = Result<T, HttpError>>,
) -> Result<T, HttpError> {
    timeout(wait, future)
        .await
        .map_err(|_| HttpError::Timeout(phase))?
}
fn verify_peer(expected: SocketAddr, actual: SocketAddr) -> Result<(), HttpError> {
    if expected.ip().to_canonical() != actual.ip().to_canonical()
        || expected.port() != actual.port()
    {
        return Err(HttpError::PolicyDenied);
    }
    Ok(())
}
fn retry_after(value: &str, now: SystemTime) -> Option<u32> {
    if value.len() > 128 {
        return None;
    }
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        // Saturate arbitrary decimal lengths without integer overflow or an
        // unbounded retry promise. The scheduler still owns actual retry policy.
        let seconds = value.bytes().fold(0u32, |n, b| {
            n.saturating_mul(10).saturating_add(u32::from(b - b'0'))
        });
        return Some(seconds.min(86400));
    }
    let time = httpdate::parse_http_date(value).ok()?;
    Some(
        time.duration_since(now)
            .unwrap_or_default()
            .as_secs()
            .min(86400) as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::http::{HttpTrust, PinnedOrigin};
    use std::num::NonZeroU16;

    fn limits() -> HttpLimits {
        HttpLimits::new(
            NonZeroU16::new(2).unwrap(),
            Duration::from_secs(2),
            Duration::from_secs(3),
            Duration::from_secs(10),
            2,
        )
        .unwrap()
    }
    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    #[test]
    fn connected_peer_must_match_canonical_address_and_port() {
        let expected = "127.0.0.1:5000".parse().unwrap();
        assert_eq!(
            verify_peer(expected, "[::ffff:127.0.0.1]:5000".parse().unwrap()),
            Ok(())
        );
        assert_eq!(
            verify_peer(expected, "127.0.0.2:5000".parse().unwrap()),
            Err(HttpError::PolicyDenied)
        );
        assert_eq!(
            verify_peer(expected, "127.0.0.1:5001".parse().unwrap()),
            Err(HttpError::PolicyDenied)
        );
    }

    #[test]
    fn retry_after_is_bounded_and_does_not_invent_a_retry_policy() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        assert_eq!(retry_after("0", now), Some(0));
        assert_eq!(retry_after("9999999999999999999999999", now), Some(86400));
        assert_eq!(
            retry_after(&httpdate::fmt_http_date(now + Duration::from_secs(8)), now),
            Some(8)
        );
        assert_eq!(
            retry_after(&httpdate::fmt_http_date(now - Duration::from_secs(8)), now),
            Some(0)
        );
        for value in ["-1", "+2", "1.5", "secret garbage", &"9".repeat(129)] {
            assert_eq!(retry_after(value, now), None);
        }
    }

    #[test]
    fn enforced_delay_preserves_long_seconds_and_dates_without_early_rounding() {
        use crate::persistence::acquisitions::SourceCooldownDelay::Until;
        let seconds = 1_800_000_000;
        let now =
            SystemTime::UNIX_EPOCH + Duration::from_secs(seconds) + Duration::from_millis(500);
        let parsed = enforced_retry_after("172800", now).unwrap().unwrap();
        assert_eq!(parsed.received_at, seconds as i64);
        assert_eq!(parsed.delay, Until(seconds as i64 + 172801));
        assert_eq!(retry_after("172800", now), Some(86400));
        let date =
            httpdate::fmt_http_date(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds + 172800));
        assert_eq!(
            enforced_retry_after(&date, now).unwrap().unwrap().delay,
            Until((seconds + 172800) as i64)
        );
        for value in ["0", "000000", "Fri, 01 Jan 1999 00:00:00 GMT"] {
            assert_eq!(
                enforced_retry_after(value, now).unwrap().unwrap().delay,
                Until(seconds as i64)
            );
        }
    }

    #[test]
    fn overflowing_or_oversized_retry_delays_pause_without_inventing_a_shorter_deadline() {
        use crate::persistence::acquisitions::SourceCooldownDelay::Paused;
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        for value in [
            "9223372036854775807".to_owned(),
            "9".repeat(128),
            "9".repeat(129),
        ] {
            assert_eq!(
                enforced_retry_after(&value, now).unwrap().unwrap().delay,
                Paused
            );
        }
        for value in ["", "-1", "+2", "1.5", "secret garbage", "12, 34"] {
            assert!(enforced_retry_after(value, now).unwrap().is_none());
        }
        let before = SystemTime::UNIX_EPOCH - Duration::from_secs(1);
        assert!(matches!(
            enforced_retry_after("1", before),
            Err(HttpError::SourcePolicyUnavailable)
        ));
    }

    #[test]
    fn response_delay_fallback_and_duplicate_headers_have_explicit_bounded_semantics() {
        use crate::persistence::acquisitions::SourceCooldownDelay::{Paused, Until};
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let mut headers = hyper::HeaderMap::new();
        for status in [429, 503] {
            assert_eq!(
                response_cooldown(&headers, status, now)
                    .unwrap()
                    .unwrap()
                    .delay,
                Until(1_800_000_060)
            );
        }
        assert!(response_cooldown(&headers, 302, now).unwrap().is_none());
        headers.append(header::RETRY_AFTER, "0".parse().unwrap());
        assert!(response_cooldown(&headers, 302, now).unwrap().is_none());
        assert_eq!(
            response_cooldown(&headers, 429, now)
                .unwrap()
                .unwrap()
                .delay,
            Until(1_800_000_000)
        );
        headers.append(header::RETRY_AFTER, "120".parse().unwrap());
        for status in [302, 429, 503] {
            assert_eq!(
                response_cooldown(&headers, status, now)
                    .unwrap()
                    .unwrap()
                    .delay,
                Paused
            );
        }
        for status in [200, 206, 304, 400, 401, 404, 500] {
            assert!(response_cooldown(&headers, status, now).unwrap().is_none());
        }
    }

    #[test]
    fn phase_deadlines_use_monotonic_virtual_time() {
        runtime().block_on(async {
            tokio::time::pause();
            for phase in [
                HttpPhase::Dns,
                HttpPhase::Connect,
                HttpPhase::Tls,
                HttpPhase::Headers,
                HttpPhase::Body,
                HttpPhase::Total,
            ] {
                let result =
                    deadline::<()>(phase, Duration::from_secs(7), std::future::pending()).await;
                assert_eq!(result, Err(HttpError::Timeout(phase)));
            }
        });
    }

    #[test]
    fn maintained_dns_answers_are_all_validated_before_connection() {
        use hickory_resolver::proto::{
            op::Message,
            rr::{RData, Record, RecordType, rdata::A},
        };
        runtime().block_on(async {
            let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let network = Network::new(
                Arc::new(NetworkPolicy::new(&[80], vec![]).unwrap()),
                HttpTrust::bundled().unwrap().into_config().unwrap(),
                limits(),
                HttpDns::server(socket.local_addr().unwrap()).unwrap(),
            );
            let target = Target::parse("http://mixed.taviolo.test/file").unwrap();
            let answer = async {
                let mut buffer = [0; 4096];
                // The chosen lookup strategy asks both A and AAAA. Both are answered locally.
                for _ in 0..2 {
                    let (n, peer) =
                        tokio::time::timeout(Duration::from_secs(5), socket.recv_from(&mut buffer))
                            .await
                            .unwrap()
                            .unwrap();
                    let query = Message::from_vec(&buffer[..n]).unwrap();
                    let mut reply = Message::response(query.id, query.op_code);
                    reply.metadata.recursion_available = true;
                    reply.add_queries(query.queries.iter().cloned());
                    if query.queries[0].query_type() == RecordType::A {
                        for ip in [
                            std::net::Ipv4Addr::new(8, 8, 8, 8),
                            std::net::Ipv4Addr::LOCALHOST,
                        ] {
                            reply.add_answer(Record::from_rdata(
                                query.queries[0].name().clone(),
                                30,
                                RData::A(A(ip)),
                            ));
                        }
                    }
                    socket
                        .send_to(&reply.to_vec().unwrap(), peer)
                        .await
                        .unwrap();
                }
            };
            let lookup = network.addresses(&target);
            let (_, addresses) = tokio::join!(answer, lookup);
            let addresses = addresses.unwrap();
            assert!(addresses.contains(&"8.8.8.8".parse().unwrap()));
            assert!(addresses.contains(&"127.0.0.1".parse().unwrap()));
            assert_eq!(
                network.policy.check_addresses(&target, &addresses),
                Err(HttpError::PolicyDenied)
            );
            let pin = PinnedOrigin::new(
                "http://pinned.taviolo.test",
                &["127.0.0.1".parse().unwrap()],
            )
            .unwrap();
            let pinned = Network::new(
                Arc::new(NetworkPolicy::new(&[80], vec![pin]).unwrap()),
                HttpTrust::bundled().unwrap().into_config().unwrap(),
                limits(),
                HttpDns::server(socket.local_addr().unwrap()).unwrap(),
            );
            assert_eq!(
                pinned
                    .addresses(&Target::parse("http://pinned.taviolo.test/file").unwrap())
                    .await
                    .unwrap(),
                vec!["127.0.0.1".parse::<IpAddr>().unwrap()]
            );
            assert!(
                tokio::time::timeout(
                    Duration::from_millis(30),
                    socket.recv_from(&mut buffer_for_no_query())
                )
                .await
                .is_err()
            );
        });
    }

    fn buffer_for_no_query() -> [u8; 4096] {
        [0; 4096]
    }
}

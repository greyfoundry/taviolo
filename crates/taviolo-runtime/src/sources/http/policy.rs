use super::HttpError;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
use url::{Host, Url};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Origin {
    pub scheme: String,
    pub host: Host<String>,
    pub port: u16,
}
impl Origin {
    pub fn from_url(url: &Url) -> Result<Self, HttpError> {
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(HttpError::InvalidSource);
        }
        let host = match url.host().ok_or(HttpError::InvalidSource)? {
            Host::Domain(name) => {
                let name = name.strip_suffix('.').unwrap_or(name);
                if name.is_empty() || name.len() > 253 {
                    return Err(HttpError::InvalidSource);
                }
                Host::Domain(name.to_owned())
            }
            Host::Ipv4(ip) => Host::Ipv4(ip),
            Host::Ipv6(ip) => Host::Ipv6(ip),
        };
        let port = url
            .port_or_known_default()
            .filter(|p| *p > 0)
            .ok_or(HttpError::InvalidSource)?;
        Ok(Self {
            scheme: url.scheme().to_owned(),
            host,
            port,
        })
    }
    pub fn address(&self) -> Option<IpAddr> {
        match self.host {
            Host::Ipv4(ip) => Some(ip.into()),
            Host::Ipv6(ip) => Some(ip.into()),
            Host::Domain(_) => None,
        }
    }
    pub fn host_name(&self) -> String {
        match &self.host {
            Host::Domain(name) => name.clone(),
            Host::Ipv4(ip) => ip.to_string(),
            Host::Ipv6(ip) => ip.to_string(),
        }
    }
    pub fn authority(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

#[derive(Clone)]
pub(super) struct Target {
    pub url: Url,
    pub origin: Origin,
}
impl Target {
    pub fn parse(value: &str) -> Result<Self, HttpError> {
        if value.len() > 8192 || value.trim() != value || value.chars().any(char::is_control) {
            return Err(HttpError::InvalidSource);
        }
        let mut url = Url::parse(value).map_err(|_| HttpError::InvalidSource)?;
        let origin = Origin::from_url(&url)?;
        url.set_fragment(None);
        Ok(Self { url, origin })
    }
}

/// Explicit trusted-operator origin and numeric endpoint binding, not a request credential.
#[derive(Clone)]
pub struct PinnedOrigin {
    origin: Origin,
    addresses: Vec<IpAddr>,
}
impl fmt::Debug for PinnedOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PinnedOrigin([REDACTED])")
    }
}
impl PinnedOrigin {
    /// Authorizes an exact origin and 1..16 unicast endpoints; no DNS is used for it.
    ///
    /// # Errors
    /// Rejects paths, credentials, metadata/link-local/reserved addresses and invalid bounds.
    pub fn new(origin: &str, addresses: &[IpAddr]) -> Result<Self, HttpError> {
        let target = Target::parse(origin).map_err(|_| HttpError::InvalidPolicy)?;
        if target.url.path() != "/"
            || target.url.query().is_some()
            || origin.contains('#')
            || addresses.is_empty()
            || addresses.len() > 16
        {
            return Err(HttpError::InvalidPolicy);
        }
        let mut allowed = Vec::new();
        for address in addresses {
            let address = address.to_canonical();
            if !pinnable(address)
                || target
                    .origin
                    .address()
                    .is_some_and(|ip| ip.to_canonical() != address)
            {
                return Err(HttpError::InvalidPolicy);
            }
            if !allowed.contains(&address) {
                allowed.push(address);
            }
        }
        Ok(Self {
            origin: target.origin,
            addresses: allowed,
        })
    }
}

/// Conservative public egress policy plus explicit, exact operator endpoint bindings.
///
/// Construct this from trusted host policy; never from an untrusted download request.
#[derive(Clone)]
pub struct NetworkPolicy {
    ports: Vec<u16>,
    pins: Vec<PinnedOrigin>,
}
impl fmt::Debug for NetworkPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NetworkPolicy([REDACTED])")
    }
}
impl NetworkPolicy {
    /// Bounds ports to 1..64 entries and exact origins to at most128.
    ///
    /// # Errors
    /// Zero ports, duplicate origins, excessive entries and pins outside the port ceiling fail.
    pub fn new(ports: &[u16], pins: Vec<PinnedOrigin>) -> Result<Self, HttpError> {
        if ports.is_empty() || ports.len() > 64 || ports.contains(&0) || pins.len() > 128 {
            return Err(HttpError::InvalidPolicy);
        }
        let mut ports = ports.to_vec();
        ports.sort_unstable();
        ports.dedup();
        for (i, pin) in pins.iter().enumerate() {
            if !ports.contains(&pin.origin.port) || pins[..i].iter().any(|p| p.origin == pin.origin)
            {
                return Err(HttpError::InvalidPolicy);
            }
        }
        Ok(Self { ports, pins })
    }
    pub(super) fn pin(&self, target: &Target) -> Option<&[IpAddr]> {
        self.pins
            .iter()
            .find(|pin| pin.origin == target.origin)
            .map(|pin| pin.addresses.as_slice())
    }
    pub(super) fn check_target(&self, target: &Target) -> Result<(), HttpError> {
        if !self.ports.contains(&target.origin.port) {
            return Err(HttpError::PolicyDenied);
        }
        if self.pin(target).is_none()
            && target
                .origin
                .address()
                .is_some_and(|ip| !public_address(ip))
        {
            return Err(HttpError::PolicyDenied);
        }
        Ok(())
    }
    pub(super) fn check_addresses(
        &self,
        target: &Target,
        addresses: &[IpAddr],
    ) -> Result<(), HttpError> {
        self.check_target(target)?;
        if addresses.is_empty() {
            return Err(HttpError::Resolve);
        }
        if addresses.len() > 16 {
            return Err(HttpError::TooManyAddresses);
        }
        for address in addresses {
            let address = address.to_canonical();
            let allowed = match self.pin(target) {
                Some(pins) => pins.contains(&address),
                None => public_address(address),
            };
            if !allowed {
                return Err(HttpError::PolicyDenied);
            }
        }
        Ok(())
    }
}

fn metadata(address: IpAddr) -> bool {
    address == IpAddr::V4(Ipv4Addr::new(100, 100, 100, 200))
        || address == IpAddr::V4(Ipv4Addr::new(168, 63, 129, 16))
        || address == IpAddr::V6(std::net::Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254))
}
fn pinnable(address: IpAddr) -> bool {
    if metadata(address) {
        return false;
    }
    match address {
        IpAddr::V4(ip) => {
            ip.is_private()
                || ip.is_loopback()
                || (u32::from(ip) & 0xffc00000 == 0x64400000)
                || public_address(address)
        }
        IpAddr::V6(ip) => {
            ip.is_loopback() || (ip.octets()[0] & 0xfe == 0xfc) || public_address(address)
        }
    }
}

/// Conservative special-purpose exclusions reviewed against IANA on 2026-12-27.
/// This does not certify routing, public-address services or arbitrary deployment egress.
fn public_address(address: IpAddr) -> bool {
    let address = address.to_canonical();
    if metadata(address) {
        return false;
    }
    match address {
        IpAddr::V4(ip) => {
            let bits = u32::from(ip);
            const SPECIAL: &[(u32, u32)] = &[
                (0x00000000, 8),
                (0x0a000000, 8),
                (0x64400000, 10),
                (0x7f000000, 8),
                (0xa9fe0000, 16),
                (0xac100000, 12),
                (0xc0000000, 24),
                (0xc0000200, 24),
                (0xc01fc400, 24),
                (0xc034c100, 24),
                (0xc0586300, 24),
                (0xc0a80000, 16),
                (0xc0af3000, 24),
                (0xc6120000, 15),
                (0xc6336400, 24),
                (0xcb007100, 24),
                (0xe0000000, 3),
            ];
            !SPECIAL
                .iter()
                .any(|(base, prefix)| bits & (u32::MAX << (32 - prefix)) == *base)
        }
        IpAddr::V6(ip) => {
            let bits = u128::from(ip);
            const SPECIAL: &[(u128, u32)] = &[
                (0x2001u128 << 112, 23),
                (0x20010db8u128 << 96, 32),
                (0x2002u128 << 112, 16),
                (0x2620004f8000u128 << 80, 48),
                (0x3fffu128 << 112, 20),
            ];
            bits >> 125 == 1
                && !SPECIAL
                    .iter()
                    .any(|(base, prefix)| bits & (u128::MAX << (128 - prefix)) == *base)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_operator_cgn_pin_preserves_default_and_metadata_denial() {
        let address = "100.81.2.3".parse().unwrap();
        let target = Target::parse("https://nas.test:8443/file").unwrap();
        let public = NetworkPolicy::new(&[8443], vec![]).unwrap();
        assert_eq!(
            public.check_addresses(&target, &[address]),
            Err(HttpError::PolicyDenied)
        );
        let pin = PinnedOrigin::new("https://nas.test:8443", &[address]).unwrap();
        let policy = NetworkPolicy::new(&[8443], vec![pin]).unwrap();
        assert_eq!(policy.check_addresses(&target, &[address]), Ok(()));
        assert_eq!(
            policy.check_addresses(&target, &["100.81.2.4".parse().unwrap()]),
            Err(HttpError::PolicyDenied)
        );
        for address in [
            "100.100.100.200",
            "168.63.129.16",
            "169.254.169.254",
            "fd00:ec2::254",
        ] {
            assert!(
                PinnedOrigin::new("http://metadata.test", &[address.parse().unwrap()]).is_err()
            );
        }
    }

    #[test]
    fn canonical_addresses_mixed_answers_and_origin_bounds_fail_closed() {
        let policy = NetworkPolicy::new(&[80, 443], vec![]).unwrap();
        for uri in [
            "http://127.1/",
            "http://2130706433/",
            "http://0x7f000001/",
            "http://[::ffff:127.0.0.1]/",
            "http://10.0.0.1/",
            "http://100.81.2.3/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://192.0.2.1/",
            "http://[2001:db8::1]/",
        ] {
            assert_eq!(
                policy.check_target(&Target::parse(uri).unwrap()),
                Err(HttpError::PolicyDenied),
                "{uri}"
            );
        }
        let target = Target::parse("https://example.test/").unwrap();
        let good = "8.8.8.8".parse().unwrap();
        assert_eq!(policy.check_addresses(&target, &[good]), Ok(()));
        for bad in ["127.0.0.1", "::ffff:10.0.0.1", "fd00::1", "100.100.100.200"] {
            assert_eq!(
                policy.check_addresses(&target, &[good, bad.parse().unwrap()]),
                Err(HttpError::PolicyDenied)
            );
        }
        assert_eq!(
            policy.check_addresses(&target, &[good; 17]),
            Err(HttpError::TooManyAddresses)
        );
        assert_eq!(
            policy.check_addresses(&target, &[]),
            Err(HttpError::Resolve)
        );
        for uri in [
            "file:///tmp/file",
            "https://user:secret@example.test/",
            " http://example.test",
            "http://example.test:0/",
            "http://example.test/\n",
        ] {
            assert!(Target::parse(uri).is_err());
        }
        for uri in [
            "https://example.test/path",
            "https://example.test/?query",
            "https://example.test/#fragment",
        ] {
            assert!(PinnedOrigin::new(uri, &[good]).is_err());
        }
        let pin = PinnedOrigin::new("https://EXAMPLE.test.", &[good]).unwrap();
        let policy = NetworkPolicy::new(&[443], vec![pin.clone()]).unwrap();
        assert!(policy.pin(&target).is_some());
        assert!(
            policy
                .pin(&Target::parse("http://example.test/").unwrap())
                .is_none()
        );
        assert!(NetworkPolicy::new(&[80], vec![pin.clone()]).is_err());
        assert!(NetworkPolicy::new(&[443], vec![pin.clone(), pin]).is_err());
    }
}

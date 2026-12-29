use std::fmt;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use anyhow::{Context, bail};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Peer {
    Socket(SocketAddr),
    Ip(IpAddr),
}

impl Peer {
    pub fn ip(self) -> IpAddr {
        match self {
            Self::Socket(addr) => addr.ip(),
            Self::Ip(ip) => ip,
        }
    }
}

impl fmt::Display for Peer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Socket(addr) => write!(f, "{addr}"),
            Self::Ip(ip) => write!(f, "{ip}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpNet {
    V4 { net: u32, mask: u32 },
    V6 { net: u128, mask: u128 },
}

impl IpNet {
    pub fn parse(value: &str) -> Result<Self, String> {
        let value = value.trim();
        let (addr, prefix) = match value.split_once('/') {
            Some((addr, prefix)) => (addr.trim(), Some(prefix.trim())),
            None => (value, None),
        };
        let ip: IpAddr = addr
            .parse()
            .map_err(|_| format!("invalid IP address or CIDR: {value}"))?;
        match ip {
            IpAddr::V4(v4) => {
                let bits: u32 = match prefix {
                    Some(prefix) => prefix
                        .parse()
                        .map_err(|_| format!("invalid IPv4 prefix length: {value}"))?,
                    None => 32,
                };
                if bits > 32 {
                    return Err(format!("IPv4 prefix length out of range: {value}"));
                }
                let mask = if bits == 0 {
                    0
                } else {
                    u32::MAX << (32 - bits)
                };
                Ok(Self::V4 {
                    net: u32::from(v4) & mask,
                    mask,
                })
            }
            IpAddr::V6(v6) => {
                let bits: u32 = match prefix {
                    Some(prefix) => prefix
                        .parse()
                        .map_err(|_| format!("invalid IPv6 prefix length: {value}"))?,
                    None => 128,
                };
                if bits > 128 {
                    return Err(format!("IPv6 prefix length out of range: {value}"));
                }
                let mask = if bits == 0 {
                    0
                } else {
                    u128::MAX << (128 - bits)
                };
                Ok(Self::V6 {
                    net: u128::from(v6) & mask,
                    mask,
                })
            }
        }
    }

    pub fn contains(self, ip: IpAddr) -> bool {
        match (self, ip.to_canonical()) {
            (Self::V4 { net, mask }, IpAddr::V4(v4)) => (u32::from(v4) & mask) == net,
            (Self::V6 { net, mask }, IpAddr::V6(v6)) => (u128::from(v6) & mask) == net,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub login: String,
    pub node: String,
}

pub type WhoIsFuture<'a> =
    Pin<Box<dyn Future<Output = anyhow::Result<Option<Identity>>> + Send + 'a>>;

pub trait WhoIs: Send + Sync {
    fn whois(&self, peer: Peer) -> WhoIsFuture<'_>;
}

pub struct Tailscale {
    pub socket: PathBuf,
}

const ANSWER_LIMIT: u64 = 1024 * 1024;

const DEADLINE: Duration = Duration::from_secs(5);

impl WhoIs for Tailscale {
    fn whois(&self, peer: Peer) -> WhoIsFuture<'_> {
        Box::pin(async move {
            tokio::time::timeout(DEADLINE, self.ask(peer))
                .await
                .context("tailscaled did not answer in time")?
        })
    }
}

impl Tailscale {
    async fn ask(&self, peer: Peer) -> anyhow::Result<Option<Identity>> {
        let mut stream = UnixStream::connect(&self.socket)
            .await
            .with_context(|| format!("cannot connect to {}", self.socket.display()))?;
        let request = format!(
            "GET /localapi/v0/whois?addr={} HTTP/1.0\r\nHost: local-tailscaled.sock\r\n\r\n",
            query_escape(&peer.to_string())
        );
        stream.write_all(request.as_bytes()).await?;
        let mut answer = Vec::new();
        stream.take(ANSWER_LIMIT).read_to_end(&mut answer).await?;
        parse_answer(&answer)
    }
}

fn query_escape(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || byte == b'.' {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "Node")]
    node: Node,
    #[serde(rename = "UserProfile")]
    user: UserProfile,
}

#[derive(Deserialize)]
struct Node {
    #[serde(rename = "Name")]
    name: String,
}

#[derive(Deserialize)]
struct UserProfile {
    #[serde(rename = "LoginName")]
    login: String,
}

fn parse_answer(answer: &[u8]) -> anyhow::Result<Option<Identity>> {
    let split = answer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .context("tailscaled sent no HTTP header")?;
    let head = std::str::from_utf8(&answer[..split]).context("tailscaled sent a bad header")?;
    let body = &answer[split + 4..];
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .context("tailscaled sent no status")?;
    match status {
        "200" => {
            let answer: Answer =
                serde_json::from_slice(body).context("tailscaled sent an unknown answer")?;
            Ok(Some(Identity {
                login: answer.user.login,
                node: answer.node.name.trim_end_matches('.').to_owned(),
            }))
        }
        "404" => Ok(None),
        other => bail!("tailscaled answered {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_the_address() {
        assert_eq!(query_escape("192.0.2.1:41641"), "192.0.2.1%3A41641");
        assert_eq!(
            query_escape("[2001:db8::1]:80"),
            "%5B2001%3Adb8%3A%3A1%5D%3A80"
        );
    }

    #[test]
    fn reads_a_node() {
        let answer = b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n\
            {\"Node\":{\"Name\":\"laptop.example.\",\"ID\":1},\
             \"UserProfile\":{\"LoginName\":\"admin@example.com\"},\"CapMap\":{}}";
        assert_eq!(
            parse_answer(answer).unwrap(),
            Some(Identity {
                login: "admin@example.com".to_owned(),
                node: "laptop.example".to_owned(),
            })
        );
    }

    #[test]
    fn an_unknown_address_is_no_node() {
        let answer = b"HTTP/1.0 404 Not Found\r\n\r\nno match for IP:port\n";
        assert_eq!(parse_answer(answer).unwrap(), None);
    }

    #[test]
    fn another_status_is_an_error() {
        let answer = b"HTTP/1.0 403 Forbidden\r\n\r\ndenied\n";
        assert!(parse_answer(answer).is_err());
    }

    #[test]
    fn peer_formats_socket_and_ip() {
        let sock = Peer::Socket("192.0.2.1:41641".parse().unwrap());
        assert_eq!(query_escape(&sock.to_string()), "192.0.2.1%3A41641");
        let v4 = Peer::Ip("100.98.27.35".parse().unwrap());
        assert_eq!(query_escape(&v4.to_string()), "100.98.27.35");
        let v6 = Peer::Ip("fd7a:115c:a1e0::1".parse().unwrap());
        assert_eq!(query_escape(&v6.to_string()), "fd7a%3A115c%3Aa1e0%3A%3A1");
    }

    #[test]
    fn ip_net_parses_and_matches() {
        let v4 = IpNet::parse("127.0.0.1").unwrap();
        assert!(v4.contains("127.0.0.1".parse().unwrap()));
        assert!(v4.contains("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!v4.contains("127.0.0.2".parse().unwrap()));

        let cidr4 = IpNet::parse("172.16.0.0/12").unwrap();
        assert!(cidr4.contains("172.18.0.1".parse().unwrap()));
        assert!(!cidr4.contains("172.32.0.1".parse().unwrap()));

        let v6 = IpNet::parse("::1").unwrap();
        assert!(v6.contains("::1".parse().unwrap()));
        assert!(!v6.contains("::2".parse().unwrap()));

        let all4 = IpNet::parse("0.0.0.0/0").unwrap();
        assert!(all4.contains("100.98.27.35".parse().unwrap()));

        assert!(IpNet::parse("127.0.0.1/33").is_err());
        assert!(IpNet::parse("::1/129").is_err());
        assert!(IpNet::parse("not-an-ip").is_err());
    }
}

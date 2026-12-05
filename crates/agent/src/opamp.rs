use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use prost::Message;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use uuid::Uuid;

#[allow(clippy::all, clippy::pedantic)]
pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/opamp.proto.v1.rs"));
}

use proto::{
    AgentCapabilities, AgentDescription, AgentToServer, AnyValue, KeyValue, ServerToAgent,
    any_value,
};

pub const AGENT_VERSION: &str = env!("CARGO_PKG_VERSION");

pub const SERVICE_NAME: &str = "sewa-agent";

pub const PLAN_CAPABILITY: &str = "io.sewa.plan";
pub const PLAN_TYPE: &str = "plan";

pub const POLL_INTERVAL: Duration = Duration::from_secs(30);

const RESPONSE_LIMIT: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    pub hostname: String,
    pub os: &'static str,
    pub arch: &'static str,
    pub user: String,
}

impl Host {
    pub fn this() -> Self {
        let hostname = nix::unistd::gethostname()
            .ok()
            .and_then(|name| name.into_string().ok())
            .unwrap_or_else(|| "unknown".to_owned());
        let user = nix::unistd::User::from_uid(nix::unistd::getuid())
            .ok()
            .flatten()
            .map_or_else(|| nix::unistd::getuid().to_string(), |user| user.name);
        Self {
            hostname,
            os: match std::env::consts::OS {
                "macos" => "darwin",
                other => other,
            },
            arch: match std::env::consts::ARCH {
                "x86_64" => "amd64",
                "aarch64" => "arm64",
                other => other,
            },
            user,
        }
    }
}

pub fn describe(instance_uid: Uuid, host: &Host) -> AgentDescription {
    AgentDescription {
        identifying_attributes: vec![
            attribute("service.name", SERVICE_NAME),
            attribute("service.version", AGENT_VERSION),
            attribute("service.instance.id", &instance_uid.to_string()),
        ],
        non_identifying_attributes: vec![
            attribute("host.name", &host.hostname),
            attribute("os.type", host.os),
            attribute("host.arch", host.arch),
            attribute("process.owner", &host.user),
        ],
    }
}

fn attribute(key: &str, value: &str) -> KeyValue {
    KeyValue {
        key: key.to_owned(),
        value: Some(AnyValue {
            value: Some(any_value::Value::StringValue(value.to_owned())),
        }),
    }
}

pub fn message(instance_uid: Uuid, sequence_num: u64, host: &Host) -> AgentToServer {
    AgentToServer {
        instance_uid: instance_uid.as_bytes().to_vec(),
        sequence_num,
        agent_description: Some(describe(instance_uid, host)),
        capabilities: AgentCapabilities::ReportsStatus as u64
            | AgentCapabilities::AcceptsRemoteConfig as u64
            | AgentCapabilities::ReportsRemoteConfig as u64
            | AgentCapabilities::ReportsHealth as u64,
        custom_capabilities: Some(proto::CustomCapabilities {
            capabilities: vec![
                PLAN_CAPABILITY.to_owned(),
                sewa_approval::CAPABILITY.to_owned(),
            ],
        }),
        ..Default::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExchangeError {
    Network,
    Unauthorized,
    Status(u16),
    Response,
}

impl fmt::Display for ExchangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network => f.write_str("network error or missed deadline"),
            Self::Unauthorized => {
                f.write_str("the controller refused the credential (401); enroll again")
            }
            Self::Status(status) => write!(f, "the controller answered {status}"),
            Self::Response => f.write_str("the response was too large or did not decode"),
        }
    }
}

pub fn http_agent() -> ureq::Agent {
    http_agent_with(RootCerts::WebPki)
}

fn http_agent_with(roots: RootCerts) -> ureq::Agent {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::Rustls)
                .root_certs(roots)
                .unversioned_rustls_crypto_provider(provider)
                .build(),
        )
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(Duration::from_secs(10)))
        .max_redirects(0)
        .http_status_as_error(false)
        .proxy(None)
        .user_agent(format!("{SERVICE_NAME}/{AGENT_VERSION}"))
        .build()
        .into()
}

pub fn exchange(
    agent: &ureq::Agent,
    url: &str,
    credential: &str,
    message: &AgentToServer,
) -> Result<ServerToAgent, ExchangeError> {
    let mut response = agent
        .post(url)
        .header("Content-Type", "application/x-protobuf")
        .header("Authorization", format!("Bearer {credential}"))
        .send(&message.encode_to_vec()[..])
        .map_err(|_| ExchangeError::Network)?;
    match response.status().as_u16() {
        200..=299 => {}
        401 => return Err(ExchangeError::Unauthorized),
        status => return Err(ExchangeError::Status(status)),
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(RESPONSE_LIMIT)
        .read_to_vec()
        .map_err(|_| ExchangeError::Response)?;
    ServerToAgent::decode(&body[..]).map_err(|_| ExchangeError::Response)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text<'a>(description: &'a AgentDescription, key: &str) -> Option<&'a str> {
        description
            .identifying_attributes
            .iter()
            .chain(&description.non_identifying_attributes)
            .find(|attribute| attribute.key == key)
            .and_then(
                |attribute| match attribute.value.as_ref()?.value.as_ref()? {
                    any_value::Value::StringValue(value) => Some(value.as_str()),
                    _ => None,
                },
            )
    }

    #[test]
    fn the_message_describes_the_agent_and_its_host() {
        let uid = Uuid::now_v7();
        let host = Host {
            hostname: "node-1".to_owned(),
            os: "linux",
            arch: "amd64",
            user: "root".to_owned(),
        };
        let message = message(uid, 4, &host);
        assert_eq!(message.instance_uid, uid.as_bytes().to_vec());
        assert_eq!(message.sequence_num, 4);
        let description = message.agent_description.unwrap();
        assert_eq!(text(&description, "service.name"), Some("sewa-agent"));
        assert_eq!(text(&description, "service.version"), Some(AGENT_VERSION));
        assert_eq!(text(&description, "host.name"), Some("node-1"));
        assert_eq!(text(&description, "os.type"), Some("linux"));
        assert_eq!(text(&description, "host.arch"), Some("amd64"));
        assert_eq!(text(&description, "process.owner"), Some("root"));
    }

    #[test]
    fn agent_to_server_round_trips() {
        let host = Host::this();
        let message = message(Uuid::now_v7(), 3, &host);
        let bytes = message.encode_to_vec();
        assert_eq!(AgentToServer::decode(bytes.as_slice()).unwrap(), message);
    }

    #[derive(Debug)]
    struct Offered {
        key: Arc<rustls::sign::CertifiedKey>,
        groups: std::sync::Mutex<Vec<rustls::NamedGroup>>,
    }

    impl rustls::server::ResolvesServerCert for Offered {
        fn resolve(
            &self,
            hello: rustls::server::ClientHello<'_>,
        ) -> Option<Arc<rustls::sign::CertifiedKey>> {
            *self.groups.lock().unwrap() = hello.named_groups().unwrap_or_default().to_vec();
            Some(self.key.clone())
        }
    }

    fn handshake(
        groups: Vec<&'static dyn rustls::crypto::SupportedKxGroup>,
    ) -> (u16, String, Vec<rustls::NamedGroup>) {
        use std::io::{Read as _, Write as _};

        let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
        let certificate = certified.cert.der().clone();
        let key = rustls::pki_types::PrivateKeyDer::try_from(certified.signing_key.serialize_der())
            .unwrap();
        let provider = rustls::crypto::CryptoProvider {
            kx_groups: groups,
            ..rustls::crypto::aws_lc_rs::default_provider()
        };
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth();
        let offered = Arc::new(Offered {
            key: Arc::new(rustls::sign::CertifiedKey::new(
                vec![certificate.clone()],
                rustls::crypto::aws_lc_rs::sign::any_supported_type(&key).unwrap(),
            )),
            groups: std::sync::Mutex::new(Vec::new()),
        });
        let config = config.with_cert_resolver(offered.clone());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let connection = rustls::ServerConnection::new(Arc::new(config)).unwrap();
            let mut stream = rustls::StreamOwned::new(connection, socket);
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            let group = stream
                .conn
                .negotiated_key_exchange_group()
                .map(|group| format!("{:?}", group.name()))
                .unwrap_or_default();
            let kind = stream.conn.handshake_kind();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
            stream.conn.send_close_notify();
            stream.flush().unwrap();
            (group, kind)
        });
        let roots =
            RootCerts::new_with_certs(&[
                ureq::tls::Certificate::from_der(certificate.as_ref()).to_owned()
            ]);
        let status = http_agent_with(roots)
            .get(format!("https://localhost:{port}/"))
            .call()
            .unwrap()
            .status()
            .as_u16();
        let (group, kind) = server.join().unwrap();
        let offered = offered.groups.lock().unwrap().clone();
        println!(
            "offered {offered:?}, negotiated key exchange group: {group}, handshake: {kind:?}"
        );
        assert_eq!(kind, Some(rustls::HandshakeKind::Full));
        (status, group, offered)
    }

    #[test]
    fn the_agent_offers_x25519mlkem768_first_and_keeps_x25519() {
        let (status, group, offered) =
            handshake(vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768]);
        assert_eq!((status, group.as_str()), (200, "X25519MLKEM768"));
        assert_eq!(offered.first(), Some(&rustls::NamedGroup::X25519MLKEM768));
        assert!(offered.contains(&rustls::NamedGroup::X25519));
        let (status, group, _) = handshake(vec![rustls::crypto::aws_lc_rs::kx_group::X25519]);
        assert_eq!((status, group.as_str()), (200, "X25519"));
    }
}

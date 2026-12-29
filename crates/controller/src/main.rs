use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use clap::Parser;
use sewa_controller::install::AgentFiles;
use sewa_controller::logging::{LogFormat, SERVICE_NAME, init_logging};
use sewa_controller::whois::{IpNet, Tailscale};
use sewa_controller::{AppState, MIGRATOR, router, status};

#[derive(Parser)]
#[command(
    name = "sewa-controller",
    version,
    about = "The sewa controller: hosts, their enrollment, and their status."
)]
struct Args {
    #[arg(
        long,
        env = "DATABASE_URL",
        hide_env_values = true,
        help = "PostgreSQL connection URL."
    )]
    database_url: String,

    #[arg(
        long,
        env = "SEWA_LISTEN",
        help = "Address and port to listen on, such as this machine's Tailscale address."
    )]
    listen: SocketAddr,

    #[arg(
        long,
        env = "SEWA_PUBLIC_URL",
        value_parser = parse_public_url,
        help = "The address agents reach the controller at, such as http://controller.example:8080. It goes into the install command."
    )]
    public_url: String,

    #[arg(
        long,
        env = "SEWA_ADMINS",
        value_delimiter = ',',
        required = true,
        help = "The Tailscale login names that may call the API, comma-separated."
    )]
    admins: Vec<String>,

    #[arg(
        long,
        env = "SEWA_AGENT_DIR",
        help = "The directory with the agent binary of each target, named sewa-agent-<target>. dev/agent-files.sh builds them."
    )]
    agent_dir: PathBuf,

    #[arg(
        long,
        env = "SEWA_TAILSCALE_SOCKET",
        default_value = "/var/run/tailscale/tailscaled.sock",
        help = "tailscaled's local API socket."
    )]
    tailscale_socket: PathBuf,

    #[arg(
        long,
        env = "SEWA_TRUST_PROXY",
        value_delimiter = ',',
        value_parser = IpNet::parse,
        help = "Proxy IP addresses or CIDRs whose X-Forwarded-For header is trusted for Tailscale WhoIs."
    )]
    trust_proxy: Vec<IpNet>,

    #[arg(
        long,
        value_enum,
        env = "SEWA_LOG_FORMAT",
        default_value_t = LogFormat::Json,
        help = "Log output format."
    )]
    log_format: LogFormat,
}

fn parse_public_url(value: &str) -> Result<String, String> {
    let value = value.trim().trim_end_matches('/');
    let rest = value
        .strip_prefix("http://")
        .or_else(|| value.strip_prefix("https://"))
        .ok_or("must start with http:// or https://")?;
    if rest.is_empty() || rest.contains(['@', '?', '#', '\'', ' ']) {
        return Err("must name a host, without credentials, query, or fragment".to_owned());
    }
    Ok(value.to_owned())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    init_logging(args.log_format);
    let admins: Vec<String> = args
        .admins
        .into_iter()
        .map(|admin| admin.trim().to_owned())
        .filter(|admin| !admin.is_empty())
        .collect();
    anyhow::ensure!(!admins.is_empty(), "SEWA_ADMINS names no one");
    let agent_files = AgentFiles::load(&args.agent_dir)?;
    let pool = sqlx::PgPool::connect(&args.database_url)
        .await
        .context("cannot connect to the database")?;
    MIGRATOR.run(&pool).await.context("cannot migrate")?;
    sewa_controller::desired::ensure_bootstrap(&pool)
        .await
        .context("cannot set up the bootstrap role")?;
    tokio::spawn(status::run_sweeper(pool.clone()));
    let state = AppState {
        pool,
        whois: Arc::new(Tailscale {
            socket: args.tailscale_socket,
        }),
        admins: Arc::new(admins),
        public_url: args.public_url,
        agent_files: Arc::new(agent_files),
        trusted_proxies: Arc::new(args.trust_proxy),
    };
    let listener = tokio::net::TcpListener::bind(args.listen)
        .await
        .with_context(|| format!("cannot listen on {}", args.listen))?;
    tracing::info!(
        "service.name" = SERVICE_NAME,
        listen = %args.listen,
        log_format = args.log_format.as_str(),
        "sewa-controller serves"
    );
    axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use clap::{CommandFactory, Parser};
    use sewa_controller::logging::LogFormat;

    use super::{Args, parse_public_url};

    fn base_args<'a>() -> Vec<&'a str> {
        vec![
            "sewa-controller",
            "--database-url",
            "postgres://sewa:sewa@127.0.0.1:5432/sewa",
            "--listen",
            "127.0.0.1:8080",
            "--public-url",
            "http://controller.example:8080",
            "--admins",
            "admin@example.com",
            "--agent-dir",
            "/tmp/agents",
        ]
    }

    #[test]
    fn public_urls() {
        assert_eq!(
            parse_public_url("http://controller.example:8080/").unwrap(),
            "http://controller.example:8080"
        );
        assert!(parse_public_url("controller.example").is_err());
        assert!(parse_public_url("http://user@controller.example").is_err());
        assert!(parse_public_url("https://").is_err());
    }

    #[test]
    fn log_format_defaults_to_json_and_accepts_override() {
        let parsed = Args::try_parse_from(base_args()).unwrap();
        assert_eq!(parsed.log_format, LogFormat::Json);

        let mut pretty_args = base_args();
        pretty_args.push("--log-format=pretty");
        let parsed = Args::try_parse_from(pretty_args).unwrap();
        assert_eq!(parsed.log_format, LogFormat::Pretty);

        let mut json_args = base_args();
        json_args.extend(["--log-format", "json"]);
        let parsed = Args::try_parse_from(json_args).unwrap();
        assert_eq!(parsed.log_format, LogFormat::Json);

        let command = Args::command();
        let arg = command
            .get_arguments()
            .find(|arg| arg.get_id() == "log_format")
            .unwrap();
        assert_eq!(arg.get_env(), Some(OsStr::new("SEWA_LOG_FORMAT")));
    }

    #[test]
    fn trust_proxy_defaults_empty_and_parses_list() {
        let parsed = Args::try_parse_from(base_args()).unwrap();
        assert!(parsed.trust_proxy.is_empty());

        let mut proxy_args = base_args();
        proxy_args.extend(["--trust-proxy", "127.0.0.1,::1,172.16.0.0/12"]);
        let parsed = Args::try_parse_from(proxy_args).unwrap();
        assert_eq!(parsed.trust_proxy.len(), 3);
        assert!(parsed.trust_proxy[0].contains("127.0.0.1".parse().unwrap()));
        assert!(parsed.trust_proxy[1].contains("::1".parse().unwrap()));
        assert!(parsed.trust_proxy[2].contains("172.18.0.1".parse().unwrap()));

        let command = Args::command();
        let arg = command
            .get_arguments()
            .find(|arg| arg.get_id() == "trust_proxy")
            .unwrap();
        assert_eq!(arg.get_env(), Some(OsStr::new("SEWA_TRUST_PROXY")));
    }
}

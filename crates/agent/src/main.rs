use std::io::Read;
use std::net::{IpAddr, Ipv6Addr};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use ureq::http::Uri;

mod logging;
mod native;
mod opamp;
mod outbox;
mod plan;
mod state;
mod worker;

use logging::{LogFormat, SERVICE_NAME, init_logging};
use opamp::{AGENT_VERSION, Host, POLL_INTERVAL};
use plan::Planner;
use state::State;
use worker::Worker;

#[derive(Debug, Parser)]
#[command(
    name = "sewa-agent",
    version = AGENT_VERSION,
    about = "The node side of sewa: reports this machine to the controller."
)]
struct Cli {
    #[arg(
        long,
        value_enum,
        env = "SEWA_LOG_FORMAT",
        default_value_t = LogFormat::Json,
        global = true,
        help = "Log output format."
    )]
    log_format: LogFormat,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(about = "Trade an install token for a credential and store it.")]
    Enroll(EnrollArgs),
    #[command(
        about = "Report this machine to the controller over OpAMP every 30 seconds, plan the configs it sends, and apply the current one when a pinned approver key signed its plan."
    )]
    Run(RunArgs),
    #[command(
        about = "Pin the approver keys, read as JSON from stdin, replacing the keys pinned before. The install script runs this; with no key pinned the agent applies nothing."
    )]
    Pin(PinArgs),
}

#[derive(Debug, Args)]
struct PinArgs {
    #[command(flatten)]
    state: StateArgs,
    #[arg(
        long,
        help = "Read the keys from the controller this agent enrolled with, instead of stdin. The enrollment stays."
    )]
    from_controller: bool,
}

#[derive(Debug, Args)]
struct StateArgs {
    #[arg(
        long,
        env = "SEWA_STATE_DIR",
        help = "Where the agent keeps its credential. Default: /var/lib/sewa on Linux, ~/Library/Application Support/sewa on macOS."
    )]
    state_dir: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct EnrollArgs {
    #[arg(
        long,
        help = "The controller's address, such as http://controller.example:8080."
    )]
    server: String,
    #[arg(long, help = "The single-use install token from the controller.")]
    token: String,
    #[command(flatten)]
    state: StateArgs,
}

#[derive(Debug, Args)]
struct RunArgs {
    #[command(flatten)]
    state: StateArgs,
    #[arg(
        long,
        env = "SEWA_MISE",
        default_value = "mise",
        help = "The mise binary that plans the configs."
    )]
    mise: PathBuf,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(cli.log_format);
    let result = match cli.command {
        Command::Enroll(args) => enroll(args),
        Command::Run(args) => run(args, cli.log_format),
        Command::Pin(args) => pin(args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("service.name" = SERVICE_NAME, %error, "sewa-agent failed");
            ExitCode::FAILURE
        }
    }
}

fn state(args: StateArgs) -> Result<State, String> {
    match args.state_dir {
        Some(dir) => Ok(State::new(dir)),
        None => state::default_dir()
            .map(State::new)
            .map_err(|error| format!("cannot find the state directory: {error}")),
    }
}

fn json_string(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            character if (character as u32) < 0x20 => {
                quoted.push_str(&format!("\\u{:04x}", character as u32));
            }
            character => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

fn enroll(args: EnrollArgs) -> Result<(), String> {
    let state = state(args.state)?;
    let server = args.server.trim().trim_end_matches('/').to_owned();
    let body = format!("{{\"token\":{}}}", json_string(args.token.trim()));
    let mut response = opamp::http_agent()
        .post(format!("{server}/v1/enroll"))
        .header("Content-Type", "application/json")
        .send(body)
        .map_err(|error| format!("cannot reach {server}: {error}"))?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(4096)
        .read_to_string()
        .map_err(|error| format!("cannot read the answer: {error}"))?;
    match status {
        200 => {}
        401 => return Err("the token is unknown, used, or expired".to_owned()),
        403 => return Err("the controller does not see this machine on the tailnet".to_owned()),
        status => return Err(format!("the controller answered {status}: {}", text.trim())),
    }
    let credential = text.trim();
    if credential.is_empty() || !credential.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err("the controller sent no credential".to_owned());
    }
    state
        .store_enrollment(&server, credential)
        .map_err(|error| {
            format!(
                "cannot store the credential in {}: {error}",
                state.dir.display()
            )
        })?;
    tracing::info!(
        "service.name" = SERVICE_NAME,
        server = %server,
        "enrolled with controller"
    );
    Ok(())
}

const KEYS_LIMIT: u64 = 1024 * 1024;

fn keys_url(server: &str) -> Option<Uri> {
    let uri: Uri = format!("{server}/approvers").parse().ok()?;
    let host = uri.host()?;
    let loopback = match host.strip_prefix('[') {
        Some(bracketed) => bracketed
            .strip_suffix(']')
            .and_then(|ip| ip.parse::<Ipv6Addr>().ok())
            .is_some_and(|ip| ip.is_loopback()),
        None => {
            host.eq_ignore_ascii_case("localhost")
                || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
        }
    };
    match uri.scheme_str() {
        Some(scheme) if scheme.eq_ignore_ascii_case("https") => Some(uri),
        Some(scheme) if scheme.eq_ignore_ascii_case("http") && loopback => Some(uri),
        _ => None,
    }
}

fn controller_keys(state: &State) -> Result<String, String> {
    let (server, _) = state
        .enrollment()
        .map_err(|error| format!("not enrolled ({error}); run sewa-agent enroll first"))?;
    let url = keys_url(&server).ok_or_else(|| {
        format!(
            "the stored server {server} does not use https, so anyone on the path could swap the keys; pin from stdin with keys you got through a separately authenticated channel instead"
        )
    })?;
    let mut response = opamp::http_agent()
        .get(url)
        .call()
        .map_err(|error| format!("cannot reach {server}: {error}"))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("the controller answered {status}"));
    }
    response
        .body_mut()
        .with_config()
        .limit(KEYS_LIMIT)
        .read_to_string()
        .map_err(|error| format!("cannot read the keys: {error}"))
}

fn pin(args: PinArgs) -> Result<(), String> {
    let state = state(args.state)?;
    let input = if args.from_controller {
        controller_keys(&state)?
    } else {
        let mut input = String::new();
        std::io::stdin()
            .take(KEYS_LIMIT)
            .read_to_string(&mut input)
            .map_err(|error| format!("cannot read the keys: {error}"))?;
        input
    };
    let pinned: sewa_approval::Pinned =
        serde_json::from_str(&input).map_err(|error| format!("cannot read the keys: {error}"))?;
    for key in &pinned.keys {
        sewa_approval::approver_key(key).map_err(|rejection| {
            format!(
                "the {} key of {} does not load: {rejection}",
                key.algorithm, key.login
            )
        })?;
    }
    state
        .store_approvers(&pinned)
        .map_err(|error| format!("cannot store the keys in {}: {error}", state.dir.display()))?;
    if pinned.keys.is_empty() {
        tracing::warn!("service.name" = SERVICE_NAME, "no approver key pinned");
    } else {
        tracing::info!(
            "service.name" = SERVICE_NAME,
            approver_count = pinned.keys.len(),
            algorithms = %pinned
                .keys
                .iter()
                .map(|key| key.algorithm.to_string())
                .collect::<Vec<_>>()
                .join(","),
            rp_id = %pinned.rp_id,
            "pinned approver keys"
        );
    }
    Ok(())
}

fn run(args: RunArgs, log_format: LogFormat) -> Result<(), String> {
    let state = state(args.state)?;
    let (server, credential) = state
        .enrollment()
        .map_err(|error| format!("not enrolled ({error}); run sewa-agent enroll first"))?;
    let uid = state
        .instance_uid()
        .map_err(|error| format!("cannot keep the instance UID: {error}"))?;
    let url = format!("{server}/v1/opamp");
    let agent = opamp::http_agent();
    let host = Host::this();
    tracing::info!(
        "service.name" = SERVICE_NAME,
        version = AGENT_VERSION,
        server = %server,
        user = %host.user,
        log_format = log_format.as_str(),
        "sewa-agent started"
    );
    if state.approvers().keys.is_empty() {
        tracing::warn!("service.name" = SERVICE_NAME, "no approver key pinned");
    }
    let planner = Planner::new(&state.dir, args.mise);
    let mut worker = Worker::new(planner, state, uid);
    worker.boot();
    let mut sequence_num: u64 = 0;
    let mut failing = false;
    loop {
        let message = opamp::message(uid, sequence_num, &host);
        match worker.exchange(message, |message| {
            opamp::exchange(&agent, &url, &credential, message)
        }) {
            Ok(()) => {
                if failing {
                    tracing::info!("service.name" = SERVICE_NAME, "controller reachable again");
                }
                failing = false;
            }
            Err(error) => {
                if !failing {
                    tracing::warn!(
                        "service.name" = SERVICE_NAME,
                        %error,
                        outbox_len = worker.outbox.len(),
                        "cannot report to controller"
                    );
                }
                failing = true;
            }
        }
        sequence_num = sequence_num.wrapping_add(1);
        worker.tick(std::time::Instant::now());
        if failing || worker.outbox.is_empty() {
            std::thread::sleep(POLL_INTERVAL);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use clap::{CommandFactory, Parser};

    use super::{Cli, LogFormat, json_string, keys_url};

    #[test]
    fn quotes_json() {
        assert_eq!(json_string(r#"a"b\c"#), r#""a\"b\\c""#);
        assert_eq!(json_string("a\nb"), r#""a\u000ab""#);
    }

    #[test]
    fn keys_come_only_over_https_or_loopback() {
        for server in [
            "https://controller.example",
            "HTTPS://controller.example:8443/",
            "http://127.0.0.1:8080",
            "http://127.9.0.1",
            "http://localhost:8080/sewa",
            "http://[::1]:8080",
        ] {
            assert!(keys_url(server).is_some(), "{server}");
        }
        for server in [
            "http://controller.example:8080",
            "http://100.64.0.1:8080",
            "http://127.0.0.1@controller.example",
            "http://localhost.controller.example",
            "http://[::2]:8080",
            "http://[::1",
            "http://[127.0.0.1]",
            "ftp://127.0.0.1",
            "controller.example",
        ] {
            assert!(keys_url(server).is_none(), "{server}");
        }
    }

    #[test]
    fn log_format_defaults_to_json_and_accepts_override() {
        let parsed = Cli::try_parse_from(["sewa-agent", "run"]).unwrap();
        assert_eq!(parsed.log_format, LogFormat::Json);

        let parsed = Cli::try_parse_from(["sewa-agent", "--log-format=pretty", "run"]).unwrap();
        assert_eq!(parsed.log_format, LogFormat::Pretty);

        let parsed = Cli::try_parse_from(["sewa-agent", "run", "--log-format", "pretty"]).unwrap();
        assert_eq!(parsed.log_format, LogFormat::Pretty);

        let parsed = Cli::try_parse_from(["sewa-agent", "pin", "--log-format=json"]).unwrap();
        assert_eq!(parsed.log_format, LogFormat::Json);

        let command = Cli::command();
        let arg = command
            .get_arguments()
            .find(|arg| arg.get_id() == "log_format")
            .unwrap();
        assert_eq!(arg.get_env(), Some(OsStr::new("SEWA_LOG_FORMAT")));
    }
}

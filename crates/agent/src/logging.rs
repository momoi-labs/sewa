use clap::ValueEnum;
use tracing::Subscriber;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;

pub const SERVICE_NAME: &str = "sewa-agent";

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogFormat {
    Json,
    Pretty,
}

impl LogFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Pretty => "pretty",
        }
    }
}

pub fn make_subscriber<W>(
    format: LogFormat,
    filter: EnvFilter,
    writer: W,
) -> Box<dyn Subscriber + Send + Sync>
where
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    match format {
        LogFormat::Json => Box::new(
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(writer)
                .json()
                .flatten_event(true)
                .with_current_span(false)
                .with_span_list(false)
                .finish(),
        ),
        LogFormat::Pretty => Box::new(
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(writer)
                .finish(),
        ),
    }
}

pub fn init_logging(format: LogFormat) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let subscriber = make_subscriber(format, filter, std::io::stdout);
    let _ = tracing::subscriber::set_global_default(subscriber);
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use serde_json::Value;
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::fmt::MakeWriter;

    use super::{LogFormat, SERVICE_NAME, make_subscriber};

    #[derive(Clone, Default)]
    struct BufferWriter(Arc<Mutex<Vec<u8>>>);

    impl BufferWriter {
        fn output(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    struct BufferGuard(Arc<Mutex<Vec<u8>>>);

    impl io::Write for BufferGuard {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for BufferWriter {
        type Writer = BufferGuard;

        fn make_writer(&'a self) -> Self::Writer {
            BufferGuard(self.0.clone())
        }
    }

    #[test]
    fn json_subscriber_emits_flat_ndjson() {
        let buffer = BufferWriter::default();
        let subscriber = make_subscriber(LogFormat::Json, EnvFilter::new("info"), buffer.clone());

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                "service.name" = SERVICE_NAME,
                log_format = LogFormat::Json.as_str(),
                "sewa-agent started"
            );
        });

        let raw_output = buffer.output();
        let lines: Vec<&str> = raw_output.lines().collect();
        assert_eq!(lines.len(), 1);
        let event: Value = serde_json::from_str(lines[0]).unwrap();
        assert!(event.get("fields").is_none());
        assert_eq!(event["level"], "INFO");
        assert_eq!(event["service.name"], SERVICE_NAME);
        assert_eq!(event["log_format"], "json");
        assert_eq!(event["message"], "sewa-agent started");
    }

    #[test]
    fn pretty_subscriber_emits_single_line_non_json() {
        let buffer = BufferWriter::default();
        let subscriber = make_subscriber(LogFormat::Pretty, EnvFilter::new("info"), buffer.clone());

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                "service.name" = SERVICE_NAME,
                log_format = LogFormat::Pretty.as_str(),
                "sewa-agent started"
            );
        });

        let raw_output = buffer.output();
        let lines: Vec<&str> = raw_output.lines().collect();
        assert_eq!(lines.len(), 1);
        assert!(serde_json::from_str::<Value>(lines[0]).is_err());
        assert!(lines[0].contains("sewa-agent started"));
        assert!(lines[0].contains("log_format"));
        assert!(lines[0].contains("pretty"));
    }
}

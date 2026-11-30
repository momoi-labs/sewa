use std::time::Instant;

use axum::body::HttpBody;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use clap::ValueEnum;
use tracing::Subscriber;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;
use uuid::Uuid;

pub const SERVICE_NAME: &str = "sewa-controller";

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceContext {
    pub trace_id: String,
    pub span_id: String,
    pub trace_flags: String,
}

impl TraceContext {
    pub fn from_header(raw: Option<&str>) -> Self {
        let span_id = generate_span_id();
        if let Some((trace_id, trace_flags)) = raw.and_then(parse_traceparent) {
            return Self {
                trace_id: trace_id.to_owned(),
                span_id,
                trace_flags: trace_flags.to_owned(),
            };
        }
        Self {
            trace_id: generate_trace_id(),
            span_id,
            trace_flags: "01".to_owned(),
        }
    }

    pub fn traceparent_header(&self) -> String {
        format!("00-{}-{}-{}", self.trace_id, self.span_id, self.trace_flags)
    }
}

pub fn parse_traceparent(raw: &str) -> Option<(&str, &str)> {
    let trimmed = raw.trim();
    let mut parts = trimmed.split('-');
    let version = parts.next()?;
    let trace_id = parts.next()?;
    let parent_id = parts.next()?;
    let flags = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if version != "00" {
        return None;
    }
    if trace_id.len() != 32 || !is_lower_hex(trace_id) || is_all_zeros(trace_id) {
        return None;
    }
    if parent_id.len() != 16 || !is_lower_hex(parent_id) || is_all_zeros(parent_id) {
        return None;
    }
    if flags.len() != 2 || !is_lower_hex(flags) {
        return None;
    }
    Some((trace_id, flags))
}

pub async fn http_middleware(mut request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let incoming_traceparent = request
        .headers()
        .get("traceparent")
        .and_then(|value| value.to_str().ok());
    let trace_ctx = TraceContext::from_header(incoming_traceparent);
    let request_id = Uuid::new_v4().to_string();

    request.extensions_mut().insert(trace_ctx.clone());

    let mut response = next.run(request).await;
    let status = response.status().as_u16();
    let body_size = response_body_size(&response);

    attach_trace_headers(response.headers_mut(), &request_id, &trace_ctx);
    emit_request_log(
        &trace_ctx,
        method.as_str(),
        status,
        &path,
        started,
        body_size,
    );

    response
}

fn response_body_size(response: &Response) -> Option<u64> {
    response.body().size_hint().exact().or_else(|| {
        response
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
    })
}

fn attach_trace_headers(headers: &mut HeaderMap, request_id: &str, trace_ctx: &TraceContext) {
    if let Ok(value) = HeaderValue::from_str(request_id) {
        headers.insert(HeaderName::from_static("x-request-id"), value);
    }
    if let Ok(value) = HeaderValue::from_str(&trace_ctx.traceparent_header()) {
        headers.insert(HeaderName::from_static("traceparent"), value);
    }
}

fn emit_request_log(
    trace_ctx: &TraceContext,
    method: &str,
    status: u16,
    path: &str,
    started: Instant,
    body_size: Option<u64>,
) {
    let duration_ms = ((started.elapsed().as_secs_f64() * 1_000_000.0).round()) / 1000.0;
    macro_rules! emit_http_event {
        ($macro:ident) => {
            tracing::$macro!(
                "service.name" = SERVICE_NAME,
                trace_id = %trace_ctx.trace_id,
                span_id = %trace_ctx.span_id,
                "http.request.method" = %method,
                "http.response.status_code" = status,
                "url.path" = %path,
                duration_ms = duration_ms,
                "http.response.body.size" = body_size,
                "http request completed"
            );
        };
    }
    if status >= 500 {
        emit_http_event!(error);
    } else if status >= 400 {
        emit_http_event!(warn);
    } else {
        emit_http_event!(info);
    }
}

fn is_lower_hex(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_all_zeros(s: &str) -> bool {
    s.bytes().all(|b| b == b'0')
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn generate_trace_id() -> String {
    loop {
        let bytes = *Uuid::new_v4().as_bytes();
        if bytes.iter().any(|&b| b != 0) {
            return encode_hex(&bytes);
        }
    }
}

fn generate_span_id() -> String {
    loop {
        let bytes = *Uuid::new_v4().as_bytes();
        let span = &bytes[..8];
        if span.iter().any(|&b| b != 0) {
            return encode_hex(span);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::middleware;
    use axum::routing::get;
    use serde_json::Value;
    use tower::ServiceExt;
    use tracing::instrument::WithSubscriber;
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::fmt::MakeWriter;
    use uuid::Uuid;

    use super::{
        LogFormat, SERVICE_NAME, TraceContext, http_middleware, make_subscriber, parse_traceparent,
    };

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

    fn test_router() -> Router {
        Router::new()
            .route("/ok", get(|| async { (StatusCode::OK, "hello") }))
            .route(
                "/missing",
                get(|| async { (StatusCode::NOT_FOUND, "nope") }),
            )
            .route(
                "/boom",
                get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "fail") }),
            )
            .layer(middleware::from_fn(http_middleware))
    }

    #[test]
    fn parse_traceparent_accepts_valid_v00_headers() {
        let valid = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
        assert_eq!(
            parse_traceparent(valid),
            Some(("4bf92f3577b34da6a3ce929d0e0e4736", "01"))
        );

        let trimmed = "  00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-00  ";
        assert_eq!(
            parse_traceparent(trimmed),
            Some(("4bf92f3577b34da6a3ce929d0e0e4736", "00"))
        );
    }

    #[test]
    fn parse_traceparent_rejects_invalid_headers() {
        let cases = [
            "",
            "invalid",
            "01-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
            "ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
            "00-4BF92F3577B34DA6A3CE929D0E0E4736-00f067aa0ba902b7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00F067AA0BA902B7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-0A",
            "00-00000000000000000000000000000000-00f067aa0ba902b7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-0000000000000000-01",
            "00-4bf92f3577b34da6a3ce929d0e0e473-00f067aa0ba902b7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-1",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01-extra",
            "00-zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz-00f067aa0ba902b7-01",
        ];
        for raw in cases {
            assert_eq!(
                parse_traceparent(raw),
                None,
                "expected rejection for {raw:?}"
            );
        }
    }

    #[test]
    fn trace_context_propagates_or_generates_ids() {
        let incoming = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-00";
        let propagated = TraceContext::from_header(Some(incoming));
        assert_eq!(propagated.trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
        assert_eq!(propagated.trace_flags, "00");
        assert_eq!(propagated.span_id.len(), 16);
        assert_ne!(propagated.span_id, "00f067aa0ba902b7");
        assert!(parse_traceparent(&propagated.traceparent_header()).is_some());

        let generated = TraceContext::from_header(Some("malformed"));
        assert_eq!(generated.trace_id.len(), 32);
        assert_eq!(generated.span_id.len(), 16);
        assert_eq!(generated.trace_flags, "01");
        assert!(parse_traceparent(&generated.traceparent_header()).is_some());
    }

    #[tokio::test]
    async fn json_middleware_emits_flat_otel_log_and_echoes_headers() {
        let buffer = BufferWriter::default();
        let subscriber = make_subscriber(LogFormat::Json, EnvFilter::new("info"), buffer.clone());

        let incoming = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
        let request = Request::get("/ok?token=super-secret-value")
            .header("traceparent", incoming)
            .header("authorization", "Bearer top-secret")
            .body(Body::empty())
            .unwrap();

        let response = test_router()
            .oneshot(request)
            .with_subscriber(subscriber)
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);

        let response_traceparent = response
            .headers()
            .get("traceparent")
            .unwrap()
            .to_str()
            .unwrap();
        let (trace_id, flags) = parse_traceparent(response_traceparent).unwrap();
        assert_eq!(trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
        assert_eq!(flags, "01");
        let response_span_id = response_traceparent.split('-').nth(2).unwrap();
        assert_ne!(response_span_id, "00f067aa0ba902b7");

        let request_id = response
            .headers()
            .get("x-request-id")
            .unwrap()
            .to_str()
            .unwrap();
        let parsed_uuid = Uuid::parse_str(request_id).unwrap();
        assert_eq!(parsed_uuid.get_version_num(), 4);

        let raw_output = buffer.output();
        assert!(!raw_output.contains("super-secret-value"));
        assert!(!raw_output.contains("top-secret"));
        let lines: Vec<&str> = raw_output.lines().collect();
        assert_eq!(lines.len(), 1, "expected one log line, got: {raw_output}");

        let event: Value = serde_json::from_str(lines[0]).unwrap();
        assert!(event.get("fields").is_none());
        assert!(event.get("span").is_none());
        assert!(event.get("spans").is_none());
        assert!(event["timestamp"].is_string());
        assert_eq!(event["level"], "INFO");
        assert_eq!(event["message"], "http request completed");
        assert_eq!(event["service.name"], SERVICE_NAME);
        assert_eq!(event["trace_id"], "4bf92f3577b34da6a3ce929d0e0e4736");
        assert_eq!(event["span_id"], response_span_id);
        assert_eq!(event["http.request.method"], "GET");
        assert_eq!(event["http.response.status_code"], 200);
        assert_eq!(event["url.path"], "/ok");
        assert_eq!(event["http.response.body.size"], 5);
        assert!(event["duration_ms"].is_number());
    }

    #[tokio::test]
    async fn middleware_generates_trace_context_and_maps_status_levels() {
        let buffer = BufferWriter::default();
        let subscriber = make_subscriber(LogFormat::Json, EnvFilter::new("info"), buffer.clone());
        let app = test_router();

        async {
            let warn_resp = app
                .clone()
                .oneshot(Request::get("/missing").body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(warn_resp.status(), StatusCode::NOT_FOUND);
            let tp = warn_resp
                .headers()
                .get("traceparent")
                .unwrap()
                .to_str()
                .unwrap();
            assert!(parse_traceparent(tp).is_some());

            let err_resp = app
                .clone()
                .oneshot(Request::get("/boom").body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(err_resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
        }
        .with_subscriber(subscriber)
        .await;

        let events: Vec<Value> = buffer
            .output()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["level"], "WARN");
        assert_eq!(events[0]["http.response.status_code"], 404);
        assert_eq!(events[1]["level"], "ERROR");
        assert_eq!(events[1]["http.response.status_code"], 500);
    }

    #[tokio::test]
    async fn pretty_format_emits_single_line_non_json_output() {
        let buffer = BufferWriter::default();
        let subscriber = make_subscriber(LogFormat::Pretty, EnvFilter::new("info"), buffer.clone());

        let response = test_router()
            .oneshot(Request::get("/ok").body(Body::empty()).unwrap())
            .with_subscriber(subscriber)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let raw_output = buffer.output();
        let lines: Vec<&str> = raw_output.lines().collect();
        assert_eq!(
            lines.len(),
            1,
            "expected single-line pretty log: {raw_output}"
        );
        assert!(serde_json::from_str::<Value>(lines[0]).is_err());
        assert!(lines[0].contains("http request completed"));
        assert!(lines[0].contains("http.request.method"));
        assert!(lines[0].contains("GET"));
        assert!(lines[0].contains("url.path"));
        assert!(lines[0].contains("/ok"));
    }
}

//! Lemonnetes's code runner: an MCP server with one tool, `run`, which runs Python or shell in a
//! sandbox of its own, claimed from agent-sandbox for that one call and deleted after it.

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::dbg_macro,
        clippy::indexing_slicing
    )
)]

mod metrics;
mod sandbox;

use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use http::{Request, Response, StatusCode};
use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use policy::CallerKind;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tracing::Level;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use crate::metrics::Metrics;
use crate::sandbox::{Language, MAX_OUTPUT, Sandboxes};

const LISTEN: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8080);
const METRICS: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::UNSPECIFIED), 9090);
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest program a call takes.
const MAX_CODE: u64 = 256 << 10;

#[derive(Clone)]
struct Runner {
    sandboxes: Arc<Sandboxes>,
    /// Runs at once; a call past them is told to try again.
    runs: Arc<Semaphore>,
    limit: Duration,
    metrics: Arc<Metrics>,
}

impl Runner {
    fn tool(&self) -> Tool {
        let schema = json!({
            "type": "object",
            "properties": {
                "language": {"type": "string", "enum": ["python", "shell"]},
                "code": {"type": "string", "maxLength": MAX_CODE},
            },
            "required": ["language", "code"],
            "additionalProperties": false,
        });
        Tool::new(
            "run",
            format!(
                "Runs a Python 3 program (language python) or a POSIX shell script (language shell) in a new sandbox with no network, no credentials, and no files from earlier calls, and returns its exit code, stdout, and stderr, each cut to its first {} KiB. It runs for at most {} s.",
                MAX_OUTPUT >> 10,
                self.limit.as_secs()
            ),
            schema.as_object().cloned().unwrap_or_default(),
        )
    }
}

/// A result the model reads as a failure, saying why.
fn failed(why: &str) -> CallToolResult {
    CallToolResult::structured_error(json!({"error": why}))
}

impl ServerHandler for Runner {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + Send + '_ {
        std::future::ready(Ok(ListToolsResult::with_all_items(vec![self.tool()])))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if request.name != "run" {
            return Err(ErrorData::invalid_params("the only tool is run", None));
        }
        // Set by the gateway, never by its client.
        let caller = context
            .extensions
            .get::<http::request::Parts>()
            .and_then(|parts| parts.headers.get(CallerKind::HEADER))
            .and_then(|value| value.to_str().ok())
            .map_or(CallerKind::Unknown, CallerKind::parse);
        let arguments = request.arguments.unwrap_or_default();
        let language = arguments
            .get("language")
            .and_then(Value::as_str)
            .and_then(Language::parse);
        let code = arguments
            .get("code")
            .and_then(Value::as_str)
            .filter(|c| c.len() as u64 <= MAX_CODE);
        let (Some(language), Some(code)) = (language, code) else {
            return Ok(failed(&format!(
                "send language, python or shell, and code, at most {} KiB",
                MAX_CODE >> 10
            ))
            .into());
        };
        let Ok(_run) = self.runs.clone().try_acquire_owned() else {
            self.metrics.ended("busy", caller);
            return Ok(failed("the code runner is busy; try again shortly").into());
        };
        let result = match self
            .sandboxes
            .run(language, code, caller, &context.ct)
            .await
        {
            Ok(ran) => {
                tracing::info!(
                    started_in_ms = ran.started_in.as_millis(),
                    exit_code = ran.exit_code,
                    caller_kind = caller.as_str(),
                    "ran a program"
                );
                self.metrics.started(ran.started_in);
                let outcome = if ran.exit_code.is_some() {
                    "exited"
                } else {
                    "timed_out"
                };
                self.metrics.ended(outcome, caller);
                let text = |o: &sandbox::Output| String::from_utf8_lossy(&o.kept).into_owned();
                let result = json!({
                    "exitCode": ran.exit_code,
                    "timedOut": ran.exit_code.is_none(),
                    "stdout": text(&ran.stdout),
                    "stderr": text(&ran.stderr),
                    "stdoutBytes": ran.stdout.total,
                    "stderrBytes": ran.stderr.total,
                });
                if ran.exit_code.is_some() {
                    CallToolResult::structured(result)
                } else {
                    CallToolResult::structured_error(result)
                }
            }
            Err(sandbox::Failed(why)) => {
                tracing::warn!(why, "a program didn't run");
                self.metrics.ended("failed", caller);
                failed(&why)
            }
        };
        Ok(result.into())
    }
}

fn setting(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is unset"))
}

async fn run() -> Result<(), String> {
    let namespace = setting("L8S_SANDBOX_NAMESPACE")?;
    let pool = setting("L8S_SANDBOX_POOL")?;
    let hosts = setting("L8S_RUNNER_HOSTS")?;
    let limit: u64 = setting("L8S_RUN_SECONDS")?
        .parse()
        .map_err(|e| format!("L8S_RUN_SECONDS: {e}"))?;
    if limit > sandbox::MAX_RUN.as_secs() {
        return Err(format!(
            "L8S_RUN_SECONDS is at most {}, so a call ends before the gateway stops waiting",
            sandbox::MAX_RUN.as_secs()
        ));
    }
    let runs: usize = setting("L8S_RUNS")?
        .parse()
        .map_err(|e| format!("L8S_RUNS: {e}"))?;
    let client = kube::Client::try_default()
        .await
        .map_err(|e| e.to_string())?;
    let limit = Duration::from_secs(limit);
    let metrics = Arc::new(Metrics::default());
    let runner = Runner {
        sandboxes: Arc::new(Sandboxes::new(client, &namespace, pool, limit)),
        runs: Arc::new(Semaphore::new(runs)),
        limit,
        metrics: metrics.clone(),
    };
    let scraped = TcpListener::bind(METRICS)
        .await
        .map_err(|e| format!("{METRICS}: {e}"))?;
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = scraped.accept().await else {
                continue;
            };
            let metrics = metrics.clone();
            let service = service_fn(move |request: Request<Incoming>| {
                let (status, body) = if request.uri().path() == "/metrics" {
                    (StatusCode::OK, metrics.encode())
                } else {
                    (StatusCode::NOT_FOUND, String::new())
                };
                let mut response = Response::new(Full::new(Bytes::from(body)));
                *response.status_mut() = status;
                std::future::ready(Ok::<_, Infallible>(response))
            });
            tokio::spawn(
                http1::Builder::new()
                    .timer(TokioTimer::new())
                    .header_read_timeout(HEADER_TIMEOUT)
                    .serve_connection(TokioIo::new(stream), service),
            );
        }
    });
    // Stateless, answered in JSON: each call stands alone, as each sandbox does.
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_allowed_hosts(hosts.split(',').map(str::to_owned));
    let service = TowerToHyperService::new(StreamableHttpService::new(
        move || Ok(runner.clone()),
        Arc::new(LocalSessionManager::default()),
        config,
    ));
    let listener = TcpListener::bind(LISTEN)
        .await
        .map_err(|e| format!("{LISTEN}: {e}"))?;
    tracing::info!(listen = %LISTEN, metrics = %METRICS, "serving");
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let service = service.clone();
        tokio::spawn(async move {
            let connection = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_TIMEOUT)
                .serve_connection(TokioIo::new(stream), service);
            if let Err(error) = connection.await {
                tracing::debug!(%error, "a connection ended with an error");
            }
        });
    }
}

fn main() -> ExitCode {
    // The runner's own lines at info; rmcp's at info repeat each request's client details.
    tracing_subscriber::fmt()
        .json()
        .with_current_span(false)
        .with_span_list(false)
        .finish()
        .with(
            Targets::new()
                .with_target(env!("CARGO_CRATE_NAME"), Level::INFO)
                .with_default(Level::WARN),
        )
        .init();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            tracing::error!(%error, "no runtime");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error, "stopped");
            ExitCode::FAILURE
        }
    }
}

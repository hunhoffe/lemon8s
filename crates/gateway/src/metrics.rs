//! The gateway's metrics, in Prometheus's text format on a port of their own: totals by route,
//! tags, outcome, and engine, and never a person, key, session, request, prompt, or answer.

use std::time::Duration;

use prometheus_client::encoding::EncodeLabelSet;
use prometheus_client::encoding::text::encode;
use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::gauge::Gauge;
use prometheus_client::metrics::histogram::Histogram;
use prometheus_client::registry::{Registry, Unit};

use crate::fields::{Route, Usage};

/// The route of `/v1/models`, which carries no prompt.
pub const MODELS: &str = "models";

/// The route of `/mcp`, the tools'.
pub const TOOLS: &str = "mcp";

/// With 2 s a bound, as the roadmap's chat target is.
const FIRST_TOKEN_BUCKETS: [f64; 16] = [
    0.05, 0.1, 0.2, 0.3, 0.5, 0.75, 1.0, 1.5, 2.0, 2.5, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0,
];

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Answered {
    route: &'static str,
    tags: String,
    outcome: &'static str,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Tokens {
    engine: String,
    kind: &'static str,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Client {
    kind: &'static str,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct Engine {
    engine: String,
    state: &'static str,
}

/// An engine at a scrape: the tags of the keys it serves, once control reports it, and its
/// requests running and waiting.
pub struct EngineLoad<'a> {
    pub name: &'a str,
    pub tags: Option<&'a str>,
    pub running: usize,
    pub waiting: usize,
}

pub struct Metrics {
    registry: Registry,
    requests: Family<Answered, Counter>,
    tokens: Family<Tokens, Counter>,
    first_token: Family<Client, Histogram, fn() -> Histogram>,
    engine_requests: Family<Engine, Gauge>,
    /// Control's counts, with no labels, and none while control can't decide.
    users: Family<[(&'static str, &'static str); 0], Gauge>,
    sessions: Family<[(&'static str, &'static str); 0], Gauge>,
}

impl Default for Metrics {
    fn default() -> Self {
        let requests = Family::<Answered, Counter>::default();
        let tokens = Family::<Tokens, Counter>::default();
        let first_token: Family<Client, Histogram, fn() -> Histogram> =
            Family::new_with_constructor(|| Histogram::new(FIRST_TOKEN_BUCKETS));
        let engine_requests = Family::<Engine, Gauge>::default();
        // At zero from the start, so a rate counts the first requests too.
        for kind in ["agent", "chat"] {
            drop(first_token.get_or_create(&Client { kind }));
        }
        let users = Family::default();
        let sessions = Family::default();
        let mut root = Registry::default();
        root.register("l8s_users", "Users control knows", users.clone());
        root.register(
            "l8s_sessions",
            "Sessions control knows, open or not yet ended",
            sessions.clone(),
        );
        let registry = root.sub_registry_with_prefix("l8s_gateway");
        registry.register(
            "requests",
            "Requests by route, the tags of their key, and how they ended: ok, cut, engine_error, or the refusal's code",
            requests.clone(),
        );
        registry.register(
            "tokens",
            "Prompt and completion tokens each engine reported in its answers",
            tokens.clone(),
        );
        registry.register_with_unit(
            "first_token",
            "Time from a request's arrival to the first generated output of its streamed answer, for agents (requests with tools) and chat",
            Unit::Seconds,
            first_token.clone(),
        );
        registry.register(
            "engine_requests",
            "Requests each engine is running, and those waiting for it",
            engine_requests.clone(),
        );
        Self {
            registry: root,
            requests,
            tokens,
            first_token,
            engine_requests,
            users,
            sessions,
        }
    }
}

impl Metrics {
    pub fn request(&self, route: &'static str, tags: &str, outcome: &'static str) {
        self.requests
            .get_or_create(&Answered {
                route,
                tags: tags.to_owned(),
                outcome,
            })
            .inc();
    }

    pub fn tokens(&self, engine: &str, usage: Usage) {
        for (kind, count) in [("prompt", usage.prompt), ("completion", usage.completion)] {
            if let Some(count) = count {
                self.tokens
                    .get_or_create(&Tokens {
                        engine: engine.to_owned(),
                        kind,
                    })
                    .inc_by(count);
            }
        }
    }

    pub fn first_token(&self, agent: bool, after: Duration) {
        let kind = if agent { "agent" } else { "chat" };
        self.first_token
            .get_or_create(&Client { kind })
            .observe(after.as_secs_f64());
    }

    /// The metrics as Prometheus reads them, with `engines` and control's `users` and `sessions`.
    /// An engine's series start at zero, so a rate counts its first requests too.
    pub fn encode(
        &self,
        engines: &[EngineLoad],
        users: Option<usize>,
        sessions: Option<usize>,
    ) -> String {
        for (family, count) in [(&self.users, users), (&self.sessions, sessions)] {
            if let Some(count) = count {
                family
                    .get_or_create(&[])
                    .set(i64::try_from(count).unwrap_or(i64::MAX));
            } else {
                family.clear();
            }
        }
        for engine in engines {
            for (state, count) in [("running", engine.running), ("waiting", engine.waiting)] {
                self.engine_requests
                    .get_or_create(&Engine {
                        engine: engine.name.to_owned(),
                        state,
                    })
                    .set(i64::try_from(count).unwrap_or(i64::MAX));
            }
            for kind in ["prompt", "completion"] {
                drop(self.tokens.get_or_create(&Tokens {
                    engine: engine.name.to_owned(),
                    kind,
                }));
            }
            let Some(tags) = engine.tags else {
                continue;
            };
            let routes = [
                Route::ChatCompletions,
                Route::Responses,
                Route::Messages,
                Route::Embeddings,
                Route::Rerank,
                Route::Transcriptions,
                Route::Speech,
                Route::ImageGenerations,
            ]
            .map(Route::as_str)
            .into_iter()
            .chain([MODELS, TOOLS]);
            for route in routes {
                drop(self.requests.get_or_create(&Answered {
                    route,
                    tags: tags.to_owned(),
                    outcome: "ok",
                }));
            }
        }
        let mut text = String::new();
        if let Err(error) = encode(&mut text, &self.registry) {
            tracing::warn!(%error, "couldn't encode the metrics");
        }
        text
    }
}

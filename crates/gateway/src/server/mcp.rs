//! `/mcp`: MCP's streamable HTTP, passed to agentgateway with the session's tags, which no client
//! sends. One JSON-RPC message per request, of the methods tools need, and each `tools/call`
//! decided by control before it leaves.

use std::borrow::Cow;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use control::{KeyHash, Name, TAGS_HEADER};
use http::header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE};
use http::{HeaderName, HeaderValue, Method, Request, Response, StatusCode};
use http_body::Frame;
use http_body_util::{BodyExt, Full};
use policy::{CallerKind, Label, TOOL_ANSWER_TIMEOUT};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tokio::time::{Instant, Sleep};

use super::{BoxError, Gateway, full};
use crate::refusal::Refusal;

/// The largest message: a tool call's arguments, such as code to run, are well below it.
const MAX_MESSAGE: usize = 1 << 20;

/// The methods a client may send. A response, to a request agentgateway sent, also passes.
/// Resources, prompts, completions, logging, and sampling stay out until a tool needs them.
const METHODS: [&str; 6] = [
    "initialize",
    "notifications/initialized",
    "ping",
    "tools/list",
    "tools/call",
    "notifications/cancelled",
];

/// The headers of MCP's transport that go on as they came, in each direction.
const SESSION: HeaderName = HeaderName::from_static("mcp-session-id");
const VERSION: HeaderName = HeaderName::from_static("mcp-protocol-version");

/// A checked message: its id, for a refusal's reply, and the tool a `tools/call` names, by the
/// prefix agentgateway gives each tool's name.
#[derive(Debug, PartialEq)]
struct Message {
    id: Value,
    tool: Option<String>,
}

/// A JSON-RPC id, which is a string or a number: a client's id of any other shape is refused,
/// so a refusal's reply never builds what the client sent.
#[derive(Deserialize)]
#[serde(untagged)]
enum Id {
    Number(serde_json::Number),
    String(String),
}

/// A JSON-RPC message's top-level fields, read without building its params, result, or error.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<'a> {
    jsonrpc: Cow<'a, str>,
    #[serde(default)]
    id: Option<Id>,
    #[serde(default)]
    method: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    params: Option<&'a RawValue>,
    #[serde(default, borrow)]
    result: Option<&'a RawValue>,
    #[serde(default, borrow)]
    error: Option<&'a RawValue>,
}

/// A `tools/call`'s tool name; its arguments are skipped unread.
#[derive(Deserialize)]
struct Call<'a> {
    #[serde(borrow)]
    name: Cow<'a, str>,
}

fn invalid(message: &str) -> Refusal {
    Refusal::new(StatusCode::BAD_REQUEST, "invalid_message", message)
}

/// One JSON-RPC 2.0 message, never a batch: MCP's streamable HTTP has taken none since its
/// 2025-06-18 revision, and a batch would carry several calls past one decision. Only its
/// top-level fields and a call's tool name are read, so a body takes no more memory than itself.
/// A refusal comes with the message's id, if it had one.
fn check(body: &[u8]) -> Result<Message, (Refusal, Value)> {
    if body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'[') {
        let refusal = Refusal::new(
            StatusCode::BAD_REQUEST,
            "batch_not_served",
            "send one JSON-RPC message per request: MCP takes no batches",
        );
        return Err((refusal, Value::Null));
    }
    let message: Envelope = serde_json::from_slice(body).map_err(|_| {
        (
            invalid("send one JSON-RPC message: a JSON object of jsonrpc, id, method, and params, or of a response's fields, each once"),
            Value::Null,
        )
    })?;
    let id = match &message.id {
        Some(Id::Number(n)) => Value::Number(n.clone()),
        Some(Id::String(s)) => Value::String(s.clone()),
        None => Value::Null,
    };
    let refused = |refusal: Refusal| (refusal, id.clone());
    if message.jsonrpc != "2.0" {
        return Err(refused(invalid("a message's jsonrpc is \"2.0\"")));
    }
    let Some(method) = message.method.as_deref() else {
        let answers = message.result.is_some() != message.error.is_some();
        return if answers && message.id.is_some() && message.params.is_none() {
            Ok(Message { id, tool: None })
        } else {
            Err(refused(invalid(
                "a message without a method is a response, with an id and a result or an error",
            )))
        };
    };
    if !METHODS.contains(&method) {
        return Err(refused(Refusal::new(
            StatusCode::BAD_REQUEST,
            "method_not_served",
            format!("the gateway passes {}", METHODS.join(", ")),
        )));
    }
    if message.result.is_some() || message.error.is_some() {
        return Err(refused(invalid("a request has no result or error")));
    }
    let tool = if method == "tools/call" {
        let call: Call = message
            .params
            .and_then(|p| serde_json::from_str(p.get()).ok())
            .ok_or_else(|| refused(invalid("tools/call names its tool in params.name")))?;
        Some(
            call.name
                .split_once('_')
                .map_or(&*call.name, |(tool, _)| tool)
                .to_owned(),
        )
    } else {
        None
    };
    Ok(Message { id, tool })
}

/// A refusal as a JSON-RPC error, with `id` if the message had one.
fn refused(status: StatusCode, refusal: &Refusal, id: &Value) -> Response<super::Body> {
    let code = match refusal.code {
        "method_not_served" => -32601,
        _ if status == StatusCode::OK => -32602,
        _ if refusal.status.is_client_error() => -32600,
        _ => -32603,
    };
    let message = format!("{}: {}", refusal.code, refusal.message);
    let body = json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}});
    full(status, "application/json", body.to_string())
}

impl Gateway {
    /// Passes one request on `/mcp` to agentgateway, for `key`'s session at `label`.
    pub(super) async fn call_tools<B>(
        &self,
        key: KeyHash,
        label: &Label,
        request: Request<B>,
    ) -> Response<super::Body>
    where
        B: http_body::Body<Data = Bytes>,
        B::Error: Into<BoxError>,
    {
        let Some(url) = &self.tools else {
            let refusal = Refusal::new(
                StatusCode::NOT_FOUND,
                "tools_not_enabled",
                "this install serves no tools",
            );
            return refused(refusal.status, &refusal, &Value::Null);
        };
        let method = request.method().clone();
        let resumed = request.headers().contains_key(SESSION);
        let mut upstream = Request::builder().method(method.clone()).uri(url);
        for name in [ACCEPT, SESSION, VERSION] {
            if let Some(value) = request.headers().get(&name) {
                upstream = upstream.header(name, value);
            }
        }
        let tags =
            HeaderValue::from_str(&label.to_string()).unwrap_or(HeaderValue::from_static(""));
        upstream = upstream.header(TAGS_HEADER, tags);
        // Sessions don't record their caller's kind yet.
        upstream = upstream.header(CallerKind::HEADER, CallerKind::Unknown.as_str());
        let (body, id) = if method == Method::POST {
            let received = match self.read(request, MAX_MESSAGE).await {
                Ok(received) => received,
                Err(refusal) => return refused(refusal.status, &refusal, &Value::Null),
            };
            let message = match check(&received.body) {
                Ok(message) => message,
                Err((refusal, id)) => return refused(refusal.status, &refusal, &id),
            };
            if let Some(tool) = &message.tool {
                let decided = Name::new(tool.as_str())
                    .map_err(|_| invalid("a tool's name is letters, digits, and punctuation"))
                    .and_then(|tool| {
                        self.control.check_tool(&key, &tool).map_err(|reply| {
                            let refusal = Refusal::from(reply);
                            if refusal.status == StatusCode::FORBIDDEN {
                                Refusal::new(
                                    StatusCode::FORBIDDEN,
                                    refusal.code,
                                    "this key may not call that tool",
                                )
                            } else {
                                refusal
                            }
                        })
                    });
                if let Err(refusal) = decided {
                    // The message was taken, and its call refused, as a JSON-RPC error.
                    let status = if refusal.status == StatusCode::FORBIDDEN {
                        StatusCode::OK
                    } else {
                        refusal.status
                    };
                    return refused(status, &refusal, &message.id);
                }
            }
            upstream = upstream.header(CONTENT_TYPE, "application/json");
            (received.body, message.id)
        } else {
            (Bytes::new(), Value::Null)
        };
        let Ok(upstream) = upstream.body(Full::new(body).boxed()) else {
            let refusal = invalid("a header of the request isn't valid");
            return refused(refusal.status, &refusal, &id);
        };
        let unreachable = |code, message: &str| {
            tracing::warn!(code, "agentgateway didn't answer");
            let refusal = Refusal::new(StatusCode::BAD_GATEWAY, code, message);
            refused(refusal.status, &refusal, &id)
        };
        let response =
            match tokio::time::timeout(TOOL_ANSWER_TIMEOUT, self.client.request(upstream)).await {
                Ok(Ok(response)) => response,
                Ok(Err(_)) => return unreachable("tools_unreachable", "the tools didn't answer"),
                Err(_) => {
                    return unreachable("tools_timeout", "the tools didn't answer in time");
                }
            };
        let (parts, incoming) = response.into_parts();
        // Without a session, agentgateway has no route: no tool yet. With one, MCP's 404 tells
        // the client its session ended, so it initializes again.
        if parts.status == StatusCode::NOT_FOUND && !resumed {
            let refusal = Refusal::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "no_tools",
                "no tool is served yet; try again shortly",
            );
            return refused(refusal.status, &refusal, &id);
        }
        let mut out = Response::new(Passed::new(incoming, self.idle_timeout).boxed());
        *out.status_mut() = parts.status;
        for name in [CONTENT_TYPE, CACHE_CONTROL, SESSION] {
            if let Some(value) = parts.headers.get(&name) {
                out.headers_mut().insert(name, value.clone());
            }
        }
        out
    }
}

/// An answer passed on as it comes, ended with an error after `idle_timeout` of silence.
struct Passed<B> {
    inner: B,
    timeout: Duration,
    silence: Pin<Box<Sleep>>,
}

impl<B> Passed<B> {
    fn new(inner: B, timeout: Duration) -> Self {
        Self {
            inner,
            timeout,
            silence: Box::pin(tokio::time::sleep(timeout)),
        }
    }
}

impl<B> http_body::Body for Passed<B>
where
    B: http_body::Body<Data = Bytes> + Unpin,
    B::Error: Into<BoxError>,
{
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        match Pin::new(&mut self.inner).poll_frame(cx) {
            Poll::Ready(frame) => {
                let deadline = Instant::now() + self.timeout;
                self.silence.as_mut().reset(deadline);
                Poll::Ready(frame.map(|f| f.map_err(Into::into)))
            }
            Poll::Pending if self.silence.as_mut().poll(cx).is_ready() => {
                Poll::Ready(Some(Err("the tools went silent".into())))
            }
            Poll::Pending => Poll::Pending,
        }
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::sync::{Arc, Mutex};

    use control::crd::{Model, ModelDeployment, Session, SessionSpec, Tool, User, UserSpec};
    use control::{Control, DEFAULT_MAX_SESSION_LIFETIME, Stores};
    use http::header::AUTHORIZATION;
    use http_body_util::Empty;
    use hyper::server::conn::http1;
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;
    use k8s_openapi::api::core::v1::Node;
    use k8s_openapi::api::discovery::v1::EndpointSlice;
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, Time};
    use k8s_openapi::jiff::{SignedDuration, Timestamp};
    use kube::Resource;
    use kube::runtime::reflector;
    use kube::runtime::watcher;

    use super::*;
    use crate::label;

    const KEY: &str = "l8s-finance";

    /// Control with every cache listed; ana, cleared for finance, holding `KEY` at `{finance}`;
    /// tool `runner`, approved for finance, and `search`, which reaches the internet.
    fn control() -> Control {
        let meta = |name: &str| ObjectMeta {
            name: Some(name.to_owned()),
            namespace: Some("lemonade".to_owned()),
            uid: Some(format!("uid-{name}")),
            ..ObjectMeta::default()
        };
        let (users, mut users_writer) = reflector::store();
        let (sessions, mut sessions_writer) = reflector::store();
        let (tools, mut tools_writer) = reflector::store();
        let client =
            kube::Client::try_from(kube::Config::new("http://127.0.0.1:1".parse().unwrap()))
                .unwrap();
        let control = Control::new(
            Stores {
                users,
                sessions,
                models: reflector::store().0,
                deployments: reflector::store().0,
                nodes: reflector::store().0,
                endpoint_slices: reflector::store().0,
                tools,
            },
            kube::Api::namespaced(client, "lemonade"),
            "lemonade",
            DEFAULT_MAX_SESSION_LIFETIME,
        );
        let ana = User {
            metadata: meta("ana"),
            spec: UserSpec {
                clearance: vec!["finance".to_owned()],
            },
        };
        sessions_writer.apply_watcher_event(&watcher::Event::Apply(Session {
            metadata: ObjectMeta {
                creation_timestamp: Some(Time(Timestamp::now())),
                owner_references: ana.owner_ref(&()).map(|owner| vec![owner]),
                ..meta(&String::from(KeyHash::of(KEY)))
            },
            spec: SessionSpec {
                label: vec!["finance".to_owned()],
                expires_at: Time(Timestamp::now() + SignedDuration::from_hours(1)),
            },
        }));
        users_writer.apply_watcher_event(&watcher::Event::Apply(ana));
        for (name, internet) in [("runner", false), ("search", true)] {
            let tool: Tool = serde_json::from_value(json!({
                "metadata": meta(name),
                "spec": {
                    "server": {"service": {"name": name}, "port": 8080},
                    "capabilities": {"internet": internet, "credential": false, "sideEffects": false},
                    "approvedFor": ["finance"],
                    "isolation": "perCall",
                },
            }))
            .unwrap();
            tools_writer.apply_watcher_event(&watcher::Event::Apply(tool));
        }
        control.observe::<User>(&Ok(watcher::Event::InitDone));
        control.observe::<Session>(&Ok(watcher::Event::InitDone));
        control.observe::<Model>(&Ok(watcher::Event::InitDone));
        control.observe::<ModelDeployment>(&Ok(watcher::Event::InitDone));
        control.observe::<Node>(&Ok(watcher::Event::InitDone));
        control.observe::<EndpointSlice>(&Ok(watcher::Event::InitDone));
        control.observe::<Tool>(&Ok(watcher::Event::InitDone));
        control
    }

    /// What agentgateway received: each request's method, headers, and body.
    type Received = Arc<Mutex<Vec<(Method, http::HeaderMap, Bytes)>>>;

    /// A gateway serving tools through a server that records each request and answers `status`
    /// with a session.
    async fn gateway(status: StatusCode) -> (Arc<Gateway>, Received) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let received = Received::default();
        tokio::spawn({
            let received = received.clone();
            async move {
                loop {
                    let (socket, _) = listener.accept().await.unwrap();
                    let received = received.clone();
                    let service = service_fn(move |request: Request<hyper::body::Incoming>| {
                        let received = received.clone();
                        async move {
                            let (parts, body) = request.into_parts();
                            let body = body.collect().await.unwrap().to_bytes();
                            received
                                .lock()
                                .unwrap()
                                .push((parts.method, parts.headers, body));
                            let mut answer = Response::new(Full::new(Bytes::from_static(
                                br#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
                            )));
                            *answer.status_mut() = status;
                            answer
                                .headers_mut()
                                .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
                            answer
                                .headers_mut()
                                .insert(SESSION, HeaderValue::from_static("session-1"));
                            Ok::<_, Infallible>(answer)
                        }
                    });
                    tokio::spawn(
                        http1::Builder::new().serve_connection(TokioIo::new(socket), service),
                    );
                }
            }
        });
        let gateway = Gateway::new(
            control(),
            "lemonade-key".to_owned(),
            Box::new(|_| String::new()),
            1 << 30,
            Duration::from_secs(60),
            4,
        )
        .with_tools(url);
        (Arc::new(gateway), received)
    }

    fn post(body: &'static str) -> Request<Full<Bytes>> {
        Request::post("/mcp")
            .header(AUTHORIZATION, format!("Bearer {KEY}"))
            .header(ACCEPT, "application/json, text/event-stream")
            .header(SESSION, "session-1")
            .header(TAGS_HEADER, "")
            .header(CallerKind::HEADER, "person")
            .header(
                label::HEADER,
                r#"{"version":1,"confidentiality":[],"integrity":"untrusted"}"#,
            )
            .body(Full::new(Bytes::from_static(body.as_bytes())))
            .unwrap()
    }

    async fn answer(response: Response<super::super::Body>) -> (StatusCode, Value) {
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap())
    }

    #[test]
    fn one_message_of_the_methods_tools_need_passes_and_a_call_names_its_tool() {
        let passes = [
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
                None,
            ),
            (
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                None,
            ),
            (r#"{"jsonrpc":"2.0","id":"a","result":{}}"#, None),
            (
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"runner_run","arguments":{}}}"#,
                Some("runner"),
            ),
            (
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"bare"}}"#,
                Some("bare"),
            ),
        ];
        for (body, tool) in passes {
            assert_eq!(
                check(body.as_bytes()).map(|m| m.tool),
                Ok(tool.map(str::to_owned)),
                "{body}"
            );
        }
        let refused = [
            (
                r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#,
                "batch_not_served",
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"resources/read"}"#,
                "method_not_served",
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"sampling/createMessage"}"#,
                "method_not_served",
            ),
            (r#"{"id":1,"method":"ping"}"#, "invalid_message"),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{}}"#,
                "invalid_message",
            ),
            (r#"{"jsonrpc":"2.0","result":{}}"#, "invalid_message"),
            ("not json", "invalid_message"),
            (
                r#"{"jsonrpc":"2.0","id":[1],"method":"ping"}"#,
                "invalid_message",
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"ping","extra":true}"#,
                "invalid_message",
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"ping","method":"tools/call"}"#,
                "invalid_message",
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"ping","result":{}}"#,
                "invalid_message",
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":7}}"#,
                "invalid_message",
            ),
        ];
        for (body, code) in refused {
            assert_eq!(check(body.as_bytes()).unwrap_err().0.code, code, "{body}");
        }
        let unserved = br#"{"jsonrpc":"2.0","id":"r1","method":"prompts/list"}"#;
        assert_eq!(check(unserved).unwrap_err().1, json!("r1"));
        let zeros = format!("[{}0]", "0,".repeat(100_000));
        let call = format!(
            r#"{{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{{"arguments":{{"code":{zeros}}},"name":"runner_run"}}}}"#
        );
        assert_eq!(
            check(call.as_bytes()).map(|m| m.tool),
            Ok(Some("runner".to_owned()))
        );
    }

    #[tokio::test]
    async fn a_call_goes_on_with_the_sessions_tags_and_none_of_the_clients_label_headers() {
        let (gateway, received) = gateway(StatusCode::OK).await;
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"runner_run","arguments":{"code":"print(1)"}}}"#;

        let response = gateway.clone().handle(post(body)).await.unwrap();
        assert_eq!(response.headers()[SESSION], "session-1");
        let label: Value =
            serde_json::from_str(response.headers()[label::HEADER].to_str().unwrap()).unwrap();
        assert_eq!(label["confidentiality"], json!(["finance"]));
        assert_eq!(answer(response).await.0, StatusCode::OK);
        let received = received.lock().unwrap();
        let [(method, headers, sent)] = received.as_slice() else {
            panic!("{received:?}");
        };
        assert_eq!(*method, Method::POST);
        assert_eq!(sent, body.as_bytes());
        assert_eq!(
            headers.get_all(TAGS_HEADER).iter().collect::<Vec<_>>(),
            ["finance"]
        );
        assert_eq!(headers[SESSION], "session-1");
        assert_eq!(
            headers
                .get_all(CallerKind::HEADER)
                .iter()
                .collect::<Vec<_>>(),
            ["unknown"]
        );
        for absent in [AUTHORIZATION.as_str(), label::HEADER] {
            assert!(headers.get(absent).is_none(), "{absent}");
        }
    }

    #[tokio::test]
    async fn a_call_of_a_tool_the_session_may_not_use_is_answered_with_an_error_and_never_sent() {
        let (gateway, received) = gateway(StatusCode::OK).await;
        for (body, code) in [
            (
                r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"search_web"}}"#,
                "internet_tool_public_only",
            ),
            (
                r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"absent_tool"}}"#,
                "unknown_tool",
            ),
        ] {
            let (status, error) = answer(gateway.clone().handle(post(body)).await.unwrap()).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(error["id"], 7);
            assert_eq!(error["error"]["code"], -32602);
            let message = error["error"]["message"].as_str().unwrap();
            assert!(message.starts_with(code), "{message}");
        }
        assert!(received.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn get_is_refused_delete_goes_on_and_no_route_yet_is_no_tool() {
        let (gateway, received) = gateway(StatusCode::NOT_FOUND).await;
        let request = |method: Method, session: bool| {
            let mut request = Request::builder()
                .method(method)
                .uri("/mcp")
                .header(AUTHORIZATION, format!("Bearer {KEY}"));
            if session {
                request = request.header(SESSION, "session-1");
            }
            request.body(Empty::<Bytes>::new()).unwrap()
        };

        let get = gateway
            .clone()
            .handle(request(Method::GET, true))
            .await
            .unwrap();
        assert_eq!(get.status(), StatusCode::METHOD_NOT_ALLOWED);
        let ended = gateway
            .clone()
            .handle(request(Method::DELETE, true))
            .await
            .unwrap();
        assert_eq!(
            ended.status(),
            StatusCode::NOT_FOUND,
            "a session's end goes on as it came"
        );
        let unrouted = gateway
            .clone()
            .handle(post(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#))
            .await
            .unwrap();
        // The test's post carries a session, which a first request doesn't.
        assert_eq!(unrouted.status(), StatusCode::NOT_FOUND);
        let mut first = post(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
        first.headers_mut().remove(SESSION);
        let (status, error) = answer(gateway.clone().handle(first).await.unwrap()).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .starts_with("no_tools")
        );
        let methods: Vec<Method> = received
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.0.clone())
            .collect();
        assert_eq!(methods, [Method::DELETE, Method::POST, Method::POST]);
    }

    #[tokio::test]
    async fn without_tools_the_route_says_so() {
        let gateway = Arc::new(Gateway::new(
            control(),
            "lemonade-key".to_owned(),
            Box::new(|_| String::new()),
            1 << 30,
            Duration::from_secs(60),
            4,
        ));
        let (status, error) = answer(
            gateway
                .handle(post(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .starts_with("tools_not_enabled")
        );
    }
}

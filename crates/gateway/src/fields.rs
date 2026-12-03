//! What the gateway lets through in a request body, and what it sets itself (R10): no fields that
//! steer Lemonade's engines or their prompt cache, and on the Responses API nothing that reaches a
//! stored conversation.
//!
//! A body is never built into a tree: its top-level fields stay the raw JSON they came in, and
//! the Responses API's input items are checked one at a time, so a body takes about its own size
//! in memory however it's shaped.

use std::fmt;

use http::StatusCode;
use serde::Deserialize;
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use serde_json::error::Category;
use serde_json::value::RawValue;

use crate::refusal::Refusal;

/// The routes that carry a prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    ChatCompletions,
    Responses,
    Messages,
}

impl Route {
    pub fn as_str(self) -> &'static str {
        match self {
            Route::ChatCompletions => "chat_completions",
            Route::Responses => "responses",
            Route::Messages => "messages",
        }
    }
}

/// Fields the operator owns: a request naming one is refused, so a client can't steer the engine's
/// slots, prompt cache, context, or launch arguments.
const OPERATOR_FIELDS: [&str; 6] = [
    "id_slot",
    "cache_prompt",
    "n_cache_reuse",
    "ctx_size",
    "n_ctx",
    "lora",
];

/// Responses API fields that reach a stored response or conversation.
const STATEFUL_FIELDS: [&str; 2] = ["previous_response_id", "conversation"];

/// Responses API input items that carry their content inline. An item without a type is a
/// message only if it has a role; otherwise, like `item_reference`, it names a stored item.
const INPUT_ITEM_TYPES: [&str; 4] = [
    "message",
    "function_call",
    "function_call_output",
    "reasoning",
];

/// Top-level fields a body may have: no client sends more, and each is held while it waits.
const MAX_FIELDS: usize = 128;

/// A checked body: its top-level fields as they came in, the model it names, and whether it
/// offers tools, as agents' requests do.
pub struct Checked<'a> {
    route: Route,
    fields: Vec<(String, &'a RawValue)>,
    pub model: String,
    pub tools: bool,
}

/// The tokens an answer reports, or a streamed event: each count is the total so far, as a
/// stream's later events repeat it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub prompt: Option<u64>,
    pub completion: Option<u64>,
}

impl Usage {
    pub fn update(&mut self, later: Usage) {
        self.prompt = later.prompt.or(self.prompt);
        self.completion = later.completion.or(self.completion);
    }
}

/// A `usage` object, in the names of chat completions, or of the Responses and Messages APIs.
#[derive(Deserialize)]
struct Counts {
    #[serde(rename = "prompt_tokens")]
    prompt: Option<u64>,
    #[serde(rename = "completion_tokens")]
    completion: Option<u64>,
    #[serde(rename = "input_tokens")]
    input: Option<u64>,
    #[serde(rename = "output_tokens")]
    output: Option<u64>,
}

/// What a streamed event says of the output it carries, in the shapes of chat completions, the
/// Responses API, and the Messages API; every other field is skipped unread.
#[derive(Deserialize)]
struct Generated {
    #[serde(rename = "type")]
    kind: Option<String>,
    choices: Option<Vec<Choice>>,
    item: Option<Item>,
    content_block: Option<Item>,
    delta: Option<Piece>,
}

/// A Responses API delta's text, or a Messages API content block delta's text, thinking, or
/// tool input.
#[derive(Deserialize)]
#[serde(untagged)]
enum Piece {
    Text(String),
    Block {
        text: Option<String>,
        thinking: Option<String>,
        partial_json: Option<String>,
    },
}

impl Piece {
    fn is_empty(&self) -> bool {
        match self {
            Piece::Text(text) => text.is_empty(),
            Piece::Block {
                text,
                thinking,
                partial_json,
            } => [text, thinking, partial_json]
                .into_iter()
                .flatten()
                .all(String::is_empty),
        }
    }
}

#[derive(Deserialize)]
struct Choice {
    delta: Option<Delta>,
}

#[derive(Deserialize)]
struct Delta {
    content: Option<String>,
    reasoning_content: Option<String>,
    tool_calls: Option<Vec<IgnoredAny>>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: Option<String>,
}

/// An object's top-level fields, or why they were refused.
struct TopLevel<'a>(Result<Vec<(String, &'a RawValue)>, Refusal>);

impl<'de> Deserialize<'de> for TopLevel<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = TopLevel<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields: Vec<(String, &'de RawValue)> = Vec::new();
                let mut refused = None;
                while let Some(key) = map.next_key::<String>()? {
                    if refused.is_some() {
                        map.next_value::<IgnoredAny>()?;
                    } else if fields.len() == MAX_FIELDS {
                        refused = Some(Refusal::new(
                            StatusCode::BAD_REQUEST,
                            "too_many_fields",
                            format!("a body has at most {MAX_FIELDS} fields"),
                        ));
                        map.next_value::<IgnoredAny>()?;
                    } else if fields.iter().any(|(k, _)| *k == key) {
                        refused = Some(Refusal::new(
                            StatusCode::BAD_REQUEST,
                            "duplicate_field",
                            format!("{key} appears twice"),
                        ));
                        map.next_value::<IgnoredAny>()?;
                    } else {
                        fields.push((key, map.next_value()?));
                    }
                }
                Ok(TopLevel(refused.map_or(Ok(fields), Err)))
            }
        }
        deserializer.deserialize_map(Fields)
    }
}

fn top_level(body: &[u8]) -> Result<Vec<(String, &RawValue)>, Refusal> {
    match serde_json::from_slice::<TopLevel>(body) {
        Ok(TopLevel(fields)) => fields,
        Err(error) if error.classify() == Category::Data => Err(Refusal::new(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "the body is not a JSON object",
        )),
        Err(_) => Err(Refusal::new(
            StatusCode::BAD_REQUEST,
            "invalid_json",
            "the body is not valid JSON",
        )),
    }
}

/// What a Responses API input item says about itself.
#[derive(Deserialize)]
struct InputItem {
    #[serde(rename = "type")]
    kind: Option<String>,
    role: Option<IgnoredAny>,
}

/// The first input item that names stored state or a type that isn't served, if any; items are
/// read one at a time and dropped.
struct InputItems(Option<Refusal>);

impl<'de> Deserialize<'de> for InputItems {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Items;
        impl<'de> Visitor<'de> for Items {
            type Value = InputItems;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a list of input items")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Self::Value, A::Error> {
                let mut refused = None;
                while let Some(item) = items.next_element::<InputItem>()? {
                    let problem = match (item.kind.as_deref(), item.role.is_some()) {
                        (Some(kind), _) if INPUT_ITEM_TYPES.contains(&kind) => None,
                        (None, true) => None,
                        (Some("item_reference") | None, _) => Some(Refusal::new(
                            StatusCode::BAD_REQUEST,
                            "stored_state",
                            "an input item without its content names a stored item, which this server doesn't keep",
                        )),
                        (Some(kind), _) => Some(Refusal::new(
                            StatusCode::BAD_REQUEST,
                            "unsupported_input",
                            format!("input items of type {kind} aren't served"),
                        )),
                    };
                    refused = refused.or(problem);
                }
                Ok(InputItems(refused))
            }
        }
        deserializer.deserialize_seq(Items)
    }
}

/// What a Messages API message says about itself.
#[derive(Deserialize)]
struct Message {
    role: Option<String>,
}

/// Whether any Messages API message has the system role; messages are read one at a time and
/// dropped, and an entry that isn't a message is left for Lemonade to drop.
struct SystemRole(bool);

impl<'de> Deserialize<'de> for SystemRole {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Messages;
        impl<'de> Visitor<'de> for Messages {
            type Value = SystemRole;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a list of messages")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Self::Value, A::Error> {
                let mut system = false;
                while let Some(item) = items.next_element::<&'de RawValue>()? {
                    system |= serde_json::from_str::<Message>(item.get())
                        .is_ok_and(|message| message.role.as_deref() == Some("system"));
                }
                Ok(SystemRole(system))
            }
        }
        deserializer.deserialize_seq(Messages)
    }
}

/// Checks `body` for `route`, and keeps its fields for `Checked::body_for`.
pub fn check(route: Route, body: &[u8]) -> Result<Checked<'_>, Refusal> {
    let fields = top_level(body)?;
    let raw = |name: &str| fields.iter().find(|(k, _)| k == name).map(|(_, v)| v.get());
    let model = raw("model")
        .and_then(|value| serde_json::from_str::<String>(value).ok())
        .filter(|model| !model.is_empty())
        .ok_or_else(|| {
            Refusal::new(
                StatusCode::BAD_REQUEST,
                "missing_model",
                "the body names no model",
            )
        })?;
    if let Some((field, _)) = fields
        .iter()
        .find(|(k, _)| OPERATOR_FIELDS.contains(&k.as_str()) || k.ends_with("_args"))
    {
        return Err(Refusal::new(
            StatusCode::BAD_REQUEST,
            "operator_field",
            format!("{field} is set by the operator, not in a request"),
        ));
    }
    if route == Route::Responses {
        if let Some(field) = STATEFUL_FIELDS.iter().find(|f| raw(f).is_some()) {
            return Err(Refusal::new(
                StatusCode::BAD_REQUEST,
                "stored_state",
                format!("{field} reaches a stored response, which this server doesn't keep"),
            ));
        }
        if let Some(input) = raw("input").filter(|v| v.starts_with('[')) {
            match serde_json::from_str::<InputItems>(input) {
                Ok(InputItems(None)) => {}
                Ok(InputItems(Some(refusal))) => return Err(refusal),
                Err(_) => {
                    return Err(Refusal::new(
                        StatusCode::BAD_REQUEST,
                        "invalid_body",
                        "each input item is a JSON object",
                    ));
                }
            }
        }
    }
    // Lemonade drops such a message; refused in these words, Claude Code sends it again without.
    let system = raw("messages")
        .filter(|v| route == Route::Messages && v.starts_with('['))
        .and_then(|messages| serde_json::from_str::<SystemRole>(messages).ok());
    if let Some(SystemRole(true)) = system {
        return Err(Refusal::new(
            StatusCode::BAD_REQUEST,
            "system_role",
            r#"Unexpected role "system": each input message role must be "user" or "assistant"; put system text in the top-level system field"#,
        ));
    }
    // Read from the array's text, already valid JSON, so a long one isn't built.
    let tools = raw("tools")
        .and_then(|tools| tools.strip_prefix('['))
        .is_some_and(|items| !items.trim_start().starts_with(']'));
    Ok(Checked {
        route,
        fields,
        model,
        tools,
    })
}

/// An object of `fields` as they came in, but with the value `set` gives each field it names, in
/// place, and the rest of `set` after them.
fn object(fields: &[(String, &RawValue)], set: &[(&str, String)]) -> String {
    let size = fields
        .iter()
        .map(|(k, v)| k.len() + v.get().len() + 4)
        .sum::<usize>();
    let mut out = String::with_capacity(size + 128);
    out.push('{');
    for (key, value) in fields {
        out.push_str(&Value::String(key.clone()).to_string());
        out.push(':');
        out.push_str(
            set.iter()
                .find(|(name, _)| name == key)
                .map_or(value.get(), |(_, raw)| raw),
        );
        out.push(',');
    }
    for (key, raw) in set
        .iter()
        .filter(|(name, _)| !fields.iter().any(|(k, _)| k == name))
    {
        out.push_str(&Value::String((*key).to_owned()).to_string());
        out.push(':');
        out.push_str(raw);
        out.push(',');
    }
    if out.ends_with(',') {
        out.pop();
    }
    out.push('}');
    out
}

impl Checked<'_> {
    /// The body to send the engine: `model` set to the engine's name in Lemonade, and on the
    /// Responses API nothing stored.
    pub fn body_for(&self, engine_model: &str) -> String {
        let mut set = vec![("model", Value::String(engine_model.to_owned()).to_string())];
        if self.route == Route::Responses {
            set.push(("store", "false".to_owned()));
        }
        object(&self.fields, &set)
    }
}

/// An answer, or one streamed event's data, with each `model` it names set to `model`: its own,
/// and that of the `message` or `response` it carries, as Messages and Responses streams start.
/// `None` if it's not an object or names no model, so it goes on as it came.
pub fn with_model(answer: &[u8], model: &str) -> Option<String> {
    let fields = top_level(answer).ok()?;
    let name = Value::String(model.to_owned()).to_string();
    let set: Vec<(&str, String)> = fields
        .iter()
        .filter_map(|(key, value)| match key.as_str() {
            "model" => Some(("model", name.clone())),
            "message" | "response" => {
                let carried = top_level(value.get().as_bytes()).ok()?;
                carried
                    .iter()
                    .any(|(k, _)| k == "model")
                    .then(|| (key.as_str(), object(&carried, &[("model", name.clone())])))
            }
            _ => None,
        })
        .collect();
    (!set.is_empty()).then(|| object(&fields, &set))
}

/// Whether a streamed event's data carries generated output, not a role, a lifecycle event, or a
/// ping: a chat completion chunk with content, reasoning, or tool calls; a Responses API text,
/// reasoning, or function call's arguments delta, or a function call added; or a Messages API
/// content block delta, each with some text, or a tool use's block started, which names the tool.
pub fn carries_output(event: &[u8]) -> bool {
    let Ok(event) = serde_json::from_slice::<Generated>(event) else {
        return false;
    };
    let chunk = event
        .choices
        .iter()
        .flatten()
        .filter_map(|choice| choice.delta.as_ref())
        .any(|delta| {
            delta.content.as_ref().is_some_and(|text| !text.is_empty())
                || delta
                    .reasoning_content
                    .as_ref()
                    .is_some_and(|text| !text.is_empty())
                || delta
                    .tool_calls
                    .as_ref()
                    .is_some_and(|calls| !calls.is_empty())
        });
    let item = event.item.and_then(|item| item.kind);
    let block = event.content_block.and_then(|block| block.kind);
    chunk
        || match event.kind.as_deref() {
            Some(
                "response.output_text.delta"
                | "response.reasoning_text.delta"
                | "response.function_call_arguments.delta"
                | "content_block_delta",
            ) => event.delta.is_some_and(|delta| !delta.is_empty()),
            Some("response.output_item.added") => item.as_deref() == Some("function_call"),
            Some("content_block_start") => block.as_deref() == Some("tool_use"),
            _ => false,
        }
}

/// The usage an answer, or one streamed event's data, reports: its own, or that of the `message`
/// or `response` it carries, as Messages and Responses streams do.
pub fn usage(answer: &[u8]) -> Option<Usage> {
    if !answer.windows(7).any(|w| w == b"\"usage\"") {
        return None;
    }
    let fields = top_level(answer).ok()?;
    let usage = |fields: &[(String, &RawValue)]| {
        let (_, value) = fields.iter().find(|(key, _)| key == "usage")?;
        let counts: Counts = serde_json::from_str(value.get()).ok()?;
        Some(Usage {
            prompt: counts.prompt.or(counts.input),
            completion: counts.completion.or(counts.output),
        })
    };
    usage(&fields).or_else(|| {
        fields
            .iter()
            .filter(|(key, _)| key == "message" || key == "response")
            .find_map(|(_, value)| usage(&top_level(value.get().as_bytes()).ok()?))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sent(route: Route, body: &Value) -> Value {
        let bytes = body.to_string();
        let checked = check(route, bytes.as_bytes()).unwrap();
        serde_json::from_str(&checked.body_for("user.engine")).unwrap()
    }

    fn refused(route: Route, body: &str) -> &'static str {
        match check(route, body.as_bytes()) {
            Ok(_) => "",
            Err(refusal) => refusal.code,
        }
    }

    #[test]
    fn chat_goes_to_the_engine_as_it_came_but_for_the_model() {
        let body = json!({"model": "Qwen3-0.6B", "messages": [], "temperature": 0});
        assert_eq!(
            check(Route::ChatCompletions, body.to_string().as_bytes())
                .unwrap()
                .model,
            "Qwen3-0.6B"
        );
        assert_eq!(
            sent(Route::ChatCompletions, &body),
            json!({"model": "user.engine", "messages": [], "temperature": 0})
        );
    }

    #[test]
    fn responses_are_never_stored() {
        let sent = sent(
            Route::Responses,
            &json!({"model": "m", "input": "hi", "store": true}),
        );
        assert_eq!(
            sent,
            json!({"model": "user.engine", "input": "hi", "store": false})
        );
    }

    #[test]
    fn operator_fields_are_refused_on_every_route() {
        for route in [Route::ChatCompletions, Route::Responses, Route::Messages] {
            for field in [
                "id_slot",
                "cache_prompt",
                "n_cache_reuse",
                "ctx_size",
                "n_ctx",
                "lora",
                "llamacpp_args",
            ] {
                let body = format!(r#"{{"model": "m", "input": "hi", "{field}": 1}}"#);
                assert_eq!(refused(route, &body), "operator_field", "{field}");
            }
        }
    }

    #[test]
    fn messages_go_to_the_engine_as_they_came_but_for_the_model() {
        let body = json!({
            "model": "Qwen3-0.6B",
            "max_tokens": 64,
            "thinking": {"type": "enabled", "budget_tokens": 1024},
            "metadata": {"user_id": "ana"},
            "container": "container_1",
            "system": [{"type": "text", "text": "Be brief.", "cache_control": {"type": "ephemeral"}}],
            "messages": [{"role": "user", "content": [{"type": "document", "source": {"type": "text", "data": "42"}}]}]
        });
        let mut expected = body.clone();
        expected["model"] = json!("user.engine");
        assert_eq!(sent(Route::Messages, &body), expected);
    }

    #[test]
    fn a_message_with_the_system_role_is_refused_in_the_words_claude_code_retries_on() {
        let body = r#"{"model": "m", "messages": [
            "not a message",
            {"role": "user", "content": "hi"},
            {"role": "system", "content": "Be brief."}
        ]}"#;
        let refusal = check(Route::Messages, body.as_bytes()).err().unwrap();
        assert_eq!(refusal.code, "system_role");
        assert!(
            refusal.message.contains("Unexpected role"),
            "{}",
            refusal.message
        );
        assert!(
            refusal.message.contains("input message role"),
            "{}",
            refusal.message
        );
        let chat = r#"{"model": "m", "messages": [{"role": "system", "content": "Be brief."}]}"#;
        assert_eq!(refused(Route::ChatCompletions, chat), "");
        let top = r#"{"model": "m", "system": "Be brief.", "messages": ["hi", 1]}"#;
        assert_eq!(refused(Route::Messages, top), "");
    }

    #[test]
    fn stored_state_is_refused_on_the_responses_api() {
        for body in [
            r#"{"model": "m", "previous_response_id": "resp_1"}"#,
            r#"{"model": "m", "conversation": "conv_1"}"#,
            r#"{"model": "m", "input": [{"type": "item_reference", "id": "msg_1"}]}"#,
            r#"{"model": "m", "input": [{"id": "msg_1"}]}"#,
        ] {
            assert_eq!(refused(Route::Responses, body), "stored_state", "{body}");
        }
    }

    #[test]
    fn input_items_with_their_content_are_served_and_other_types_refused() {
        let body = r#"{"model": "m", "input": [
            {"role": "user", "content": "hi"},
            {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "hi"}]},
            {"type": "function_call_output", "call_id": "c", "output": "42"}
        ]}"#;
        assert_eq!(refused(Route::Responses, body), "");
        let body = r#"{"model": "m", "input": [{"type": "image_generation_call", "id": "x"}]}"#;
        assert_eq!(refused(Route::Responses, body), "unsupported_input");
    }

    #[test]
    fn a_body_without_a_model_or_not_an_object_or_not_json_is_refused() {
        assert_eq!(
            refused(Route::ChatCompletions, r#"{"messages": []}"#),
            "missing_model"
        );
        assert_eq!(refused(Route::ChatCompletions, "[1]"), "invalid_body");
        assert_eq!(refused(Route::ChatCompletions, "{"), "invalid_json");
    }

    #[test]
    fn a_field_given_twice_or_too_many_fields_are_refused() {
        assert_eq!(
            refused(
                Route::ChatCompletions,
                r#"{"model": "m", "temperature": 0, "temperature": 1}"#
            ),
            "duplicate_field"
        );
        let many = (0..=MAX_FIELDS)
            .map(|i| format!(r#","f{i}":0"#))
            .collect::<Vec<_>>()
            .concat();
        let body = format!(r#"{{"model": "m"{many}}}"#);
        assert_eq!(refused(Route::ChatCompletions, &body), "too_many_fields");
    }

    #[test]
    fn a_body_of_many_small_values_or_deep_nesting_takes_no_more_than_its_size() {
        let numbers = format!(
            r#"{{"model": "m", "messages": [{}0]}}"#,
            "0,".repeat(4 << 20)
        );
        let checked = check(Route::ChatCompletions, numbers.as_bytes()).unwrap();
        assert_eq!(checked.fields.len(), 2);
        assert!(checked.body_for("user.engine").len() < numbers.len() + 64);
        let items = format!(
            r#"{{"model": "m", "input": [{}{{"role": "user"}}]}}"#,
            r#"{"role": "user"},"#.repeat(1 << 18)
        );
        assert_eq!(refused(Route::Responses, &items), "");
        let deep = format!(
            r#"{{"model": "m", "messages": {}{}}}"#,
            "[".repeat(10_000),
            "]".repeat(10_000)
        );
        let checked = check(Route::ChatCompletions, deep.as_bytes()).unwrap();
        assert_eq!(checked.fields.len(), 2);
        assert!(checked.body_for("user.engine").len() < deep.len() + 64);
    }

    #[test]
    fn an_answer_gives_back_the_model_as_the_client_named_it() {
        let answer = br#"{"model": "user.engine", "choices": [{"message": {"content": "42"}}]}"#;
        let given: Value =
            serde_json::from_str(&with_model(answer, "Qwen3-0.6B").unwrap()).unwrap();
        assert_eq!(
            given,
            json!({"model": "Qwen3-0.6B", "choices": [{"message": {"content": "42"}}]})
        );
        assert!(with_model(b"data: not json", "m").is_none());
    }

    #[test]
    fn each_streamed_event_names_only_the_model_the_client_asked_for_and_is_otherwise_as_it_came() {
        for (event, given) in [
            (
                r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"/var/lib/lemonade/.cache/huggingface/hub/models--unsloth--Qwen3-0.6B-GGUF/snapshots/1/Qwen3-0.6B-Q4_0.gguf","system_fingerprint":"b1-abc","choices":[{"index":0,"delta":{"content":"4"}}]}"#,
                r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"Qwen3-0.6B","system_fingerprint":"b1-abc","choices":[{"index":0,"delta":{"content":"4"}}]}"#,
            ),
            (
                r#"{"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":"user.engine-finance","content":[],"usage":{"input_tokens":0}}}"#,
                r#"{"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":"Qwen3-0.6B","content":[],"usage":{"input_tokens":0}}}"#,
            ),
            (
                r#"{"type":"response.completed","sequence_number":9,"response":{"id":"resp_1","object":"response","model":"user.engine-finance","output":[{"type":"message","content":[{"type":"output_text","text":"\"model\": 42"}]}]}}"#,
                r#"{"type":"response.completed","sequence_number":9,"response":{"id":"resp_1","object":"response","model":"Qwen3-0.6B","output":[{"type":"message","content":[{"type":"output_text","text":"\"model\": 42"}]}]}}"#,
            ),
        ] {
            assert_eq!(with_model(event.as_bytes(), "Qwen3-0.6B").unwrap(), given);
        }
        for event in [
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"model"}}"#,
            r#"{"type":"message_delta","message":"user.engine"}"#,
            "[DONE]",
        ] {
            assert!(
                with_model(event.as_bytes(), "Qwen3-0.6B").is_none(),
                "{event}"
            );
        }
    }

    #[test]
    fn a_body_offers_tools_only_with_at_least_one() {
        for (body, tools) in [
            (
                r#"{"model": "m", "messages": [], "tools": [{"name": "ls"}]}"#,
                true,
            ),
            (r#"{"model": "m", "messages": [], "tools": [ ]}"#, false),
            (
                "{\"model\": \"m\", \"messages\": [], \"tools\": [\n\t\r ]}",
                false,
            ),
            (r#"{"model": "m", "messages": [], "tools": null}"#, false),
            (r#"{"model": "m", "messages": [], "tools": {}}"#, false),
            (r#"{"model": "m", "messages": []}"#, false),
        ] {
            assert_eq!(
                check(Route::Messages, body.as_bytes()).unwrap().tools,
                tools,
                "{body}"
            );
        }
        // Nearly the largest body the gateway reads, 16 MiB: 8 million elements, which a list of
        // their raw values would hold in 128 MiB.
        let zeros = vec!["0"; ((16 << 20) - 64) / 2].join(",");
        let body = format!(r#"{{"model": "m", "messages": [], "tools": [{zeros}]}}"#);
        assert!(check(Route::Messages, body.as_bytes()).unwrap().tools);
    }

    #[test]
    fn usage_is_read_in_each_apis_names_and_nothing_else_of_the_answer() {
        let counts = |prompt, completion| Some(Usage { prompt, completion });
        for (answer, usage) in [
            (
                r#"{"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":7,"total_tokens":19}}"#,
                counts(Some(12), Some(7)),
            ),
            (
                r#"{"type":"response.completed","response":{"output":[],"usage":{"input_tokens":12,"output_tokens":7}}}"#,
                counts(Some(12), Some(7)),
            ),
            (
                r#"{"type":"message_start","message":{"content":[],"usage":{"input_tokens":12,"output_tokens":1}}}"#,
                counts(Some(12), Some(1)),
            ),
            (
                r#"{"type":"message_delta","delta":{},"usage":{"output_tokens":7}}"#,
                counts(None, Some(7)),
            ),
            (r#"{"choices":[{"delta":{"content":"\"usage\""}}]}"#, None),
            (r#"{"choices":[]}"#, None),
            ("[DONE]", None),
        ] {
            assert_eq!(super::usage(answer.as_bytes()), usage, "{answer}");
        }
        let mut stream = Usage::default();
        stream.update(counts(Some(12), Some(1)).unwrap());
        stream.update(counts(None, Some(7)).unwrap());
        assert_eq!(Some(stream), counts(Some(12), Some(7)));
    }

    #[test]
    fn only_an_event_with_generated_output_carries_it() {
        for (event, output) in [
            (
                r#"{"choices":[{"index":0,"delta":{"content":"The"}}]}"#,
                true,
            ),
            (
                r#"{"choices":[{"index":0,"delta":{"reasoning_content":"Hm"}}]}"#,
                true,
            ),
            (
                r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"name":"ls"}}]}}]}"#,
                true,
            ),
            (
                r#"{"type":"response.output_text.delta","delta":"The"}"#,
                true,
            ),
            (
                r#"{"type":"response.function_call_arguments.delta","delta":"{"}"#,
                true,
            ),
            (
                r#"{"type":"response.output_item.added","item":{"type":"function_call","name":"ls"}}"#,
                true,
            ),
            (
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{"}}"#,
                true,
            ),
            (
                r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_1","name":"ls","input":{}}}"#,
                true,
            ),
            (
                r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":null}}]}"#,
                false,
            ),
            (r#"{"choices":[{"index":0,"delta":{"content":""}}]}"#, false),
            (r#"{"type":"response.output_text.delta","delta":""}"#, false),
            (
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":""}}"#,
                false,
            ),
            (r#"{"choices":[],"usage":{"prompt_tokens":5}}"#, false),
            (
                r#"{"type":"response.created","response":{"output":[]}}"#,
                false,
            ),
            (
                r#"{"type":"response.output_item.added","item":{"type":"message","content":[]}}"#,
                false,
            ),
            (
                r#"{"type":"message_start","message":{"content":[]}}"#,
                false,
            ),
            (
                r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
                false,
            ),
            (r#"{"type":"ping"}"#, false),
            ("[DONE]", false),
        ] {
            assert_eq!(carries_output(event.as_bytes()), output, "{event}");
        }
    }
}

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

/// A checked body: its top-level fields as they came in, and the model it names.
pub struct Checked<'a> {
    route: Route,
    fields: Vec<(String, &'a RawValue)>,
    pub model: String,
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
    Ok(Checked {
        route,
        fields,
        model,
    })
}

/// An object of `fields` as they came in, without `replaced`, then `extra`.
fn object(fields: &[(String, &RawValue)], replaced: &[&str], extra: &[(&str, Value)]) -> Vec<u8> {
    let size = fields
        .iter()
        .map(|(k, v)| k.len() + v.get().len() + 4)
        .sum::<usize>();
    let mut out = Vec::with_capacity(size + 128);
    out.push(b'{');
    for (key, value) in fields
        .iter()
        .filter(|(k, _)| !replaced.contains(&k.as_str()))
    {
        out.extend_from_slice(Value::String(key.clone()).to_string().as_bytes());
        out.push(b':');
        out.extend_from_slice(value.get().as_bytes());
        out.push(b',');
    }
    for (key, value) in extra {
        out.extend_from_slice(format!("\"{key}\":{value},").as_bytes());
    }
    if out.last() == Some(&b',') {
        out.pop();
    }
    out.push(b'}');
    out
}

impl Checked<'_> {
    /// The body to send the engine: `model` set to the engine's name in Lemonade, and on the
    /// Responses API nothing stored.
    pub fn body_for(&self, engine_model: &str) -> Vec<u8> {
        let mut extra = vec![("model", Value::String(engine_model.to_owned()))];
        if self.route == Route::Responses {
            extra.push(("store", Value::Bool(false)));
        }
        object(&self.fields, &["model", "store"], &extra)
    }
}

/// An answer with its `model` set to `model`, if it's an object that names one.
pub fn with_model(answer: &[u8], model: &str) -> Option<Vec<u8>> {
    let fields = top_level(answer).ok()?;
    fields.iter().any(|(k, _)| k == "model").then(|| {
        object(
            &fields,
            &["model"],
            &[("model", Value::String(model.to_owned()))],
        )
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sent(route: Route, body: &Value) -> Value {
        let bytes = body.to_string();
        let checked = check(route, bytes.as_bytes()).unwrap();
        serde_json::from_slice(&checked.body_for("user.engine")).unwrap()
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
            serde_json::from_slice(&with_model(answer, "Qwen3-0.6B").unwrap()).unwrap();
        assert_eq!(
            given,
            json!({"model": "Qwen3-0.6B", "choices": [{"message": {"content": "42"}}]})
        );
        assert!(with_model(b"data: not json", "m").is_none());
    }
}

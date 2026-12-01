"""The gateway: a key per person, an engine per label, and the fields it owns."""

import concurrent.futures
import email.message
import json
import os
import pathlib
import subprocess
import time
import urllib.request

import fastjsonschema
import pytest
from conftest import Lemonade

# The label header's schema, as the chart ships it.
validate_label = fastjsonschema.compile(
    json.loads(
        (
            pathlib.Path(__file__).parents[2] / "deploy/chart/lemon8s/label.schema.json"
        ).read_text()
    )
)

ANSWER = {
    "messages": [
        {"role": "user", "content": "What is 7 times 6? Answer with the number only."}
    ],
    "temperature": 0,
    "max_tokens": 32,
    "enable_thinking": False,
}


@pytest.fixture(scope="module")
def gateway(pytestconfig: pytest.Config) -> Lemonade:
    url = pytestconfig.getoption("--gateway")
    if not url:
        pytest.skip("run with --gateway URL against an install with the gateway")
    ca = os.environ.get("GATEWAY_CA")
    if not ca:
        raise pytest.UsageError("set GATEWAY_CA to the gateway's CA certificate")
    return Lemonade(url, "", ca)


@pytest.fixture(scope="module")
def model(pytestconfig: pytest.Config) -> str:
    return pytestconfig.getoption("--model")


@pytest.fixture(scope="module")
def keys() -> dict[str, str]:
    """Keys issued by the workflow, by the person or state they stand for."""
    names = ["FINANCE", "FINANCE_LEGAL", "LEGAL", "CLOSED", "EXPIRED"]
    missing = [n for n in names if not os.environ.get(f"KEY_{n}")]
    if missing:
        raise pytest.UsageError(f"set KEY_{', KEY_'.join(missing)}")
    return {n.lower(): os.environ[f"KEY_{n}"] for n in names}


def kubectl(*args: str) -> str:
    """Runs kubectl in the install's namespace.

    Args:
        args: The command's arguments, after the namespace.

    Returns:
        Its standard output.
    """
    return subprocess.run(
        ["kubectl", "-n", "lemonade", *args], check=True, capture_output=True, text=True
    ).stdout


def granted_deployment(label: str) -> str:
    """The deployment of the gateway's latest grant to a session at `label`, from control's audit."""
    grants = []
    for line in kubectl("logs", "deploy/lemonade-gateway", "--tail=500").splitlines():
        try:
            fields = json.loads(line).get("fields", {})
        except json.JSONDecodeError:
            continue
        if (
            fields.get("lemon8s.action") == "granted"
            and fields.get("lemon8s.label") == label
        ):
            grants.append(fields.get("lemon8s.deployment"))
    assert grants, f"no grant at label {label} in the gateway's audit"
    return grants[-1]


def label(headers: dict | email.message.Message) -> dict:
    """The answer's label header, checked against the chart's schema."""
    value = json.loads(headers["lemon8s-label"])
    validate_label(value)
    return value


def stream(
    gateway: Lemonade, body: dict, key: str
) -> tuple[email.message.Message, list[bytes], float, float]:
    """Streams one chat answer.

    Args:
        gateway: The gateway.
        body: The request, without `stream`.
        key: The key to send.

    Returns:
        The response headers, every `data:` event to the end, and the monotonic times of the
        first event with content and of the end.
    """
    request = gateway.request("/v1/chat/completions", {**body, "stream": True}, key=key)
    started = time.monotonic()
    first_content = None
    events = []
    with urllib.request.urlopen(
        request, timeout=600, context=gateway.context
    ) as answer:
        headers = answer.headers
        for line in answer:
            if not line.startswith(b"data: "):
                continue
            event = line.removeprefix(b"data: ").strip()
            events.append(event)
            text = (
                ""
                if event == b"[DONE]"
                else "".join(
                    choice["delta"].get("content") or ""
                    for choice in json.loads(event)["choices"]
                )
            )
            if first_content is None and text:
                first_content = time.monotonic()
    return headers, events, first_content or started, time.monotonic()


def responses_text(response: dict) -> str:
    """The text of a Responses API answer's messages, without its reasoning."""
    return "".join(
        part.get("text", "")
        for item in response["output"]
        if item["type"] == "message"
        for part in item["content"]
    )


def test_a_key_gets_an_answer_on_its_label(gateway, model, keys):
    status, chat, headers = gateway.call(
        "/v1/chat/completions", {"model": model, **ANSWER}, key=keys["finance"]
    )
    assert status == 200, chat
    assert "42" in chat["choices"][0]["message"]["content"], chat
    assert chat["model"] == model, chat
    assert label(headers) == {
        "version": 1,
        "confidentiality": ["finance"],
        "integrity": "untrusted",
    }


def test_an_answer_streams_to_its_end_with_its_label(gateway, model, keys):
    headers, events, _, _ = stream(gateway, {"model": model, **ANSWER}, keys["finance"])
    assert headers["Content-Type"].startswith("text/event-stream")
    assert label(headers)["confidentiality"] == ["finance"]
    assert events[-1] == b"[DONE]", events
    text = "".join(
        choice["delta"].get("content") or ""
        for event in events[:-1]
        for choice in json.loads(event)["choices"]
    )
    assert "42" in text, events


def test_the_responses_api_answers_too(gateway, model, keys):
    status, response, headers = gateway.call(
        "/v1/responses",
        {
            "model": model,
            "input": ANSWER["messages"][0]["content"],
            "max_output_tokens": 32,
            "reasoning": {"effort": "none"},
        },
        key=keys["finance"],
    )
    assert status == 200, response
    assert "42" in responses_text(response), response
    assert response["model"] == model, response
    assert label(headers)["confidentiality"] == ["finance"]


def test_a_prefill_longer_than_the_idle_timeout_streams_to_its_end(
    gateway, model, keys
):
    idle = kubectl(
        "get",
        "deploy/lemonade-gateway",
        "-o",
        "jsonpath={.spec.template.spec.containers[0].env"
        '[?(@.name=="LEMON8S_IDLE_TIMEOUT_SECONDS")].value}',
    )
    long_prompt = "The quick brown fox jumps over the lazy dog. " * 700
    body = {
        "model": model,
        "messages": [{"role": "user", "content": long_prompt + "Say yes."}],
        "max_tokens": 4,
        "enable_thinking": False,
    }
    started = time.monotonic()
    _, events, first_content, _ = stream(gateway, body, keys["finance"])
    assert events[-1] == b"[DONE]", events[-3:]
    assert first_content - started > float(idle), (first_content - started, idle)


def test_an_engine_works_on_as_many_requests_at_once_as_the_gateway_sends(
    gateway, model, keys
):
    parallel = int(
        kubectl(
            "get",
            "deploy/lemonade-gateway",
            "-o",
            "jsonpath={.spec.template.spec.containers[0].env"
            '[?(@.name=="LEMON8S_ENGINE_PARALLEL")].value}',
        )
    )
    bodies = [
        {
            "model": model,
            "messages": [
                {
                    "role": "user",
                    "content": f"Count from {i} to 500, one number a line.",
                }
            ],
            "max_tokens": 64,
            "temperature": 0,
            "enable_thinking": False,
        }
        for i in range(parallel)
    ]
    with concurrent.futures.ThreadPoolExecutor(parallel) as pool:
        answers = list(
            pool.map(lambda body: stream(gateway, body, keys["finance"]), bodies)
        )
    firsts = [first for _, _, first, _ in answers]
    ends = [end for _, _, _, end in answers]
    # One slot at a time, every answer but the first would start only after another ended.
    assert max(firsts) < min(ends), (firsts, ends)


def test_each_label_goes_to_an_engine_of_exactly_its_tags(gateway, model, keys):
    granted = set()
    for key, tags in [
        ("finance", ["finance"]),
        ("finance_legal", ["finance", "legal"]),
    ]:
        status, chat, _ = gateway.call(
            "/v1/chat/completions", {"model": model, **ANSWER}, key=keys[key]
        )
        assert status == 200, chat
        deployment = granted_deployment(",".join(tags))
        trusted = kubectl(
            "get", "modeldeployment", deployment, "-o", "jsonpath={.spec.trustedFor}"
        )
        assert sorted(json.loads(trusted)) == tags, (deployment, trusted)
        granted.add(deployment)
    assert len(granted) == 2, granted


def test_the_model_list_shows_what_the_key_may_use(gateway, model, keys):
    status, models, _ = gateway.call("/v1/models", key=keys["finance"])
    assert status == 200, models
    assert [m["id"] for m in models["data"]] == [model], models
    assert models["data"][0]["created"] > 0, models
    status, models, _ = gateway.call("/v1/models", key=keys["legal"])
    assert status == 200, models
    assert models["data"] == [], models


def test_no_engine_for_the_label_is_forbidden(gateway, model, keys):
    status, body, _ = gateway.call(
        "/v1/chat/completions", {"model": model, **ANSWER}, key=keys["legal"]
    )
    assert status == 403, body
    assert body["error"]["code"] == "no_deployment_for_label", body


@pytest.mark.parametrize("which", ["closed", "expired", "unknown", "missing"])
def test_closed_expired_unknown_and_missing_keys_learn_only_that(gateway, keys, which):
    key = {"unknown": "l8s-" + "0" * 64}.get(which, keys.get(which))
    status, body, headers = gateway.call(
        "/v1/models", key=key, authorized=which != "missing"
    )
    assert status == 401, body
    assert body["error"]["code"] == "invalid_api_key", body
    assert "lemon8s-label" not in headers, headers


def test_the_prompt_cache_stays_off_whatever_the_client_asks(gateway, model, keys):
    prompt = {"model": model, **ANSWER, "cache_prompt": True}
    for _ in range(2):
        status, chat, _ = gateway.call(
            "/v1/chat/completions", prompt, key=keys["finance"]
        )
        assert status == 200, chat
    assert chat["usage"]["prompt_tokens_details"]["cached_tokens"] == 0, chat
    assert chat["timings"]["cache_n"] == 0, chat


def test_the_prompt_cache_stays_off_on_the_responses_api_too(gateway, model, keys):
    prompt = {
        "model": model,
        "input": ANSWER["messages"][0]["content"],
        "max_output_tokens": 32,
        "reasoning": {"effort": "none"},
        "cache_prompt": True,
    }
    for _ in range(2):
        status, response, _ = gateway.call("/v1/responses", prompt, key=keys["finance"])
        assert status == 200, response
    assert response["usage"]["input_tokens_details"]["cached_tokens"] == 0, response


@pytest.mark.parametrize(
    ("path", "field", "value", "code"),
    [
        ("/v1/chat/completions", "id_slot", 0, "operator_field"),
        ("/v1/chat/completions", "llamacpp_args", "--threads 1", "operator_field"),
        ("/v1/responses", "previous_response_id", "resp_1", "stored_state"),
        ("/v1/responses", "conversation", "conv_1", "stored_state"),
        ("/v1/responses", "input", [{"id": "msg_1"}], "stored_state"),
        (
            "/v1/responses",
            "input",
            [{"type": "item_reference", "id": "msg_1"}],
            "stored_state",
        ),
    ],
)
def test_fields_the_operator_owns_are_refused(
    gateway, model, keys, path, field, value, code
):
    body = {"model": model, "input": "hi", "messages": ANSWER["messages"], field: value}
    status, refused, headers = gateway.call(path, body, key=keys["finance"])
    assert status == 400, refused
    assert refused["error"]["code"] == code, refused
    assert label(headers)["confidentiality"] == ["finance"]


@pytest.mark.parametrize(
    ("method", "path"),
    [
        ("GET", "/api/v1/health"),
        ("POST", "/api/v1/pull"),
        ("POST", "/v1/completions"),
        ("GET", "/internal/config"),
        ("POST", "/v1/slots/0"),
    ],
)
def test_other_routes_are_not_served(gateway, keys, method, path):
    status, body, _ = gateway.call(
        path, {} if method == "POST" else None, key=keys["finance"], method=method
    )
    assert status == 404, body

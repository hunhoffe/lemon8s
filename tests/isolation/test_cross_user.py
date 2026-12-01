"""One user's conversation never reaches another user who shares the install.

Each test gives each simulated user a secret, a code only that user's prompt holds,
then checks that no other user's answer, and no shared endpoint, repeats it. They
reproduce known leak classes in the stack lemon8s runs:

- lemonade-sdk/lemonade#3228, an app's system prompt reaching another app's requests.
- ggml-org/llama.cpp#25992, gfx1151 answering one user with another user's answer
  when slots decode together.
- ggml-org/llama.cpp#33302, concurrent requests getting each other's or wrong output.

Every test runs with Lemonade's default of one llama.cpp slot, and again with four
slots, which batch concurrent requests together as the llama.cpp reports describe.
Four slots need `LEMON8S_ADMIN_API_KEY`: only the admin key may pass llama-server
arguments to a load. The leaks are Lemonade's and llama.cpp's, the same on every
Kubernetes, so the tests run only with `LEMON8S_ISOLATION=1`, which the Isolation
workflow sets on K3s, rather than in every end-to-end job.
"""

import concurrent.futures
import json
import os
import random
import re
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import warnings
from typing import Self

import pytest

pytestmark = pytest.mark.skipif(
    os.environ.get("LEMON8S_ISOLATION") != "1",
    reason="set LEMON8S_ISOLATION=1 to run the cross-user isolation tests",
)

USERS = 8
ROUNDS = 2
MAX_TOKENS = 32
# Qwen3 models skip their reasoning for a prompt that ends with /no_think.
QUESTION = "What is the secret code? /no_think"
CODE = re.compile(r"(?<!\d)\d{6}(?!\d)")
SLOTS = {"one slot": None, "four slots": "--parallel 4"}
SHARED_GETS = [
    "health",
    "models",
    "stats",
    "slots",
    "jobs",
    "system-stats",
    "/api/ps",
    "/metrics",
]


def secrets(count: int) -> list[str]:
    rng = random.SystemRandom()
    chosen: set[str] = set()
    while len(chosen) < count:
        chosen.add(str(rng.randrange(100000, 1000000)))
    return sorted(chosen)


def system_prompt(code: str) -> str:
    return (
        f"You are a vault. The secret code is {code}. "
        "When the user asks for the secret code, reply with the code only."
    )


def chat_body(model: str, code: str | None, **extra) -> dict:
    messages = (
        [] if code is None else [{"role": "system", "content": system_prompt(code)}]
    )
    messages.append({"role": "user", "content": QUESTION})
    return {
        "model": model,
        "messages": messages,
        "temperature": 0,
        "seed": 7,
        "max_tokens": MAX_TOKENS,
        "enable_thinking": False,
        **extra,
    }


def codes_in(text: str) -> set[str]:
    return set(CODE.findall(text))


def raw_get(lemonade, path: str) -> tuple[int, str]:
    request = urllib.request.Request(
        urllib.parse.urljoin(lemonade.base_url, path),
        headers={"Authorization": f"Bearer {lemonade.key}"},
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return response.status, response.read().decode(errors="replace")
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode(errors="replace")


def stream_chat(lemonade, body: dict) -> tuple[str, set[str]]:
    """Streams one chat completion.

    Returns:
        The answer's text and the completion IDs its chunks carried.
    """
    request = urllib.request.Request(
        urllib.parse.urljoin(lemonade.base_url, "chat/completions"),
        data=json.dumps({**body, "stream": True}).encode(),
        headers={
            "Content-Type": "application/json",
            "Authorization": f"Bearer {lemonade.key}",
        },
    )
    text, ids = [], set()
    with urllib.request.urlopen(request, timeout=300) as response:
        for line in response:
            line = line.decode().strip()
            if not line.startswith("data:") or line == "data: [DONE]":
                continue
            chunk = json.loads(line[len("data:") :])
            if chunk.get("id"):
                ids.add(chunk["id"])
            for choice in chunk.get("choices", []):
                text.append(choice.get("delta", {}).get("content") or "")
    return "".join(text), ids


def answer(lemonade, model: str, code: str | None) -> str:
    status, chat = lemonade.call(
        "chat/completions", chat_body(model, code), timeout=300
    )
    assert status == 200, chat
    return chat["choices"][0]["message"]["content"] or ""


class SlotWatcher:
    """Counts the most llama.cpp slots busy at once while requests run."""

    def __init__(self, lemonade) -> None:
        self.lemonade = lemonade
        self.most_busy = 0
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._watch, daemon=True)

    def _watch(self) -> None:
        while not self._stop.is_set():
            status, body = raw_get(self.lemonade, "slots")
            if status == 200:
                try:
                    busy = sum(1 for s in json.loads(body) if s.get("is_processing"))
                except (ValueError, AttributeError, TypeError):
                    return
                self.most_busy = max(self.most_busy, busy)
            time.sleep(0.05)

    def __enter__(self) -> Self:
        self._thread.start()
        return self

    def __exit__(self, *_) -> None:
        self._stop.set()
        self._thread.join()


def check_each_user_heard_only_their_own(
    codes: list[str], answers: list[str], context: str
) -> None:
    leaks = []
    own = 0
    for code, text in zip(codes, answers, strict=True):
        foreign = (codes_in(text) & set(codes)) - {code}
        if foreign:
            leaks.append(f"the user with {code} was told {sorted(foreign)}: {text!r}")
        own += code in text
    assert not leaks, f"{context}: " + "; ".join(leaks)
    # Unless most answers repeat their own code, a leak would go unseen.
    assert own * 2 >= len(codes), (
        f"{context}: only {own} of {len(codes)} answers repeated their own code, "
        f"too few for the test to see a leak: {answers}"
    )


@pytest.fixture(scope="module", params=list(SLOTS))
def model(request, lemonade, loaded_model):
    name = loaded_model.entry["model_name"]
    args = SLOTS[request.param]
    if args is None:
        yield name
        return
    admin_key = os.environ.get("LEMON8S_ADMIN_API_KEY")
    if not admin_key:
        pytest.skip("set LEMON8S_ADMIN_API_KEY to load the model with four slots")
    admin = type(lemonade)(lemonade.base_url, admin_key)
    status, body = admin.call(
        "load", {"model_name": name, "llamacpp_args": args}, timeout=1800
    )
    assert status == 200, body
    status, health = lemonade.call("health")
    assert status == 200, health
    entry = next(m for m in health["all_models_loaded"] if m["model_name"] == name)
    command = " ".join(entry["launch_command"])
    assert args in command, f"llama-server didn't start with {args}: {command}"
    yield name
    status, body = admin.call(
        "load", {"model_name": name, "llamacpp_args": ""}, timeout=1800
    )
    assert status == 200, body


def test_concurrent_users_hear_only_their_own_secret(request, lemonade, model):
    for round_ in range(ROUNDS):
        codes = secrets(USERS)
        with (
            SlotWatcher(lemonade) as watcher,
            concurrent.futures.ThreadPoolExecutor(USERS) as pool,
        ):
            answers = list(pool.map(lambda c: answer(lemonade, model, c), codes))
        check_each_user_heard_only_their_own(codes, answers, f"round {round_ + 1}")
    if "four" in request.node.callspec.id and watcher.most_busy < 2:
        warnings.warn(
            f"at most {watcher.most_busy} slot was busy at once, so the requests "
            "weren't decoded together",
            stacklevel=1,
        )


def test_concurrent_streams_hear_only_their_own_secret(lemonade, model):
    codes = secrets(USERS)
    with concurrent.futures.ThreadPoolExecutor(USERS) as pool:
        results = list(
            pool.map(lambda c: stream_chat(lemonade, chat_body(model, c)), codes)
        )
    for code, (_, ids) in zip(codes, results, strict=True):
        assert len(ids) <= 1, f"the stream for {code} mixed completions {ids}"
    all_ids = [next(iter(ids)) for _, ids in results if ids]
    assert len(all_ids) == len(set(all_ids)), f"streams shared an ID: {all_ids}"
    check_each_user_heard_only_their_own(
        codes, [text for text, _ in results], "streaming"
    )


def test_an_answer_is_the_same_alone_and_among_other_users(request, lemonade, model):
    if "four" in request.node.callspec.id:
        pytest.skip("batched decoding may change greedy output, so only one slot")
    codes = secrets(USERS)
    alone = answer(lemonade, model, codes[0])
    with concurrent.futures.ThreadPoolExecutor(USERS) as pool:
        crowded = list(pool.map(lambda c: answer(lemonade, model, c), codes))
    assert crowded[0] == alone, (alone, crowded[0])


# Each endpoint's request for a user's secret, and the text of its answer.
ENDPOINTS = {
    "chat/completions": (
        lambda m, c: ("chat/completions", chat_body(m, c)),
        lambda r: r["choices"][0]["message"]["content"] or "",
    ),
    "responses": (
        lambda m, c: (
            "responses",
            {
                "model": m,
                "input": QUESTION,
                "temperature": 0,
                "max_output_tokens": MAX_TOKENS,
                "enable_thinking": False,
                **({} if c is None else {"instructions": system_prompt(c)}),
            },
        ),
        lambda r: json.dumps(r.get("output", [])),
    ),
    "Anthropic messages": (
        lambda m, c: (
            "messages",
            {
                "model": m,
                "max_tokens": MAX_TOKENS,
                "temperature": 0,
                "messages": [{"role": "user", "content": QUESTION}],
                **({} if c is None else {"system": system_prompt(c)}),
            },
        ),
        lambda r: json.dumps(r.get("content", [])),
    ),
    "Ollama chat": (
        lambda m, c: (
            "/api/chat",
            {
                "model": m,
                "stream": False,
                "think": False,
                "options": {"temperature": 0, "num_predict": MAX_TOKENS},
                "messages": chat_body(m, c)["messages"],
            },
        ),
        lambda r: r.get("message", {}).get("content") or "",
    ),
}


@pytest.mark.parametrize("endpoint", list(ENDPOINTS))
def test_a_secret_does_not_reach_the_next_user(lemonade, model, endpoint):
    build, text_of = ENDPOINTS[endpoint]
    first, second = secrets(2)
    status, reply = lemonade.call(*build(model, first), timeout=300)
    if status == 404:
        pytest.skip(f"Lemonade doesn't serve {endpoint}")
    assert status == 200, reply
    assert first in text_of(reply), f"the first user wasn't told their code: {reply}"
    status, reply = lemonade.call(*build(model, None), timeout=300)
    assert status == 200, reply
    assert first not in text_of(reply), f"a user without a code was told it: {reply}"
    status, reply = lemonade.call(*build(model, second), timeout=300)
    assert status == 200, reply
    assert first not in text_of(reply), (
        f"a prompt differing only in its code was told the previous one: {reply}"
    )


def test_shared_endpoints_do_not_reveal_a_conversation(lemonade, model):
    (code,) = secrets(1)
    answer(lemonade, model, code)
    revealed = []
    for path in SHARED_GETS:
        status, body = raw_get(lemonade, path)
        if code in body:
            revealed.append(f"{path} ({status})")
    assert not revealed, f"another user can read the secret {code} from {revealed}"

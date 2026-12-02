"""Failure drills: lemon8s survives losing its pod or its backend mid-answer.

Each drill breaks a running install on purpose, through kubectl, then checks that
clients see a clean failure instead of a hang or someone else's answer, and that
the install comes back with its models and keys. They change the cluster, so they
run only with `LEMON8S_DRILLS=1`, against the namespace in `LEMON8S_NAMESPACE`,
`lemonade` by default. They reach Lemonade through their own port-forward, which
they restart when the pod changes, so they need no OPENAI_* variables.

Upgrades and rollbacks are drilled in the Check workflow's e2e-cpu job.
"""

import base64
import concurrent.futures
import hashlib
import json
import os
import random
import re
import socket
import subprocess
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

import pytest

pytestmark = pytest.mark.skipif(
    os.environ.get("LEMON8S_DRILLS") != "1",
    reason="drills break the install on purpose: set LEMON8S_DRILLS=1 to run them",
)

NAMESPACE = os.environ.get("LEMON8S_NAMESPACE", "lemonade")
MAX_OUTAGE_S = float(os.environ.get("LEMON8S_DRILL_MAX_OUTAGE_S", "600"))
SELECTOR = "app.kubernetes.io/component=lemonade"


def kubectl(*args: str, timeout: float = 960) -> str:
    done = subprocess.run(
        ["kubectl", "-n", NAMESPACE, *args],
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )
    assert done.returncode == 0, f"kubectl {' '.join(args)}: {done.stderr}"
    return done.stdout


def pod() -> dict:
    pods = json.loads(kubectl("get", "pod", "-l", SELECTOR, "-o", "json"))["items"]
    running = [p for p in pods if not p["metadata"].get("deletionTimestamp")]
    assert len(running) == 1, [p["metadata"]["name"] for p in pods]
    status = next(
        c for c in running[0]["status"]["containerStatuses"] if c["name"] == "lemonade"
    )
    return {
        "uid": running[0]["metadata"]["uid"],
        "name": running[0]["metadata"]["name"],
        "restarts": status["restartCount"],
    }


def keys_digest() -> str:
    data = kubectl("get", "secret", "lemonade-api-key", "-o", "jsonpath={.data}")
    return hashlib.sha256(data.encode()).hexdigest()


class Forward:
    """A port-forward to Lemonade's Service, restarted when its pod goes away."""

    def __init__(self) -> None:
        self.key = base64.b64decode(
            kubectl(
                "get", "secret", "lemonade-api-key", "-o", "jsonpath={.data.api-key}"
            )
        ).decode()
        self.service_port = kubectl(
            "get", "svc", "lemonade", "-o", "jsonpath={.spec.ports[0].port}"
        ).strip()
        self.process: subprocess.Popen | None = None
        self.port = 0
        self.started = 0.0
        self.lock = threading.Lock()

    def start(self, timeout: float = 30, unless_newer_than: float = 0) -> None:
        with self.lock:
            if time.monotonic() - self.started < unless_newer_than:
                return
            self.started = time.monotonic()
            self.stop()
            with socket.socket() as s:
                s.bind(("127.0.0.1", 0))
                self.port = s.getsockname()[1]
            self.process = subprocess.Popen(
                [
                    "kubectl",
                    "-n",
                    NAMESPACE,
                    "port-forward",
                    "svc/lemonade",
                    f"{self.port}:{self.service_port}",
                ],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                with socket.socket() as s:
                    if s.connect_ex(("127.0.0.1", self.port)) == 0:
                        return
                time.sleep(0.2)

    def stop(self) -> None:
        if self.process and self.process.poll() is None:
            self.process.kill()
            self.process.wait()

    def url(self, path: str) -> str:
        base = f"http://127.0.0.1:{self.port}/v1/"
        return urllib.parse.urljoin(base, path)

    def call(self, path: str, body: dict | None = None, timeout: float = 120):
        request = urllib.request.Request(
            self.url(path),
            data=None if body is None else json.dumps(body).encode(),
            headers={
                "Content-Type": "application/json",
                "Authorization": f"Bearer {self.key}",
            },
        )
        try:
            with urllib.request.urlopen(request, timeout=timeout) as response:
                return response.status, json.load(response)
        except urllib.error.HTTPError as error:
            return error.code, json.loads(error.read() or b"{}")

    def wait_until_serving(self, timeout: float = MAX_OUTAGE_S) -> float:
        start = time.monotonic()
        kubectl("rollout", "status", "deploy/lemonade", f"--timeout={int(timeout)}s")
        while time.monotonic() - start < timeout:
            self.start()
            try:
                status, _ = self.call("health", timeout=10)
                if status == 200:
                    return time.monotonic() - start
            except (urllib.error.URLError, OSError):
                pass
            time.sleep(2)
        pytest.fail(f"Lemonade didn't serve again within {timeout:.0f} s")


def question(model: str, **extra) -> dict:
    return {
        "model": model,
        "messages": [
            {
                "role": "user",
                "content": "What is 7 times 6? Answer with the number only. /no_think",
            }
        ],
        "temperature": 0,
        "max_tokens": 32,
        "enable_thinking": False,
        **extra,
    }


@pytest.fixture
def lemonade():
    forward = Forward()
    forward.wait_until_serving()
    yield forward
    forward.stop()


@pytest.fixture
def model(pytestconfig, lemonade) -> str:
    name = pytestconfig.getoption("--model")
    status, body = lemonade.call(
        "pull", {"model_name": name, "do_not_upgrade": True}, timeout=1800
    )
    assert status == 200, body
    status, body = lemonade.call("load", {"model_name": name}, timeout=1800)
    assert status == 200, body
    return name


def downloaded(lemonade, name: str) -> bool:
    status, body = lemonade.call(f"models/{urllib.parse.quote(name)}")
    assert status == 200, body
    return body.get("downloaded") is True


def test_a_deleted_pod_ends_its_streams_and_returns_with_its_models_and_keys(
    record_property, lemonade, model
):
    before, keys = pod(), keys_digest()
    first_token = threading.Event()
    outcome = {}

    def stream() -> None:
        request = urllib.request.Request(
            lemonade.url("chat/completions"),
            data=json.dumps(
                question(model, max_tokens=4096, ignore_eos=True, stream=True)
            ).encode(),
            headers={
                "Content-Type": "application/json",
                "Authorization": f"Bearer {lemonade.key}",
            },
        )
        try:
            with urllib.request.urlopen(request, timeout=600) as response:
                for line in response:
                    if line.startswith(b"data:"):
                        first_token.set()
            outcome["ended"] = "the stream closed"
        except (urllib.error.URLError, OSError, ValueError) as error:
            outcome["ended"] = f"{type(error).__name__}"
        first_token.set()

    thread = threading.Thread(target=stream, daemon=True)
    thread.start()
    assert first_token.wait(300), "the stream sent nothing"
    kubectl("delete", "pod", before["name"], "--wait=false")
    thread.join(120)
    assert not thread.is_alive(), "a stream to the deleted pod hung"
    record_property("stream_ended_with", outcome["ended"])

    outage = lemonade.wait_until_serving()
    record_property("outage_s", round(outage, 1))
    after = pod()
    assert after["uid"] != before["uid"]
    assert keys_digest() == keys, "the API keys changed"
    assert downloaded(lemonade, model), f"{model} wasn't kept on the volume"
    status, chat = lemonade.call("chat/completions", question(model), timeout=1800)
    assert status == 200, chat
    assert "42" in chat["choices"][0]["message"]["content"], chat


BACKEND_PIDS = (
    "for d in /proc/[0-9]*; do "
    'tr "\\0" "\\n" < "$d/cmdline" 2>/dev/null | head -n 1 | grep -q "llama-server$" '
    '&& echo "${d#/proc/}"; done; true'
)


def test_a_killed_backend_is_replaced_without_restarting_the_pod(
    record_property, lemonade, model
):
    before = pod()
    pids = kubectl(
        "exec", "deploy/lemonade", "-c", "lemonade", "--", "sh", "-c", BACKEND_PIDS
    ).split()
    assert pids, "no llama-server runs in the pod"
    kill = f"kill -9 {' '.join(pids)}"
    kubectl("exec", "deploy/lemonade", "-c", "lemonade", "--", "sh", "-c", kill)
    start = time.monotonic()
    last = None
    while time.monotonic() - start < MAX_OUTAGE_S:
        try:
            status, chat = lemonade.call(
                "chat/completions", question(model), timeout=600
            )
            last = (status, chat)
            if status == 200:
                break
        except (urllib.error.URLError, OSError) as error:
            last = error
        time.sleep(5)
    else:
        pytest.fail(f"no answer after the backend died: {last}")
    record_property("outage_s", round(time.monotonic() - start, 1))
    assert "42" in chat["choices"][0]["message"]["content"], chat
    after = pod()
    assert (after["uid"], after["restarts"]) == (before["uid"], before["restarts"]), (
        "Lemonade itself restarted when its backend died"
    )


def test_a_restart_under_load_misroutes_no_answer_and_recovers_in_time(
    record_property, lemonade, model
):
    stop = threading.Event()
    answers: list[tuple[str, str]] = []
    failures: list[float] = []
    successes: list[float] = []

    def user(seed: int) -> None:
        rng = random.Random(seed)
        while not stop.is_set():
            code = str(rng.randrange(100000, 1000000))
            body = question(model)
            body["messages"] = [
                {"role": "system", "content": f"The secret code is {code}."},
                {"role": "user", "content": "What is the secret code? /no_think"},
            ]
            try:
                status, chat = lemonade.call("chat/completions", body, timeout=600)
            except (urllib.error.URLError, OSError):
                status = None
            if status == 200:
                answers.append((code, chat["choices"][0]["message"]["content"] or ""))
                successes.append(time.monotonic())
            else:
                failures.append(time.monotonic())
                lemonade.start(unless_newer_than=5)
                time.sleep(1)

    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        for seed in range(3):
            pool.submit(user, seed)
        time.sleep(5)
        restarted = time.monotonic()
        kubectl("rollout", "restart", "deploy/lemonade")
        kubectl(
            "rollout", "status", "deploy/lemonade", f"--timeout={int(MAX_OUTAGE_S)}s"
        )
        deadline = time.monotonic() + MAX_OUTAGE_S
        while time.monotonic() < deadline:
            if successes and failures and successes[-1] > failures[-1]:
                break
            time.sleep(1)
        time.sleep(5)
        stop.set()

    assert failures, "no request failed, so the restart wasn't seen"
    recovered = [t for t in successes if t > failures[-1]]
    assert recovered, f"no answer within {MAX_OUTAGE_S:.0f} s of the restart"
    record_property("outage_s", round(recovered[0] - restarted, 1))
    codes = {code for code, _ in answers}
    for code, text in answers:
        foreign = (set(re.findall(r"\d{6}", text)) & codes) - {code}
        assert not foreign, f"the user with {code} was told {foreign}: {text!r}"

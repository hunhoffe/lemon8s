"""bench.py measures what GuideLLM's mock server is set to serve.

GuideLLM's mock server answers with a fixed time to first token, inter-token
latency, and answer length, so bench.py's numbers can be checked against known
values without a model. It runs where `guidellm` is installed, as the CI's
benchmark job installs it from tests/bench/requirements.txt.
"""

import json
import shutil
import socket
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

import pytest

BENCH = Path(__file__).with_name("bench.py")
TTFT_MS = 120
ITL_MS = 15
TOKENS = 24


@pytest.fixture(scope="module")
def mock_url():
    guidellm = shutil.which("guidellm")
    if guidellm is None:
        pytest.skip(
            "guidellm isn't installed: pip install -r tests/bench/requirements.txt"
        )
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    server = subprocess.Popen(
        [
            guidellm,
            "mock-server",
            "--host",
            "127.0.0.1",
            "--port",
            str(port),
            "--ttft-ms",
            str(TTFT_MS),
            "--itl-ms",
            str(ITL_MS),
            "--output-tokens",
            str(TOKENS),
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    url = f"http://127.0.0.1:{port}/v1"
    deadline = time.monotonic() + 60
    while True:
        try:
            urllib.request.urlopen(f"{url}/models", timeout=2).close()
            break
        except OSError:
            if time.monotonic() > deadline or server.poll() is not None:
                server.kill()
                pytest.fail("GuideLLM's mock server didn't start")
            time.sleep(0.5)
    yield url
    server.terminate()
    server.wait(timeout=30)


def bench(url: str, tmp_path: Path, *args: str) -> tuple[int, dict, str]:
    output = tmp_path / "results.json"
    done = subprocess.run(
        [sys.executable, str(BENCH), "--model", "mock", "--output", str(output), *args],
        env={"OPENAI_BASE_URL": url, "OPENAI_API_KEY": "unused"},
        capture_output=True,
        text=True,
        timeout=300,
        check=False,
    )
    report = json.loads(output.read_text()) if output.exists() else {}
    return done.returncode, report, done.stderr


def test_bench_measures_the_latencies_the_mock_serves(mock_url, tmp_path):
    status, report, stderr = bench(mock_url, tmp_path, "--concurrency", "1,4")
    assert status == 0, stderr
    for level in report["levels"]:
        assert level["failed"] == 0, level
        assert level["total_output_tokens"] == TOKENS * level["completed"], level
        assert TTFT_MS <= level["median_ttft_ms"] < TTFT_MS * 1.5, level
        assert ITL_MS <= level["median_itl_ms"] < ITL_MS * 1.5, level
        assert ITL_MS <= level["median_tpot_ms"] < ITL_MS * 1.5, level
        expected = TTFT_MS + ITL_MS * (TOKENS - 1)
        assert expected <= level["median_e2el_ms"] < expected * 1.5, level
    one, four = report["levels"]
    assert four["request_throughput"] > 2.5 * one["request_throughput"], report


def test_bench_fails_on_a_regression_from_its_baseline(mock_url, tmp_path):
    baseline = tmp_path / "baseline.json"
    status, report, stderr = bench(mock_url, tmp_path, "--concurrency", "2")
    assert status == 0, stderr
    level = report["levels"][0]
    level["output_throughput"] *= 2
    level["median_ttft_ms"] /= 2
    baseline.write_text(json.dumps(report))
    status, _, stderr = bench(
        mock_url, tmp_path, "--concurrency", "2", "--baseline", str(baseline)
    )
    assert status == 1, stderr
    assert "output_throughput" in stderr and "median_ttft_ms" in stderr, stderr


def test_bench_fails_when_requests_fail(tmp_path):
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    status, report, _ = bench(
        f"http://127.0.0.1:{port}/v1", tmp_path, "--concurrency", "1", "--warmup", "0"
    )
    assert status == 1
    assert report["levels"][0]["failed"] == 4, report

"""Measures a lemon8s install's serving performance under concurrent load.

It reports the metrics vLLM's `benchmark_serving` and GuideLLM report, with the same
definitions, so results compare with theirs: time to first token (TTFT), time per
output token after the first (TPOT), inter-token latency (ITL), end-to-end latency,
and request and token throughput, each as a mean, median, and 90th and 99th
percentile. Like vLLM's random dataset, every prompt starts differently, so no
request reuses another's prompt cache.

It needs only Python's standard library, so it runs wherever the end-to-end tests
do. With `--lemonade-bench`, it also runs Lemonade's own `lemonade bench` in the
pod, for llama.cpp's own single-request prefill and decode rates.

Usage:
    OPENAI_BASE_URL=http://localhost:13308/v1 OPENAI_API_KEY=... \\
        python tests/bench/bench.py --model Qwen3-0.6B --concurrency 1,2,4 \\
        --output results.json [--baseline earlier.json]
"""

import argparse
import concurrent.futures
import dataclasses
import datetime
import json
import os
import random
import statistics
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

WORDS = [
    "the",
    "quick",
    "brown",
    "fox",
    "jumps",
    "over",
    "a",
    "lazy",
    "dog",
    "while",
    "seven",
    "bright",
    "lanterns",
    "glow",
    "across",
    "quiet",
    "harbor",
    "streets",
    "and",
    "distant",
    "engines",
    "hum",
    "beneath",
    "silver",
    "clouds",
]


@dataclasses.dataclass
class Result:
    ok: bool
    error: str = ""
    ttft: float = 0.0
    latency: float = 0.0
    itls: list[float] = dataclasses.field(default_factory=list)
    prompt_tokens: int = 0
    output_tokens: int = 0
    server_decode_tps: float | None = None
    server_prefill_tps: float | None = None


def prompt(rng: random.Random, words: int) -> str:
    nonce = f"{rng.getrandbits(64):016x}"
    body = " ".join(rng.choice(WORDS) for _ in range(words))
    return f"{nonce} Continue this text: {body}"


def send(base_url: str, key: str, body: dict, timeout: float) -> Result:
    request = urllib.request.Request(
        urllib.parse.urljoin(base_url, "chat/completions"),
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json", "Authorization": f"Bearer {key}"},
    )
    start = time.perf_counter()
    result = Result(ok=False)
    last = None
    chunks = 0
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            for raw in response:
                line = raw.decode().strip()
                if not line.startswith("data:") or line == "data: [DONE]":
                    continue
                chunk = json.loads(line[len("data:") :])
                now = time.perf_counter()
                delta = "".join(
                    (c.get("delta", {}).get("content") or "")
                    + (c.get("delta", {}).get("reasoning_content") or "")
                    for c in chunk.get("choices", [])
                )
                if delta:
                    chunks += 1
                    if last is None:
                        result.ttft = now - start
                    else:
                        result.itls.append(now - last)
                    last = now
                usage = chunk.get("usage") or {}
                result.prompt_tokens = usage.get("prompt_tokens", result.prompt_tokens)
                result.output_tokens = usage.get(
                    "completion_tokens", result.output_tokens
                )
                timings = chunk.get("timings") or {}
                if "predicted_per_second" in timings:
                    result.server_decode_tps = timings["predicted_per_second"]
                if "prompt_per_second" in timings:
                    result.server_prefill_tps = timings["prompt_per_second"]
    except (urllib.error.URLError, TimeoutError, ConnectionError, ValueError) as e:
        result.error = f"{type(e).__name__}: {e}"
        return result
    result.latency = time.perf_counter() - start
    result.output_tokens = result.output_tokens or chunks
    result.ok = last is not None
    if not result.ok:
        result.error = "no tokens"
    return result


def percentiles(values: list[float], name: str, scale: float = 1000.0) -> dict:
    if not values:
        return {}
    ordered = sorted(values)

    def pct(p: float) -> float:
        index = min(len(ordered) - 1, max(0, round(p / 100 * len(ordered) + 0.5) - 1))
        return ordered[index] * scale

    return {
        f"mean_{name}": statistics.fmean(values) * scale,
        f"median_{name}": statistics.median(values) * scale,
        f"std_{name}": (statistics.pstdev(values) * scale) if len(values) > 1 else 0.0,
        f"p90_{name}": pct(90),
        f"p99_{name}": pct(99),
    }


def run_level(args, concurrency: int, rng: random.Random) -> dict:
    bodies = [
        {
            "model": args.model,
            "messages": [{"role": "user", "content": prompt(rng, args.prompt_words)}],
            "max_tokens": args.max_tokens,
            "temperature": 0,
            "stream": True,
            "stream_options": {"include_usage": True},
            "enable_thinking": False,
            **({"ignore_eos": True} if args.ignore_eos else {}),
        }
        for _ in range(args.requests or concurrency * args.requests_per_stream)
    ]
    for warmup in bodies[: args.warmup]:
        send(args.base_url, args.key, warmup, args.timeout)
    start = time.perf_counter()
    with concurrent.futures.ThreadPoolExecutor(concurrency) as pool:
        results = list(
            pool.map(lambda b: send(args.base_url, args.key, b, args.timeout), bodies)
        )
    duration = time.perf_counter() - start
    done = [r for r in results if r.ok]
    out_tokens = sum(r.output_tokens for r in done)
    in_tokens = sum(r.prompt_tokens for r in done)
    tpots = [
        (r.latency - r.ttft) / (r.output_tokens - 1)
        for r in done
        if r.output_tokens > 1
    ]
    level = {
        "concurrency": concurrency,
        "duration_s": duration,
        "completed": len(done),
        "failed": len(results) - len(done),
        "errors": sorted({r.error for r in results if not r.ok})[:5],
        "total_input_tokens": in_tokens,
        "total_output_tokens": out_tokens,
        "request_throughput": len(done) / duration,
        "output_throughput": out_tokens / duration,
        "total_token_throughput": (in_tokens + out_tokens) / duration,
        **percentiles([r.ttft for r in done], "ttft_ms"),
        **percentiles(tpots, "tpot_ms"),
        **percentiles([i for r in done for i in r.itls], "itl_ms"),
        **percentiles([r.latency for r in done], "e2el_ms"),
    }
    server = [r.server_decode_tps for r in done if r.server_decode_tps]
    if server:
        level["mean_server_decode_tps"] = statistics.fmean(server)
    server = [r.server_prefill_tps for r in done if r.server_prefill_tps]
    if server:
        level["mean_server_prefill_tps"] = statistics.fmean(server)
    return level


def lemonade_bench(args) -> dict:
    command = [
        "kubectl",
        "-n",
        args.namespace,
        "exec",
        "deploy/lemonade",
        "-c",
        "lemonade",
        "--",
        "lemonade",
        "bench",
        args.model,
        "--json",
        "--no-reload",
        "--runs",
        "3",
        "--scenarios",
        "chat",
    ]
    done = subprocess.run(command, capture_output=True, text=True, check=False)
    if done.returncode != 0:
        return {"error": (done.stderr or done.stdout).strip()[-2000:]}
    try:
        return json.loads(done.stdout)
    except ValueError:
        return {"error": "not JSON", "output": done.stdout[-2000:]}


def server_version(args) -> str | None:
    request = urllib.request.Request(
        urllib.parse.urljoin(args.base_url, "health"),
        headers={"Authorization": f"Bearer {args.key}"},
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return json.load(response).get("version")
    except (urllib.error.URLError, ValueError):
        return None


# Each compared metric, and whether a higher value is better.
COMPARED = {
    "output_throughput": True,
    "request_throughput": True,
    "median_ttft_ms": False,
    "median_tpot_ms": False,
}


def regressions(baseline: dict, current: dict, tolerance: float) -> list[str]:
    before = {lv["concurrency"]: lv for lv in baseline.get("levels", [])}
    found = []
    for level in current["levels"]:
        old = before.get(level["concurrency"])
        if not old:
            continue
        for metric, higher_is_better in COMPARED.items():
            if metric not in old or metric not in level or not old[metric]:
                continue
            change = (level[metric] - old[metric]) / old[metric]
            worse = -change if higher_is_better else change
            if worse > tolerance:
                found.append(
                    f"concurrency {level['concurrency']}: {metric} "
                    f"{old[metric]:.2f} -> {level[metric]:.2f} ({change:+.0%})"
                )
    return found


def table(levels: list[dict]) -> str:
    columns = [
        ("conc", "concurrency", "{:d}"),
        ("ok", "completed", "{:d}"),
        ("fail", "failed", "{:d}"),
        ("req/s", "request_throughput", "{:.2f}"),
        ("out tok/s", "output_throughput", "{:.1f}"),
        ("TTFT p50 ms", "median_ttft_ms", "{:.0f}"),
        ("TTFT p99 ms", "p99_ttft_ms", "{:.0f}"),
        ("TPOT p50 ms", "median_tpot_ms", "{:.1f}"),
        ("ITL p99 ms", "p99_itl_ms", "{:.1f}"),
        ("E2E p50 ms", "median_e2el_ms", "{:.0f}"),
    ]
    rows = [[title for title, _, _ in columns]]
    for level in levels:
        rows.append(
            [fmt.format(level[key]) if key in level else "-" for _, key, fmt in columns]
        )
    widths = [max(len(row[i]) for row in rows) for i in range(len(columns))]
    return "\n".join(
        "  ".join(cell.rjust(w) for cell, w in zip(row, widths, strict=True))
        for row in rows
    )


def parse(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--model", required=True, help="a model Lemonade has loaded")
    parser.add_argument(
        "--concurrency",
        default="1,2,4",
        help="comma-separated numbers of requests in flight at once",
    )
    parser.add_argument(
        "--requests-per-stream",
        type=int,
        default=4,
        help="requests per level, as a multiple of its concurrency",
    )
    parser.add_argument(
        "--requests", type=int, default=0, help="a fixed number of requests per level"
    )
    parser.add_argument("--warmup", type=int, default=1)
    parser.add_argument("--prompt-words", type=int, default=200)
    parser.add_argument("--max-tokens", type=int, default=64)
    parser.add_argument(
        "--no-ignore-eos",
        dest="ignore_eos",
        action="store_false",
        help="let answers end early, so their lengths vary",
    )
    parser.add_argument("--timeout", type=float, default=600)
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--output", help="write the results as JSON to this file")
    parser.add_argument("--baseline", help="compare with results saved earlier")
    parser.add_argument(
        "--tolerance",
        type=float,
        default=0.25,
        help="the largest regression from the baseline allowed, as a fraction",
    )
    parser.add_argument(
        "--max-failed",
        type=int,
        default=0,
        help="the most failed requests allowed across all levels",
    )
    parser.add_argument(
        "--lemonade-bench",
        action="store_true",
        help="also run `lemonade bench` in the pod, through kubectl",
    )
    parser.add_argument("--namespace", default="lemonade")
    args = parser.parse_args(argv)
    args.base_url = os.environ.get("OPENAI_BASE_URL", "").rstrip("/") + "/"
    args.key = os.environ.get("OPENAI_API_KEY", "")
    if args.base_url == "/" or not args.key:
        parser.error("set OPENAI_BASE_URL and OPENAI_API_KEY as the README does")
    args.levels = [int(c) for c in args.concurrency.split(",")]
    return args


def main(argv: list[str]) -> int:
    args = parse(argv)
    rng = random.Random(args.seed)
    report = {
        "date": datetime.datetime.now(datetime.UTC).isoformat(timespec="seconds"),
        "model": args.model,
        "lemonade_version": server_version(args),
        "settings": {
            "prompt_words": args.prompt_words,
            "max_tokens": args.max_tokens,
            "ignore_eos": args.ignore_eos,
            "requests_per_stream": args.requests_per_stream,
            "requests": args.requests,
            "seed": args.seed,
        },
        "levels": [],
    }
    for concurrency in args.levels:
        level = run_level(args, concurrency, rng)
        report["levels"].append(level)
        print(
            f"concurrency {concurrency}: {level['completed']} done, "
            f"{level['failed']} failed in {level['duration_s']:.1f} s",
            file=sys.stderr,
        )
    if args.lemonade_bench:
        report["lemonade_bench"] = lemonade_bench(args)
    print(table(report["levels"]))
    if args.output:
        with open(args.output, "w", encoding="utf-8") as f:
            json.dump(report, f, indent=2)
    status = 0
    failed = sum(level["failed"] for level in report["levels"])
    if failed > args.max_failed:
        errors = {e for level in report["levels"] for e in level["errors"]}
        print(f"{failed} requests failed: {sorted(errors)}", file=sys.stderr)
        status = 1
    if args.baseline:
        with open(args.baseline, encoding="utf-8") as f:
            found = regressions(json.load(f), report, args.tolerance)
        for line in found:
            print(f"regression: {line}", file=sys.stderr)
        status = status or int(bool(found))
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

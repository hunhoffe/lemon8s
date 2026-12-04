"""Measure the host's memory, CPU, and disk while Lemonade, K3s, and Lemonnetes run, for footprint.yml.

Run as root, so it reads every process's smaps_rollup and every cgroup.
"""

import argparse
import itertools
import json
import os
import re
import ssl
import statistics
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request

CGROUP = "/sys/fs/cgroup"
POD = re.compile(
    r"pod([0-9a-f]{8}[-_][0-9a-f]{4}[-_][0-9a-f]{4}[-_][0-9a-f]{4}[-_][0-9a-f]{12})"
)
CONTAINER = re.compile(r"(?:cri-containerd-)?([0-9a-f]{64})(?:\.scope)?")
QUANTITY = re.compile(r"([0-9.]+)([A-Za-z]*)")
SUFFIXES = {
    "": 1,
    "m": 1e-3,
    "k": 1e3,
    "M": 1e6,
    "G": 1e9,
    "Ki": 2**10,
    "Mi": 2**20,
    "Gi": 2**30,
    "Ti": 2**40,
}
CLOCK_TICKS = os.sysconf("SC_CLK_TCK")
MIB = 2**20


def spread(values):
    """The median, minimum, maximum, and count of `values`, or None for none."""
    if not values:
        return None
    return {
        "median": statistics.median(values),
        "min": min(values),
        "max": max(values),
        "n": len(values),
    }


def amounts(resources):
    """CPU, in cores, and memory, in bytes, of a `resources` stanza's requests and limits."""
    found = {"requests": {}, "limits": {}}
    for kind, values in found.items():
        for resource in ("cpu", "memory"):
            if resource in resources.get(kind, {}):
                match = QUANTITY.fullmatch(str(resources[kind][resource]))
                values[resource] = float(match[1]) * SUFFIXES[match[2]]
    return found


def kubectl(kubeconfig, *args):
    """kubectl's output for `args`, as JSON, on the cluster `kubeconfig` reaches."""
    out = subprocess.run(
        ["kubectl", *args, "-o", "json"],
        env={**os.environ, "KUBECONFIG": kubeconfig},
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return json.loads(out)


def pods(kubeconfig):
    """Each pod, by UID, and each container, by ID: names, QoS class, requests, and limits."""
    if not kubeconfig:
        return {}
    found = {}
    for item in kubectl(kubeconfig, "get", "pods", "-A")["items"]:
        name = f"{item['metadata']['namespace']}/{item['metadata']['name']}"
        qos = item.get("status", {}).get("qosClass", "")
        ids = {
            status["name"]: status.get("containerID", "").split("://")[-1]
            for status in item.get("status", {}).get("containerStatuses", [])
        }
        totals = {
            "requests": {"cpu": 0.0, "memory": 0.0},
            "limits": {"cpu": 0.0, "memory": 0.0},
        }
        for container in item["spec"]["containers"]:
            resources = amounts(container.get("resources", {}))
            for kind, values in resources.items():
                for resource, value in values.items():
                    totals[kind][resource] += value
            if ids.get(container["name"]):
                found[ids[container["name"]]] = {
                    "name": f"{name}/{container['name']}",
                    "qos": qos,
                    **resources,
                }
        found[item["metadata"]["uid"]] = {"name": name, "qos": qos, **totals}
    return found


def nodes(kubeconfig):
    """Each node's allocatable CPU, in cores, and memory, in bytes."""
    if not kubeconfig:
        return {}
    return {
        item["metadata"]["name"]: amounts({"requests": item["status"]["allocatable"]})[
            "requests"
        ]
        for item in kubectl(kubeconfig, "get", "nodes")["items"]
    }


def cgroup(path):
    """A cgroup's memory and CPU counters."""
    with open(f"{path}/memory.stat") as f:
        stat = {key: int(value) for key, value in (line.split() for line in f)}
    with open(f"{path}/memory.current") as f:
        current = int(f.read())
    with open(f"{path}/cpu.stat") as f:
        usage = next(
            int(line.split()[1]) for line in f if line.startswith("usage_usec")
        )
    weight = None
    if os.path.exists(f"{path}/cpu.weight"):
        with open(f"{path}/cpu.weight") as f:
            weight = int(f.read())
    return {
        "current": current,
        "weight": weight,
        "working_set": current - stat["inactive_file"],
        "anon": stat["anon"],
        "file": stat["file"],
        "shmem": stat["shmem"],
        "usage_usec": usage,
    }


def cgroups(docker):
    """The cgroups to sample: K3s's service, each named Docker container, and each pod by UID."""
    paths = {}
    if os.path.isdir(f"{CGROUP}/system.slice/k3s.service"):
        paths["k3s.service"] = f"{CGROUP}/system.slice/k3s.service"
    for name, container in docker.items():
        if os.path.isdir(f"{CGROUP}/system.slice/docker-{container}.scope"):
            paths[f"docker {name}"] = f"{CGROUP}/system.slice/docker-{container}.scope"
    for root in ("kubepods.slice", "kubepods"):
        top = f"{CGROUP}/{root}"
        if not os.path.isdir(top):
            continue
        paths["all pods"] = top
        for directory, subdirectories, _ in os.walk(top):
            match = POD.search(os.path.basename(directory))
            if match:
                uid = match[1].replace("_", "-")
                paths[f"pod {uid}"] = directory
                for child in subdirectories:
                    container = CONTAINER.fullmatch(child)
                    if container:
                        paths[f"container {uid} {container[1]}"] = (
                            f"{directory}/{child}"
                        )
                subdirectories.clear()
    return paths


def processes():
    """Each process's command name, proportional and resident set sizes, and CPU ticks."""
    found = {}
    for pid in os.listdir("/proc"):
        if not pid.isdigit() or int(pid) == os.getpid():
            continue
        try:
            with open(f"/proc/{pid}/comm") as f:
                comm = f.read().strip()
            with open(f"/proc/{pid}/stat") as f:
                fields = f.read().rsplit(")", 1)[1].split()
            sizes = {}
            with open(f"/proc/{pid}/smaps_rollup") as f:
                for line in f:
                    parts = line.split()
                    if parts[0] in ("Rss:", "Pss:"):
                        sizes[parts[0][:-1].lower()] = int(parts[1]) * 1024
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            continue
        found[pid] = {"comm": comm, "ticks": int(fields[11]) + int(fields[12]), **sizes}
    return found


def snapshot(docker):
    """The host's, each sampled cgroup's, and each process's counters, now."""
    with open("/proc/meminfo") as f:
        meminfo = {line.split(":")[0]: int(line.split()[1]) * 1024 for line in f}
    with open("/proc/stat") as f:
        cpu = [int(x) for x in f.readline().split()[1:9]]
    groups = {}
    for label, path in cgroups(docker).items():
        try:
            groups[label] = cgroup(path)
        except FileNotFoundError:
            continue
    return {
        "time": time.monotonic(),
        "used": meminfo["MemTotal"] - meminfo["MemAvailable"],
        "shmem": meminfo["Shmem"],
        "cpu_total": sum(cpu),
        "cpu_idle": cpu[3] + cpu[4],
        "cgroups": groups,
        "processes": processes(),
    }


def summarize(snapshots, known):
    """Medians and spreads of memory, per snapshot, and CPU, per interval between snapshots."""
    cpus = os.cpu_count()
    windows = list(itertools.pairwise(snapshots))
    summary = {
        "host": {
            "used_mib": spread([s["used"] / MIB for s in snapshots]),
            "shmem_mib": spread([s["shmem"] / MIB for s in snapshots]),
            "busy_cores": spread(
                [
                    cpus
                    * (
                        1
                        - (b["cpu_idle"] - a["cpu_idle"])
                        / (b["cpu_total"] - a["cpu_total"])
                    )
                    for a, b in windows
                ]
            ),
        },
        "cgroups": {},
        "containers": {},
        "commands": {},
    }
    for label in sorted({label for s in snapshots for label in s["cgroups"]}):
        present = [s["cgroups"][label] for s in snapshots if label in s["cgroups"]]
        counted = [
            (a["cgroups"][label], b["cgroups"][label], b["time"] - a["time"])
            for a, b in windows
            if label in a["cgroups"] and label in b["cgroups"]
        ]
        stats = {
            "working_set_mib": spread([c["working_set"] / MIB for c in present]),
            "anon_mib": spread([c["anon"] / MIB for c in present]),
            "cores": spread(
                [(b["usage_usec"] - a["usage_usec"]) / 1e6 / t for a, b, t in counted]
            ),
            "cpu_weight": present[-1]["weight"],
            "cpu_seconds": sum(
                (b["usage_usec"] - a["usage_usec"]) / 1e6 for a, b, _ in counted
            ),
        }
        kind, _, rest = label.partition(" ")
        uid, _, container = rest.partition(" ")
        key = container or uid
        if key in known:
            stats.update({k: known[key][k] for k in ("qos", "requests", "limits")})
        if kind == "container":
            pod = known[uid]["name"] if uid in known else f"pod {uid}"
            name = known[key]["name"] if key in known else f"{pod}/(sandbox or exited)"
            summary["containers"][name] = stats
        else:
            summary["cgroups"][known[key]["name"] if key in known else label] = stats
    for comm in sorted(
        {p["comm"] for s in snapshots for p in s["processes"].values() if "pss" in p}
    ):
        pss = [
            sum(p.get("pss", 0) for p in s["processes"].values() if p["comm"] == comm)
            / MIB
            for s in snapshots
        ]
        rss = [
            sum(p.get("rss", 0) for p in s["processes"].values() if p["comm"] == comm)
            / MIB
            for s in snapshots
        ]
        cores = [
            sum(
                (p["ticks"] - a["processes"][pid]["ticks"]) / CLOCK_TICKS
                for pid, p in b["processes"].items()
                if p["comm"] == comm and pid in a["processes"]
            )
            / (b["time"] - a["time"])
            for a, b in windows
        ]
        summary["commands"][comm] = {
            "count": max(
                sum(1 for p in s["processes"].values() if p["comm"] == comm)
                for s in snapshots
            ),
            "pss_mib": spread(pss),
            "rss_mib": spread(rss),
            "cores": spread(cores),
        }
    return summary


class Load:
    """Chat completions sent `concurrency` at a time, each checked for a non-empty answer.

    Args:
        url: The OpenAI-compatible base URL, ending in `/v1`.
        key: The bearer key.
        model: The model each request names.
        max_tokens: Each answer's token cap.
        ca: A CA file to verify the URL's certificate with, or None.
        insecure: Skip certificate verification.
    """

    def __init__(self, url, key, model, max_tokens, ca, insecure):
        self.request = {
            "url": f"{url}/chat/completions",
            "headers": {
                "Authorization": f"Bearer {key}",
                "Content-Type": "application/json",
            },
            "data": json.dumps(
                {
                    "model": model,
                    "max_tokens": max_tokens,
                    "messages": [
                        {
                            "role": "user",
                            "content": "Name three fruits that grow on trees.",
                        }
                    ],
                }
            ).encode(),
        }
        self.context = ssl.create_default_context(cafile=ca)
        if insecure:
            self.context.check_hostname = False
            self.context.verify_mode = ssl.CERT_NONE
        self.results = []
        self.lock = threading.Lock()

    def once(self):
        """Send one request; record when it ended, its latency, and its answer's tokens or error."""
        start = time.monotonic()
        try:
            request = urllib.request.Request(method="POST", **self.request)
            with urllib.request.urlopen(
                request, timeout=600, context=self.context
            ) as response:
                body = json.load(response)
            tokens = body["usage"]["completion_tokens"]
            message = body["choices"][0]["message"]
            error = (
                None
                if tokens > 0
                and (message.get("content") or message.get("reasoning_content"))
                else "empty answer"
            )
        except urllib.error.HTTPError as e:
            tokens, error = (
                0,
                f"HTTP {e.code}: {e.read()[:300].decode(errors='replace')}",
            )
        except (urllib.error.URLError, OSError, KeyError, IndexError, ValueError) as e:
            tokens, error = 0, f"{type(e).__name__}: {e}"[:300]
        end = time.monotonic()
        with self.lock:
            self.results.append(
                {"end": end, "seconds": end - start, "tokens": tokens, "error": error}
            )
        return error is None

    def run(self, concurrency, stop=None, count=None):
        """Send requests from `concurrency` threads until `stop` is set, or `count` in all."""
        remaining = [count]

        def worker():
            while not (stop and stop.is_set()):
                if count is not None:
                    with self.lock:
                        if remaining[0] == 0:
                            return
                        remaining[0] -= 1
                self.once()

        threads = [threading.Thread(target=worker) for _ in range(concurrency)]
        for thread in threads:
            thread.start()
        return threads


def load_args(parser, required):
    """Add the flags `Load` takes to `parser`, required for a command that always sends requests."""
    parser.add_argument("--url", required=required)
    parser.add_argument("--key", required=required)
    parser.add_argument("--model", required=required)
    parser.add_argument("--max-tokens", type=int, default=32)
    parser.add_argument("--ca")
    parser.add_argument("--insecure", action="store_true")


def measure(args):
    docker = dict(pair.split("=", 1) for pair in args.docker)
    known = pods(args.kubeconfig)
    load, stop, threads = None, threading.Event(), []
    if args.url:
        load = Load(
            args.url, args.key, args.model, args.max_tokens, args.ca, args.insecure
        )
        threads = load.run(args.concurrency, stop=stop)
        time.sleep(args.ramp)
    snapshots = []
    start = time.monotonic()
    while True:
        snapshots.append(snapshot(docker))
        elapsed = time.monotonic() - start
        if elapsed >= args.seconds:
            break
        time.sleep(max(0.0, args.interval * len(snapshots) - elapsed))
    stop.set()
    for thread in threads:
        thread.join()
    known.update(pods(args.kubeconfig))
    result = {
        "label": args.label,
        "seconds": args.seconds,
        "interval": args.interval,
        "nodes": nodes(args.kubeconfig),
        "summary": summarize(snapshots, known),
    }
    if load:
        inside = [
            r
            for r in load.results
            if snapshots[0]["time"] <= r["end"] <= snapshots[-1]["time"]
        ]
        good = [r for r in inside if r["error"] is None]
        window = snapshots[-1]["time"] - snapshots[0]["time"]
        result["load"] = {
            "concurrency": args.concurrency,
            "max_tokens": args.max_tokens,
            "window_seconds": window,
            "completed": len(good),
            "failed": sum(1 for r in load.results if r["error"]),
            "errors": sorted({r["error"] for r in load.results if r["error"]})[:5],
            "requests_per_second": len(good) / window,
            "tokens_per_second": sum(r["tokens"] for r in good) / window,
            "latency_seconds": spread([r["seconds"] for r in good]),
        }
    with open(args.out, "w") as f:
        json.dump(result, f, indent=1)
    if load and (result["load"]["failed"] or not result["load"]["completed"]):
        raise SystemExit(
            f"{result['load']['failed']} requests failed, {result['load']['completed']} completed: {result['load']['errors']}"
        )


def warm(args):
    load = Load(args.url, args.key, args.model, args.max_tokens, args.ca, args.insecure)
    for thread in load.run(args.concurrency, count=args.requests):
        thread.join()
    failed = [r["error"] for r in load.results if r["error"]]
    print(f"warm-up: {len(load.results) - len(failed)} of {len(load.results)} answered")
    if failed:
        raise SystemExit(f"warm-up failed: {failed[:3]}")


def first_answer(args):
    load = Load(args.url, args.key, args.model, args.max_tokens, args.ca, args.insecure)
    while not load.once():
        if time.time() - args.since > args.timeout:
            raise SystemExit(
                f"no answer within {args.timeout} s: {load.results[-1]['error']}"
            )
        time.sleep(0.5)
    print(f"{time.time() - args.since:.1f}")


def disk(args):
    result = {"label": args.label, "paths": {}, "detail": {}, "images": []}
    counted, detail = list(args.path), list(args.detail)
    if args.k3s:
        counted += [
            "/var/lib/rancher/k3s",
            "/var/lib/kubelet",
            "/etc/rancher",
            "/usr/local/bin/k3s",
        ]
        detail += [
            f"/var/lib/rancher/k3s/{d}"
            for d in (
                "data",
                "agent/containerd",
                "agent/images",
                "server/db",
                "storage",
            )
        ]
    for key, paths in (("paths", counted), ("detail", detail)):
        for path in paths:
            if os.path.exists(path):
                out = subprocess.run(
                    ["du", "-sB1", "-x", path],
                    check=True,
                    capture_output=True,
                    text=True,
                ).stdout
                result[key][path] = int(out.split()[0]) / MIB
    present = [path for path in counted if os.path.exists(path)]
    if present:
        # One du over every counted path counts each inode once, such as a volume the kubelet bind-mounts into a pod.
        out = subprocess.run(
            ["du", "-scB1", "-x", *present], check=True, capture_output=True, text=True
        ).stdout
        result["total"] = int(out.splitlines()[-1].split()[0]) / MIB
    if args.k3s:
        out = subprocess.run(
            ["k3s", "crictl", "images", "-o", "json"],
            check=True,
            capture_output=True,
            text=True,
        ).stdout
        for image in json.loads(out)["images"]:
            name = (image["repoTags"] or image["repoDigests"])[0]
            result["images"].append(
                {"name": name, "mib": int(image["size"]) / MIB, "source": "k3s"}
            )
    for image in args.docker_image:
        out = subprocess.run(
            ["docker", "image", "inspect", "-f", "{{.Size}}", image],
            check=True,
            capture_output=True,
            text=True,
        ).stdout
        result["images"].append(
            {"name": image, "mib": int(out) / MIB, "source": "docker"}
        )
    with open(args.out, "w") as f:
        json.dump(result, f, indent=1)


def scenario(args):
    """Drop the page cache, warm up with --url, wait idle, then measure idle, under load, and on disk."""
    subprocess.run(["sync"], check=True)
    with open("/proc/sys/vm/drop_caches", "w") as f:
        f.write("3")
    if args.url:
        warm(args)
    print(
        f"{args.label}: idle for {args.idle:g} s, then {args.seconds:g} s idle and {args.load_seconds:g} s under load",
        flush=True,
    )
    time.sleep(args.idle)
    measure(
        argparse.Namespace(
            **{**vars(args), "url": None, "out": f"{args.dir}/{args.label}-idle.json"}
        )
    )
    if args.url:
        measure(
            argparse.Namespace(
                **{
                    **vars(args),
                    "seconds": args.load_seconds,
                    "out": f"{args.dir}/{args.label}-load.json",
                }
            )
        )
    if args.path or args.k3s or args.docker_image:
        disk(
            argparse.Namespace(
                **{**vars(args), "out": f"{args.dir}/{args.label}-disk.json"}
            )
        )


def resize(args):
    """Resize one container of a Deployment's pod in place, and record what the kubelet did.

    Polls the pod until its container reports the new resources, or until `--timeout`, and
    records the time, the resize conditions, the restart count before and after, and the
    container's cgroup settings after.
    """
    deployment = kubectl(
        args.kubeconfig, "-n", args.namespace, "get", "deploy", args.deployment
    )
    labels = ",".join(
        f"{k}={v}" for k, v in deployment["spec"]["selector"]["matchLabels"].items()
    )
    pod = next(
        p
        for p in kubectl(
            args.kubeconfig, "-n", args.namespace, "get", "pods", "-l", labels
        )["items"]
        if p["status"].get("phase") == "Running"
        and "deletionTimestamp" not in p["metadata"]
    )
    name = pod["metadata"]["name"]
    wanted = {
        kind: dict(pair.split("=", 1) for pair in values.split(","))
        for kind, values in (("requests", args.requests), ("limits", args.limits))
        if values
    }
    before = next(
        c for c in pod["status"]["containerStatuses"] if c["name"] == args.container
    )
    record = {
        "case": args.case,
        "pod": f"{args.namespace}/{name}",
        "container": args.container,
        "qos": pod["status"].get("qosClass"),
        "before": before.get("resources"),
        "patch": wanted,
        "restarts_before": before["restartCount"],
    }
    patch = {"spec": {"containers": [{"name": args.container, "resources": wanted}]}}
    start = time.monotonic()
    sent = subprocess.run(
        [
            "kubectl",
            "-n",
            args.namespace,
            "patch",
            "pod",
            name,
            "--subresource",
            "resize",
            "-p",
            json.dumps(patch),
        ],
        env={**os.environ, "KUBECONFIG": args.kubeconfig},
        check=False,
        capture_output=True,
        text=True,
    )
    record["accepted"] = sent.returncode == 0
    record["answer"] = (sent.stdout + sent.stderr).strip()[:400]
    conditions = []
    while record["accepted"]:
        current = kubectl(args.kubeconfig, "-n", args.namespace, "get", "pod", name)
        status = next(
            c
            for c in current["status"]["containerStatuses"]
            if c["name"] == args.container
        )
        conditions = [
            {k: c.get(k) for k in ("type", "reason", "message")}
            for c in current["status"].get("conditions", [])
            if c["type"] in ("PodResizePending", "PodResizeInProgress")
        ]
        applied = amounts(status.get("resources", {}))
        target = amounts(wanted)
        done = all(
            target[kind][r] == applied[kind].get(r)
            for kind in target
            for r in target[kind]
        )
        if (done and not conditions) or time.monotonic() - start > args.timeout:
            record["applied"] = done and not conditions
            record["after"] = status.get("resources")
            record["restarts_after"] = status["restartCount"]
            record["seconds"] = time.monotonic() - start
            break
        time.sleep(0.25)
    record["conditions"] = conditions
    container = before["containerID"].split("://")[-1]
    for directory, subdirectories, _ in os.walk(CGROUP):
        if container in os.path.basename(directory):
            for setting in ("cpu.weight", "cpu.max", "memory.max", "memory.min"):
                with open(f"{directory}/{setting}") as f:
                    record[setting] = f.read().strip()
            break
    results = []
    if os.path.exists(args.out):
        with open(args.out) as f:
            results = json.load(f)
    with open(args.out, "w") as f:
        json.dump([*results, record], f, indent=1)
    print(json.dumps(record, indent=1))


SCENARIOS = [
    ("runner", "0. Runner idle, before any scenario"),
    ("baseline", "1. Lemonade alone, in Docker"),
    ("k3s", "2. K3s alone, with l8s install's flags"),
    ("defaults", "3. K3s + Lemonnetes defaults"),
    ("tools", "4. + shared tools"),
    ("monitoring", "5. + monitoring"),
    ("vpa", "6. + VPA's recommender, recommendations only"),
]


def report(args):
    """Print one ::notice per scenario and one for the method, and write the step summary's tables."""

    def read(name):
        path = f"{args.dir}/{name}.json"
        if not os.path.exists(path):
            return None
        with open(path) as f:
            return json.load(f)

    def fmt(s, digits=1):
        if not s:
            return "n/a"
        return f"{s['median']:,.{digits}f} ({s['min']:,.{digits}f}–{s['max']:,.{digits}f}, n = {s['n']})"

    environment = read("environment") or {}
    runner = read("runner-idle")
    timing = read("timing") or {}
    notices = []
    parameters = ["| Parameter | Value |", "| --- | --- |"]
    parameters += [
        f"| {key} | {value} |" for key, value in [*environment.items(), *timing.items()]
    ]
    lines = []
    rows = []
    previous_images = set()
    for key, title in SCENARIOS:
        idle, busy, used = read(f"{key}-idle"), read(f"{key}-load"), read(f"{key}-disk")
        if not idle:
            continue
        host = idle["summary"]["host"]
        message = [f"Host memory in use, idle: {fmt(host['used_mib'])} MiB"]
        if runner and key != "runner":
            message[-1] += (
                f"; +{host['used_mib']['median'] - runner['summary']['host']['used_mib']['median']:,.1f} MiB over runner idle (derived)"
            )
        message.append(f"Host CPU busy, idle: {fmt(host['busy_cores'], 3)} cores")
        if runner and key != "runner":
            message[-1] += (
                f"; +{host['busy_cores']['median'] - runner['summary']['host']['busy_cores']['median']:.3f} over runner idle (derived)"
            )
        groups = idle["summary"]["cgroups"]
        for name in ("k3s.service", "all pods", "docker lemonade"):
            if name in groups:
                message.append(
                    f"{name}: working set {groups[name]['working_set_mib']['median']:,.1f} MiB, "
                    f"anon {groups[name]['anon_mib']['median']:,.1f} MiB, CPU {groups[name]['cores']['median']:.3f} cores (medians)"
                )
        commands = idle["summary"]["commands"]
        top = sorted(commands.items(), key=lambda kv: -kv[1]["pss_mib"]["median"])[:6]
        message.append(
            "Top PSS, idle: "
            + ", ".join(f"{c} {v['pss_mib']['median']:,.1f}" for c, v in top)
            + " MiB"
        )
        top = sorted(commands.items(), key=lambda kv: -kv[1]["cores"]["median"])[:4]
        message.append(
            "Top CPU, idle: "
            + ", ".join(f"{c} {v['cores']['median']:.3f}" for c, v in top)
            + " cores"
        )
        if busy:
            load = busy["load"]
            message.append(
                f"Load ({load['concurrency']} at once, max_tokens {load['max_tokens']}, {load['window_seconds']:.0f} s): "
                f"host CPU {fmt(busy['summary']['host']['busy_cores'], 2)} cores, {load['completed']} answers, "
                f"{load['requests_per_second']:.2f} req/s, {load['tokens_per_second']:.1f} tok/s, latency {fmt(load['latency_seconds'], 2)} s"
            )
            gateway = next(
                (
                    v
                    for n, v in busy["summary"]["cgroups"].items()
                    if n.startswith("lemonade/lemonade-gateway-")
                ),
                None,
            )
            if gateway and load["completed"]:
                message.append(
                    f"Gateway under load: working set {fmt(gateway['working_set_mib'])} MiB, CPU {fmt(gateway['cores'], 4)} cores, "
                    f"{gateway['cpu_seconds'] / load['completed'] * 1000:.2f} ms CPU per answer (derived)"
                )
        if used:
            images = {i["name"]: i["mib"] for i in used["images"]}
            added = sorted(set(images) - previous_images)
            previous_images |= set(images)
            if "total" in used:
                message.append(
                    f"Disk, each file once across the counted paths: {used['total']:,.1f} MiB"
                )
            message.append(
                "Disk: "
                + ", ".join(
                    f"{p} {m:,.1f} MiB"
                    for p, m in [*used["paths"].items(), *used["detail"].items()]
                )
            )
            if added:
                message.append(
                    f"Images new in this scenario ({len(added)}, {sum(images[i] for i in added):,.1f} MiB as the runtime reports): "
                    + ", ".join(added)
                )
        containers = idle["summary"].get("containers", {})
        loaded_containers = busy["summary"].get("containers", {}) if busy else {}
        reserved = {n: v for n, v in containers.items() if "requests" in v}
        if reserved:
            allocatable = {
                r: sum(node[r] for node in idle["nodes"].values())
                for r in ("cpu", "memory")
            }
            requested = {
                r: sum(v["requests"].get(r, 0) for v in reserved.values())
                for r in ("cpu", "memory")
            }
            message.append(
                f"Requests: CPU {requested['cpu']:.3f} of {allocatable['cpu']:.3f} allocatable cores, "
                f"memory {requested['memory'] / MIB:,.0f} of {allocatable['memory'] / MIB:,.0f} allocatable MiB"
            )
            for phase, data in (
                ("idle", containers),
                ("under load", loaded_containers),
            ):
                if not data:
                    continue
                unused_cpu = sum(
                    max(
                        0.0,
                        v["requests"].get("cpu", 0)
                        - (
                            data[n]["cores"]["median"]
                            if n in data and data[n]["cores"]
                            else 0
                        ),
                    )
                    for n, v in reserved.items()
                )
                unused_memory = sum(
                    max(
                        0.0,
                        v["requests"].get("memory", 0)
                        - (
                            data[n]["working_set_mib"]["median"] * MIB
                            if n in data
                            else 0
                        ),
                    )
                    for n, v in reserved.items()
                )
                message.append(
                    f"Reserved but unused, {phase} (sum over containers of request minus median use, derived): "
                    f"{unused_cpu:.3f} cores, {unused_memory / MIB:,.0f} MiB"
                )
            lines += [
                f"### {title}, reserved against used, per container",
                "",
                "| container | QoS | requests CPU / MiB | limits CPU / MiB | working set idle, MiB | working set under load, MiB | CPU idle | CPU under load | memory request ÷ peak working set |",
                "| --- | --- | --- | --- | --- | --- | --- | --- | --- |",
            ]
            ratios = []
            for n, v in sorted(reserved.items()):
                peak = max(
                    d[n]["working_set_mib"]["max"]
                    for d in (containers, loaded_containers)
                    if n in d
                )
                ratio = v["requests"].get("memory", 0) / MIB / peak if peak else 0
                ratios.append((ratio, n, v["requests"].get("memory", 0) / MIB, peak))
                memory = {
                    kind: f"{v[kind]['memory'] / MIB:g}" if "memory" in v[kind] else "–"
                    for kind in ("requests", "limits")
                }
                load_ws = (
                    fmt(loaded_containers[n]["working_set_mib"])
                    if n in loaded_containers
                    else "n/a"
                )
                load_cpu = (
                    fmt(loaded_containers[n]["cores"], 4)
                    if n in loaded_containers
                    else "n/a"
                )
                lines.append(
                    f"| {n} | {v['qos']} | {v['requests'].get('cpu', '–')} / {memory['requests']} | "
                    f"{v['limits'].get('cpu', '–')} / {memory['limits']} | {fmt(v['working_set_mib'])} | {load_ws} | "
                    f"{fmt(v['cores'], 4)} | {load_cpu} | {ratio:.1f} |"
                )
            lines.append("")
            message.append(
                "Memory request ÷ peak working set, highest: "
                + "; ".join(
                    f"{n} {r:,.0f} MiB ÷ {w:,.1f} MiB = {q:.1f}x"
                    for q, n, r, w in sorted(ratios, reverse=True)[:3]
                    if q > 0
                )
            )
        if key == "vpa" and read("vpa"):
            lines += [
                "### VPA's recommendations (updateMode Off)",
                "",
                "| VPA target | container | target CPU / memory | lower bound | upper bound |",
                "| --- | --- | --- | --- | --- |",
            ]
            for item in read("vpa")["items"]:
                target = f"{item['metadata']['namespace']}/{item['spec']['targetRef']['name']}"
                recommendation = item.get("status", {}).get("recommendation", {})
                for r in recommendation.get("containerRecommendations", []):
                    lines.append(
                        f"| {target} | {r['containerName']} | {r['target'].get('cpu')} / {r['target'].get('memory')} | "
                        f"{r['lowerBound'].get('cpu')} / {r['lowerBound'].get('memory')} | "
                        f"{r['upperBound'].get('cpu')} / {r['upperBound'].get('memory')} |"
                    )
                    if target in ("lemonade/lemonade", "lemonade/lemonade-gateway"):
                        message.append(
                            f"VPA target for {target}/{r['containerName']}: "
                            f"{r['target'].get('cpu')} CPU, {r['target'].get('memory')} memory"
                        )
            lines.append("")
        notices.append((f"Run {args.run}: {title}", message))
        loaded = (
            f"{busy['summary']['host']['busy_cores']['median']:.2f}" if busy else "n/a"
        )
        stored = "n/a"
        if used:
            stored = f"{used.get('total', sum(used['paths'].values())) + sum(i['mib'] for i in used['images'] if i['source'] == 'docker'):,.1f}"
        rows.append(
            f"| {title} | {host['used_mib']['median']:,.1f} | {host['busy_cores']['median']:.3f} | {loaded} | {stored} |"
        )
        for phase, data in (("idle", idle), ("load", busy)):
            if not data:
                continue
            lines += [f"### {title}, {phase}", ""]
            lines += [
                "| cgroup | QoS | requests CPU / memory | cpu.weight | working set MiB | anon MiB | CPU cores |",
                "| --- | --- | --- | --- | --- | --- | --- |",
            ]
            for name, v in sorted(
                data["summary"]["cgroups"].items(),
                key=lambda kv: -kv[1]["working_set_mib"]["median"],
            ):
                requested = (
                    f"{v['requests']['cpu']:g} / {v['requests']['memory'] / MIB:g} MiB"
                    if "requests" in v
                    else ""
                )
                lines.append(
                    f"| {name} | {v.get('qos', '')} | {requested} | {v['cpu_weight']} | {fmt(v['working_set_mib'])} | {fmt(v['anon_mib'])} | {fmt(v['cores'], 4)} |"
                )
            lines += [
                "",
                "| command | processes | PSS MiB | RSS MiB | CPU cores |",
                "| --- | --- | --- | --- | --- |",
            ]
            for comm, v in sorted(
                data["summary"]["commands"].items(),
                key=lambda kv: -kv[1]["pss_mib"]["median"],
            )[:25]:
                lines.append(
                    f"| {comm} | {v['count']} | {fmt(v['pss_mib'])} | {fmt(v['rss_mib'])} | {fmt(v['cores'], 4)} |"
                )
            lines.append("")
        if used:
            lines += [
                f"### {title}, disk",
                "",
                "| path or image | MiB |",
                "| --- | --- |",
            ]
            lines += [f"| {p} | {m:,.1f} |" for p, m in used["paths"].items()]
            lines += [
                f"| {p} (within the above) | {m:,.1f} |"
                for p, m in used["detail"].items()
            ]
            lines += [
                f"| image {i['name']} ({i['source']}) | {i['mib']:,.1f} |"
                for i in used["images"]
            ]
            lines.append("")
    table = [
        "| Scenario | host memory in use, idle, MiB | host CPU idle, cores | host CPU under load, cores | disk, MiB |",
        "| --- | --- | --- | --- | --- |",
        *rows,
    ]
    with open(args.summary, "a") as f:
        f.write(
            "\n".join(
                [
                    f"## Footprint, run {args.run}",
                    "",
                    *table,
                    "",
                    *parameters,
                    "",
                    *lines,
                ]
            )
            + "\n"
        )
    resizes = read("resize") or []
    if resizes:
        message = []
        lines += [
            "### In-place resize",
            "",
            "| case | pod/container | QoS | patch | accepted | applied | seconds | restarts before → after | conditions | memory.max | cpu.weight |",
            "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
        ]
        for r in resizes:
            reasons = (
                ", ".join(
                    f"{c['type']} {c.get('reason') or ''} {c.get('message') or ''}".strip()
                    for c in r["conditions"]
                )
                or "none"
            )
            seconds = f"{r['seconds']:.2f}" if "seconds" in r else "n/a"
            restarts = f"{r['restarts_before']} → {r.get('restarts_after', 'n/a')}"
            lines.append(
                f"| {r['case']} | {r['pod']}/{r['container']} | {r['qos']} | {json.dumps(r['patch'])} | "
                f"{r['accepted']} | {r.get('applied')} | {seconds} | {restarts} | {reasons} | "
                f"{r.get('memory.max')} | {r.get('cpu.weight')} |"
            )
            outcome = (
                f"applied {r.get('applied')} in {seconds} s"
                if r["accepted"]
                else f"refused: {r['answer'][:160]}"
            )
            message.append(
                f"{r['case']} ({r['qos']}): {outcome}; restarts {restarts}; conditions: {reasons[:160]}"
            )
        lines.append("")
        notices.append((f"Run {args.run}: in-place resize", message))
    method = [f"{key}: {value}" for key, value in environment.items()] + [
        f"{key}: {value}" for key, value in timing.items()
    ]
    notices.append((f"Run {args.run}: method and timing", method))
    for title, message in notices:
        body = "%0A".join(
            m.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
            for m in message
        )
        print(f"::notice title={title.replace(',', '%2C').replace(':', '%3A')}::{body}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)

    sample = commands.add_parser(
        "measure", help="sample for a while, under load with --url"
    )
    sample.add_argument("--label", required=True)
    sample.add_argument("--out", required=True)
    sample.add_argument("--seconds", type=float, required=True)
    sample.add_argument("--interval", type=float, default=10)
    sample.add_argument("--kubeconfig")
    sample.add_argument(
        "--docker", action="append", default=[], help="NAME=CONTAINER_ID to sample"
    )
    load_args(sample, required=False)
    sample.add_argument("--concurrency", type=int, default=4)
    sample.add_argument(
        "--ramp", type=float, default=10, help="seconds of load before sampling"
    )
    sample.set_defaults(handler=measure)

    warmup = commands.add_parser("warm", help="send requests until each has answered")
    load_args(warmup, required=True)
    warmup.add_argument("--requests", type=int, default=8)
    warmup.add_argument("--concurrency", type=int, default=4)
    warmup.set_defaults(handler=warm)

    answer = commands.add_parser(
        "first-answer",
        help="retry one request until it answers; print seconds since --since",
    )
    load_args(answer, required=True)
    answer.add_argument("--since", type=float, required=True, help="a Unix time")
    answer.add_argument("--timeout", type=float, default=1800)
    answer.set_defaults(handler=first_answer)

    change = commands.add_parser(
        "resize",
        help="resize a Deployment pod's container in place and record the outcome",
    )
    change.add_argument("--case", required=True)
    change.add_argument("--kubeconfig", required=True)
    change.add_argument("--namespace", required=True)
    change.add_argument("--deployment", required=True)
    change.add_argument("--container", required=True)
    change.add_argument("--requests", help="such as cpu=250m,memory=256Mi")
    change.add_argument("--limits", help="such as cpu=250m,memory=256Mi")
    change.add_argument("--timeout", type=float, default=60)
    change.add_argument("--out", required=True)
    change.set_defaults(handler=resize)

    usage = commands.add_parser(
        "disk", help="disk use of paths, K3s's images, and Docker images"
    )
    usage.add_argument("--label", required=True)
    usage.add_argument("--out", required=True)
    usage.add_argument(
        "--path", action="append", default=[], help="a path counted in the total"
    )
    usage.add_argument(
        "--detail",
        action="append",
        default=[],
        help="a path inside one counted, shown apart",
    )
    usage.add_argument(
        "--k3s", action="store_true", help="K3s's files, data, and images"
    )
    usage.add_argument("--docker-image", action="append", default=[])
    usage.set_defaults(handler=disk)

    whole = commands.add_parser(
        "scenario",
        help="warm up, wait, and measure idle, under load with --url, and on disk",
    )
    whole.add_argument("--label", required=True)
    whole.add_argument("--dir", required=True)
    whole.add_argument(
        "--idle", type=float, required=True, help="seconds idle before measuring"
    )
    whole.add_argument(
        "--seconds", type=float, required=True, help="seconds measured idle"
    )
    whole.add_argument(
        "--load-seconds", type=float, default=0, help="seconds measured under load"
    )
    whole.add_argument("--interval", type=float, default=10)
    whole.add_argument("--kubeconfig")
    whole.add_argument(
        "--docker", action="append", default=[], help="NAME=CONTAINER_ID to sample"
    )
    load_args(whole, required=False)
    whole.add_argument("--concurrency", type=int, default=4)
    whole.add_argument(
        "--ramp", type=float, default=10, help="seconds of load before sampling"
    )
    whole.add_argument("--requests", type=int, default=8, help="warm-up requests")
    whole.add_argument(
        "--path", action="append", default=[], help="a path counted in the total"
    )
    whole.add_argument(
        "--detail",
        action="append",
        default=[],
        help="a path inside one counted, shown apart",
    )
    whole.add_argument(
        "--k3s", action="store_true", help="K3s's files, data, and images"
    )
    whole.add_argument("--docker-image", action="append", default=[])
    whole.set_defaults(handler=scenario)

    summary = commands.add_parser(
        "report", help="print notices and append tables to the step summary"
    )
    summary.add_argument("--dir", required=True)
    summary.add_argument("--run", required=True)
    summary.add_argument("--summary", required=True)
    summary.set_defaults(handler=report)

    args = parser.parse_args()
    try:
        args.handler(args)
    except SystemExit as e:
        if isinstance(e.code, str):
            message = (
                e.code.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
            )
            print(
                f"::error title=footprint.py {args.command}::{message}",
                file=sys.stderr,
                flush=True,
            )
        raise


main()

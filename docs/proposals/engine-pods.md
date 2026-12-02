# Proposal: engines as their own pods

Status: on the [roadmap](../../ROADMAP.md#engines-as-their-own-pods-scaled-to-zero), not built.

## The problem

In the first release, one Lemonade pod holds the GPU, and every engine runs inside it as a process ([design.md](../design.md#an-engine-per-label-on-main)). Three things follow:

- **Labels sharing the pod trust each other against a compromised engine.** Engines share a uid, an environment, and sibling ports; one engine can read another's `/slots` or take over its port; and Lemonade's `api-key` opens every engine. [security.md](../security.md) states it.
- **Kubernetes can't place, stop, or scale an engine on its own.** Every engine loads when Lemonade does, and an idle engine holds its GTT.
- **An OOM kill in the pod ends every engine on the host.**

## The design

Each engine, a label and a model, becomes its own pod, which Kubernetes places by its GPU-memory request ([the ledger](gpu-memory-ledger.md)). The pods must share the GPU, and the device plugin used on the Strix Halo, AMD's, gives the GPU to one pod only, so a test decides between two designs: two Vulkan engines in separate restricted pods sharing the gfx1151 GPU through squat/generic-device-plugin, built from source, with a clean Trivy scan of the build by digest. The same test runs the two engine pods with `hostUsers: false`, and a ROCm pair, as separate results that don't decide it.

### If the GPU can be shared across pods: a Lemonade per engine pod

Each engine pod runs its own Lemonade with one engine. Separation between labels then rests on pod isolation, the same as for any two pods, and each engine gets its own Lemonade key. squat/generic-device-plugin also hands out `/dev/kvm` for [microVM agents](firecracker-agents.md#devkvm-for-the-pod), so Lemonnetes builds one plugin instead of two.

### If not: engine pods that load into a shared Lemonade

One Lemonade per GPU holds the device, as a DaemonSet per trust group ([several hosts](several-hosts.md#labels-only-an-admin-can-set)). Each engine is a small Deployment whose pod requests its GPU memory and runs a shell loop, an estimated 30 lines, in Lemonade's own image:

1. register the engine's per-label name with `"source": "local_path"` and the model file's path;
2. load it with its `ctx_size`, pinned;
3. report its status to an exec readiness probe, and register and load again if Lemonade restarts;
4. unload it in `preStop`.

Control joins each ready engine pod to the Lemonade on its host, and the gateway dials that Lemonade directly, with no extra hop. The shared Lemonade runs with `max_loaded_models: -1` and its own idle eviction off, requests no GPU memory itself, and requests and limits host memory as the sum of its engines' host memory, since the engines run in its container. The engine pods keep the GPU-memory requests. Labels in one trust group still share the Lemonade process in this design, so the trust problem above remains within a group.

### Scale to zero

KEDA, Kubernetes' event-driven autoscaler, reads the gateway's demand for each engine, running plus waiting requests, through its `metrics-api` trigger every 2 seconds, with `minReplicaCount: 0` and a cooldown of 300 seconds. A gauge of running requests alone would scale a busy engine to zero. [The queue's hold](queue-by-band.md#admission) covers the wait from zero: scheduling, then loading a model already on the host. KEDA is a documented, pinned prerequisite, like cert-manager; without it, engines stay at one replica.

### Engines nobody claims

A small reconciler in the gateway's process, an estimated 80 lines, reads each Lemonade's loaded models and unloads any engine that no pod claims, such as one whose pod died without running `preStop`. Ownership doesn't follow readiness, since an engine loads before its pod is ready, and readiness can blip while it serves: an engine is claimed while any pod of its Deployment exists on that host, ready or not, which starts before the pod loads anything. The reconciler unloads an engine only after no such pod has existed for a grace period. The shared Lemonade's own idle eviction is off, so nothing else unloads an orphan. A lease or owner on a Lemonade registration, an upstream request, would replace the reconciler.

## The evidence

On a Strix Halo (Ryzen AI Max+ 395, 128 GB), with Vulkan:

- **Load and unload are quick.** Lemonade loaded Qwen3-4B Q4_K_M in 2.8–3.4 s at an 8,192-token context and in 6,589 ms at its default context, and unloaded it in 2.1–2.2 s.
- **Engines in one Lemonade pod.** One Lemonade pod ran a separate engine per registered name once `max_loaded_models` was raised from its default of 1.
- **Each engine holds its own weights.** A second Qwen3-4B engine at 8,192 tokens added 3,645 MiB of GTT, and a second Qwen3-30B-A3B engine 18,412 MiB, so scaling idle engines to zero frees real memory.

Scaling from zero isn't measured, and the test of sharing the GPU across pods hasn't run. With a pod per engine, a compromised engine reaches another label's engine only by escaping its pod, not just its process.

## Open questions

- The GPU-sharing test's result, which picks the design.
- KEDA claims the cluster's only `external.metrics.k8s.io` APIService, which clashes with any other external-metrics server.
- KEDA's real delay from zero at a 2-second polling interval, against the hold.
- Whether Lemonade's CLI can address the Lemonade on its own host and pin a model, or the loop needs `curl`.
- Preemption ends streams in flight, honestly once [live cuts](live-cuts.md) land.

## What brings it in

Any of:

- a host whose engines don't all fit in its GPU's memory at once;
- a second host joining;
- a team whose labels mustn't trust each other against a compromised engine.

Later, a uid per engine in a user-namespaced Lemonade pod, a Lemonade feature, and a pod per label once a DRA driver shares one GPU between pods (for the Strix Halo, [ROCm/k8s-gpu-dra-driver issue 141](https://github.com/ROCm/k8s-gpu-dra-driver/issues/141)), each narrow the shared design further.

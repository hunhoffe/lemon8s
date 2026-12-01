# Research summary, December 2026

This collects the findings of eight research passes on lemon8s and Strix Halo, so the next steps are in one place. The work that came out of them is in this repository: the [threat model](../security/threat-model.md), the [client cookbook](../clients/README.md), the [Grafana dashboard](../playbooks/grafana-dashboard.md), the [host preflight](../playbooks/prepare-the-host.md), the opt-in egress NetworkPolicy, the [isolation, benchmark, and drill suites](../../tests/README.md), and the slim image in `deploy/image/`.

## Where lemon8s stands

**Toolkit comparison.** lemon8s has almost no direct competition. Nearly every Strix Halo project (kyuz0's toolboxes, Lemonade, Ollama, the vLLM ports) gets one person the most tokens per second from one box. The closest is LLMKube, whose gfx1151 support is Vulkan-only. Home-built Kubernetes setups run privileged pods. lemon8s leads on a locked-down pod, required API keys, SHA-256-pinned model files, and planned per-conversation labels. It lags on published benchmarks, vLLM, multi-node, Ingress, per-user keys, and help with host memory tuning.

**Demand signals from GitHub.**

- Sharing one box is unsafe today and logs show nothing: one Lemonade server leaked an app's system prompt to another app (lemonade-sdk/lemonade#3228), llama.cpp on gfx1151 returned other users' answers (ggml-org/llama.cpp#25992), and three llama.cpp processes on one GPU gave wrong outputs (ggml-org/llama.cpp#33302). This is the strongest case for lemon8s, and the isolation suite now reproduces all three.
- Containers often fall back to the CPU silently, in Lemonade, Ollama, and LLMKube alike.
- Linking 2 to 4 boxes is the most requested next step in every engine.
- New single-box engines (halogen, gufo) grew fast; halo-operator automates host memory setup and could be a partner. None combines hardened pods, auth, and multi-node.

**Community positioning.** Already covered: a K3s path, an attested Helm chart, the OpenAI-compatible API, and Prometheus metrics. Separable from core work: client configs (done), a Grafana dashboard (done), remote access through Tailscale, Flux and Argo CD examples, Proxmox and Talos guides, an idle-unload recipe, and listings after some Discord feedback. Left to core: SSO through Authelia or Authentik, and power-aware scheduling, which overlap with users, sessions, and placement in `control`.

## Design directions

**Self-tuning.** Not a controller that turns knobs while serving. The best backend depends on context length (Vulkan wins short contexts; tuned ROCm was about 3x faster at prompt processing near 130k tokens) and drifts with driver updates, so a short local benchmark followed by a suggested settings change gets most of the gain. On one box the problem is memory: which models stay loaded and how memory splits between models, context, and parallel requests. Routing a conversation back to the node that has it cached is cheap because `control` already tracks conversations. A Bayesian search over settings finds good ones in 15 to 30 trials but takes the box offline, so it belongs in a maintenance window. Since Strix Halo machines are nearly identical, an opt-in database of shared benchmark results (settings and speeds only) is the differentiator.

**Multi-box networking (USB4, RDMA).** Linking boxes runs models too big for one, but does not make them faster. USB4 between Strix Halo boxes does about 9 to 10 Gb/s per direction over TCP. Splitting a model that fits on one box costs 14 to 26% of generation speed with llama.cpp RPC. Real RDMA works with a 100 GbE RoCE card (about 50 Gb/s, 5 µs) or an out-of-tree USB4 RDMA driver (about 48 Gb/s, 7 µs); Soft-RoCE over USB4 is slower than TCP. Recommendation: a "capacity" mode first, with one Lemonade leader driving llama.cpp rpc-server workers on 1 to 3 other nodes, grouped with LeaderWorkerSet, on a second network through Multus. rpc-server has no authentication and NetworkPolicy does not cover Multus networks, so that link is its own trust zone. Beyond 4 boxes, scale with independent replicas.

**Packaging and Windows.** The release pipeline (OCI chart on ghcr.io with attestations) is ready but nothing is released. Cutting `0.1.0-alpha` is the cheapest win, then a one-command installer with pinned checksums. Skip .deb, .rpm, Nix, and custom OS images for now; look at Talos once multi-node exists. Windows is a client, not a server: Kubernetes there runs in WSL2, where the GPU is only `/dev/dxg`, so no pod can use the Strix Halo GPU. A single Windows box should use Lemonade's own installer.

## Security

**Kubernetes hardening audit.** The pod spec already meets Pod Security "restricted" and the CI supply chain is tight. Gaps, in order:

1. Egress was wide open: anyone with the app key could make Lemonade download things, and the pod could reach the LAN and the Kubernetes API. The opt-in egress NetworkPolicy in this branch closes it.
2. K3s is installed without secrets encryption or an audit log, so API keys sit in plaintext in its database.
3. llama.cpp binaries run from the models volume, which on K3s is a host folder any local user can write.
4. No default CPU or memory requests, so the pod is evicted first under memory pressure.

For multi-host, someone with write access to the namespace could fake an engine endpoint or a trust label; RDMA and USB4 traffic bypass NetworkPolicy and encryption.

**Image scan triage.** Lemonade v2026.48.3's image carries 198 HIGH and CRITICAL findings, all in `linux-libc-dev` (pulled in by `build-essential`), all with no fix released. `scan.yml` uses `--ignore-unfixed`, so it uploads none of them; keep that flag. The slim image in this branch drops the toolchain: 413 MB uncompressed and 103 MB compressed against 973 MB and 235 MB, with no HIGH or CRITICAL findings.

## Not yet verified

- The slim image needs one real run on a Strix Halo with `backend=vulkan` and `backend=rocm`.
- The host preflight passes against five fake hosts but has not run on a real Strix Halo.
- The egress NetworkPolicy has unit tests but has not run on a live cluster.
- The GPU leak classes show only on the GPU, so the isolation suite should run on the Strix Halo after every image or backend upgrade.

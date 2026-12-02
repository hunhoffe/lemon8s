# lemon8s threat model

This is what lemon8s protects, from whom, where the trust boundaries are, and which threats are handled, partly handled, or open. It covers the chart as of commit `b3824d4` with the Lemonade image it pins, `v2026.48.3`, and the planned design in `crates/` (`policy` and `control`): tagged conversations, a gateway with per-person keys, and 1 to 50 hosts behind one URL. Lemonade's behavior was read from its source at `lemonade-sdk/lemonade` `main` (`7cc0ef2`, 2026-11-30), so a claim about the pinned release is marked where it may differ.

The model and backend supply chain, and licenses, are in [model-supply-chain.md](model-supply-chain.md). Pod and cluster hardening (Pod Security, RBAC, NetworkPolicy details, CIS benchmark results) and the image's size and package set are reviewed separately; this document points at those areas rather than repeating them.

## What lemon8s promises

[SECURITY.md](../../.github/SECURITY.md) states the goal: each conversation stays private to the people, agents, and hosts allowed to see it. The playbook's [How safe is it?](../playbooks/lemonade-on-kubernetes.md#questions) states what holds today. This model tests both against an attacker, and the findings say where they don't hold yet.

## Assets

| Asset | Where it lives | Why it matters |
| --- | --- | --- |
| Conversation content: prompts, outputs, images, audio | In flight through the Service, `lemond`, and the backend subprocess; in llama.cpp's KV and prompt cache; in slot save files if enabled; in logs at debug level | The thing lemon8s exists to keep private |
| API keys: `api-key`, `admin-api-key`, and planned per-session keys | Kubernetes Secret, the pod's environment, every subprocess's environment, Prometheus's config Secret when the PodMonitor is on, planned `Session` objects (by SHA-256) | A key is the only identity today |
| Model weights and their integrity | PVC `lemonade-models`, under `/var/lib/lemonade` | A swapped or backdoored model changes every answer, and its parser runs on the GPU host |
| Backend binaries (llama.cpp and others) | Downloaded at runtime onto the same PVC | They see every prompt and run with GPU access |
| Lemonade's config | `config.json` on the PVC, defaults in a ConfigMap | Decides backends, arguments, and cloud provider URLs |
| Policy objects: `User`, `Session`, `Model`, `ModelDeployment` | Kubernetes API, etcd | Decide who may see which tag, and which engine may serve it |
| GPU, unified memory, and host | Strix Halo nodes | Shared by every tenant; memory is shared with the CPU |
| Availability | GPU time, memory, disk | One tenant can starve the rest |

## Actors

| Actor | Trust | Can do today |
| --- | --- | --- |
| Operator | Full: cluster-admin, holds the admin key | Everything |
| Key holder (person) | Partial: one shared `api-key` | Chat; with the pinned release also pull, load, unload, delete models, install backends, pass llama.cpp arguments, set cloud provider keys |
| Agent acting for a key holder | Less than its person: it reads untrusted text and can be prompt-injected | Whatever its key allows, including Lemonade's MCP management tools |
| Planned: person with a `Session` | Bounded by their `User`'s clearance | Sessions at labels within their clearance |
| Other workloads in the cluster | None | Reach the pod only if a NetworkPolicy admits them |
| Local users on a node | None, unless in the `render` group or root | Open the GPU directly; read the PVC's host path as root |
| Upstream publishers: Hugging Face uploaders, GitHub release publishers, the Lemonade image on ghcr.io | Trusted for what they publish, checked where pinned | Ship weights, binaries, and the image |
| Network attacker | None | Today, nothing outside the host; with more hosts, traffic between nodes |

## Trust boundaries

```mermaid
flowchart LR
  subgraph clients["Clients (untrusted input)"]
    app["App or agent with a key"]
  end
  subgraph node["Node (Strix Halo)"]
    kubelet["kubelet / port-forward"]
    subgraph pod["Pod: one UID, one container"]
      lemond["lemond (auth, routing)"]
      backend["Backend subprocess, such as llama-server"]
    end
    pvc[("PVC: models, backends, config")]
    gpu["GPU and unified memory"]
  end
  subgraph cp["Control plane"]
    api["Kubernetes API and etcd"]
    control["Planned: gateway with control"]
  end
  subgraph up["Internet"]
    hf["Hugging Face"]
    gh["GitHub releases"]
    cloud["Cloud LLM providers"]
  end
  app -- "B1: HTTP + bearer key, no TLS" --> kubelet --> lemond
  lemond -- "B2: localhost HTTP" --> backend
  backend -- "B3: device files" --> gpu
  lemond -- "B4: read/write" --> pvc
  backend -- "B4" --> pvc
  lemond -- "B5: egress, no policy" --> hf
  lemond -- "B5" --> gh
  lemond -- "B5" --> cloud
  control -- "B6: watch CRDs" --> api
  app -. "B7 (planned): gateway, per-session key" .-> control
```

- **B1, client to `lemond`.** Today the only way in is `kubectl port-forward` (authenticated by the Kubernetes API) or SSH to the host. The NetworkPolicy admits no pod. The bearer key is checked on every `/api/`, `/v0/`, `/v1/`, `/mcp`, and `/metrics` path; `/internal/` needs the admin key.
- **B2, `lemond` to backend.** The same container and the same UID. A backend that's compromised, for example through a model file that exploits its parser, holds everything `lemond` holds, including both keys from the environment it inherits.
- **B3, pod to GPU.** Through AMD's device plugin and the host's `render` group. Isolation between processes on the GPU is the driver's.
- **B4, pod to volume.** One read-write volume holds models, backend binaries, and config.
- **B5, pod to internet.** The NetworkPolicy has no egress rules, so the pod may reach any address, inside or outside the cluster.
- **B6, control to the API server.** `control`'s Role lets it list and watch the CRDs and delete `Session`s; it decides on metadata only.
- **B7, planned gateway.** Per-person keys, label checks before a prompt leaves the gateway, cuts on revocation.
- **Node to node (planned).** With more hosts, traffic between the gateway and engines crosses the network.

## Threats by STRIDE

Status: **Held** means a control in lemon8s or the pinned image handles it; **Partial** means it's handled for some paths; **Open** means nothing handles it yet; **Planned** means the design in `crates/` handles it once the gateway ships. IDs in the last column point to [Findings](#findings).

### Spoofing

| Threat | Status | Notes | Finding |
| --- | --- | --- | --- |
| Someone without a key calls the API | Held | 401 on API paths; e2e test `test_a_request_without_the_api_key_is_refused` | |
| A key holder acts as another person | Open | One shared key; nothing tells people apart | F4 |
| A stolen key is used after the person leaves | Partial | Rotating the Secret revokes everyone at once; planned `User` deletion revokes one person within `STALE_AFTER` (60 s), or 80 s while the API server doesn't answer | F4 |
| A key is guessed through timing | Open, low | `lemond` compares keys with `!=`, not in constant time; 48 random characters make it impractical over a network | F12 |
| A fake Hugging Face or GitHub answers a download | Held for declared models' weights; Open for backend binaries | TLS plus SHA-256 pins for declared GGUF files; backend archives from GitHub have no pin | F1 |

### Tampering

| Threat | Status | Notes | Finding |
| --- | --- | --- | --- |
| A model file changes on Hugging Face after it's pinned | Held at pod start | The init container refuses a role whose files or hashes differ | |
| A model file changes on the volume while the pod runs | Open | Checked only at pod start; the serving container can write the volume, and a key holder can pull again | F6 |
| A backend binary is replaced upstream or on the volume | Open | No pin; installed by any key holder; never rechecked | F1 |
| A key holder changes how a model runs | Open in the pinned release | The regular key can pass llama.cpp arguments; Lemonade `main` requires the admin key since #4211 | F2 |
| The chart or image is tampered with between release and install | Held for the chart | Releases are attested (`gh attestation verify`), and the image is pinned by digest | |
| Someone edits a `Session` to widen its label | Held (planned) | CEL rule `self == oldSelf` on `Session` | |

### Repudiation

| Threat | Status | Notes | Finding |
| --- | --- | --- | --- |
| A person denies a request, or a deletion of a model | Open | No per-person identity, and Lemonade's log doesn't record who | F4, F14 |
| An operator change to policy isn't attributable | Partial | Kubernetes audit logging, if the cluster turns it on; K3s doesn't by default | F14 |

### Information disclosure

| Threat | Status | Notes | Finding |
| --- | --- | --- | --- |
| One conversation's content reaches another through llama.cpp's cache | Open, documented | llama.cpp issue 27148; planned labels separate engines by label, not by person within a label | F5 |
| A key holder sends every prompt a model serves to a host they control | Open in the pinned release | llama.cpp arguments such as `--rpc`, with no egress policy | F2, F3 |
| A key holder saves another conversation's KV state and restores it | Open in the pinned release | `--slot-save-path` through llama.cpp arguments, then the slots action | F2 |
| A compromised backend reads both keys | Open | Subprocesses inherit `lemond`'s environment; same UID | F11 |
| Prometheus, or anyone who can read Secrets in its namespace, calls the API | Open, documented | The PodMonitor copies the `api-key` | F11 |
| Traffic between hosts is read on the network | Open (planned feature) | No TLS today; only matters once there's more than one host | F13 |
| GPU memory left by one process is read by the next | Unverified | LeftoverLocals (CVE-2023-4969) affected AMD GPUs; whether gfx1151 with the current driver clears local and VRAM-carveout memory isn't tested | F17 |
| A cloud provider key set by one tenant receives another tenant's prompts | Unverified | `POST /v1/cloud/auth` takes the regular key; if a cloud model is in use, others' requests go out under that key | F15 |

### Denial of service

| Threat | Status | Notes | Finding |
| --- | --- | --- | --- |
| A key holder unloads, deletes, or replaces models others use | Open | The regular key can do all three | F4 |
| A key holder loads a model or context that exhausts memory | Partial | A pod memory limit OOM-kills only this pod, which takes everyone down; no per-person quota | F16 |
| Downloads fill the host's disk | Open on K3s local-path | Size isn't enforced | F16 |
| The API server is down | Held (planned) | `control` stops deciding after `STALE_AFTER` rather than deciding from stale data | |

### Elevation of privilege

| Threat | Status | Notes | Finding |
| --- | --- | --- | --- |
| The pod escapes to the node | Held | Non-root, no capabilities, read-only root, seccomp RuntimeDefault, no service account token, Pod Security `restricted` | |
| The regular key reaches admin-only settings | Held | `/internal/` requires the admin key; e2e test `test_the_api_key_cannot_reach_lemonade_settings` | |
| A malicious model file runs code in the backend | Partial | Declared models are GGUF only, which holds no code; the parser is C++ and has had memory-safety bugs; the planned `Model` CRD accepts any recipe | F8 |
| A prompt-injected agent manages the server | Open | Lemonade's MCP gateway offers pull, delete, load, and install tools to the regular key | F9 |
| A person widens their own clearance | Held (planned) | Only those with RBAC on `User` can; `control`'s Role can't write `User` | |

## Findings

Ranked by what an attacker gains and how easily. F7 (model provenance) and F10 (licenses) are in [model-supply-chain.md](model-supply-chain.md). Each says what to do, and how to check it, ideally with an existing Lemonade test or a standard tool, so a fix comes with a test.

### High

**F1. Backend binaries are installed without a pin and can be installed by any key holder.** Lemonade's `backend_versions.json` pins SHA-256 only for some GitHub repositories (TheNoise, ryzenai-server, gufo, ROCm's ggml builds, and a few others). `ggml-org/llama.cpp` (Vulkan and CPU), `lemonade-sdk/llama.cpp` (ROCm), whisper.cpp, and stable-diffusion.cpp have no entry, and `require_pinned_hash` lets an empty hash through for GitHub. So the binary that sees every prompt rests on TLS and on a GitHub release asset not being replaced. The binary lands on the read-write volume, persists across restarts, and isn't checked again. *Do:* install the backend in the init container from a pinned archive with a SHA-256 in values, like models, and mount the backend directory read-only in the serving container; ask Lemonade to require a pin for GitHub assets too, and to prefer GitHub's immutable releases. *Check:* an e2e test that the serving container can't write Lemonade's backend directory (`bin` under its cache directory, `/var/lib/lemonade/.cache/lemonade/bin` with the chart's `HOME`), and that `/v1/install` from the regular key fails.

**F2. The pinned Lemonade lets the regular key pass llama.cpp arguments.** The playbook already says so. The arguments Lemonade reserves don't include `--rpc` (which sends the model's tensors and activations to another host, if the build has RPC), `--slot-save-path` (which writes KV state to disk, where any key holder can restore it into a slot), `--lora`, or `--chat-template-file`. Lemonade `main` closed this in #4211 (2026-11-24, after `v2026.48.3`): backend arguments now need the admin key. *Do:* move to the first Lemonade release with #4211. *Check:* port Lemonade's own `test/server_backend_args_auth.py` cases `test_regular_key_cannot_supply_load_arguments` and `test_regular_key_cannot_register_or_import_arguments` into `tests/e2e/`, against the pod.

**F3. The pod has no egress policy.** It can reach the internet, every Service in the cluster, the node's addresses, and the LAN. That is what turns F2, a compromised backend, or a prompt-injected `lemonade_web_search` into exfiltration. *Do:* once F1 and model pre-staging move downloads into the init container, deny all egress from the serving container except DNS; give the init container egress to Hugging Face and GitHub only, through an FQDN-aware policy (Cilium, Calico Enterprise) or an egress proxy. *Check:* an e2e test that `curl https://example.com` from the serving container fails, and Kubescape's NSA framework control for egress.

**F4. One shared key is one trust domain.** Already documented. Any key holder can unload, delete, or replace models others use, and nothing records who did. Planned `User` and `Session` fix identity, and labels fix which engine serves whom. Until the gateway ships, treat everyone with the key as one tenant, and say so in the README's Try it as well as the playbook. *Check:* when the gateway ships, a test per `Denial` variant (the `policy` crate's tests already cover the rules; the gateway needs an HTTP-level test that a session at `[finance]` can't reach a `[]` engine).

### Medium

**F5. Within a label, people share engines and their caches.** `policy::serves` requires an exact label match, so `[finance]` never shares with `[finance, legal]`. Two people cleared for `[finance]` do share one llama.cpp process, its prompt cache, and its slots, so issue 27148 and F2's slot path leak between them. That may be the intended meaning of a tag; if it isn't, an engine needs to serve one person, or the cache needs to be keyed by session. *Check:* a two-session e2e test that sends a long unique prefix from one and measures prompt-processing time from the other (a cache hit is much faster): the same timing test as llama.cpp issue 27148.

**F6. Pins are checked only at pod start.** The serving container can write the model files, a key holder can pull a declared model again, and an OOM restart of the container skips the check. *Do:* split the volume, or mount the model snapshot directories read-only in the serving container; with F2 fixed, also block the regular key's pull and delete for `user.*` models through the planned gateway. *Check:* an e2e test that writes to a declared model's file from the serving container and expects `EROFS`.

**F8. Model formats beyond GGUF.** The chart accepts only `recipe: llamacpp`, which is GGUF, a format that holds no code. The planned `Model` CRD accepts any recipe, and Lemonade's catalog includes `.pth` files (for example the RealESRGAN upscalers under `sd-cpp`). stable-diffusion.cpp reads pickle itself, in C++, and doesn't execute it, but it's another parser. vLLM loads safetensors in Python; Lemonade's source never sets `trust_remote_code`, and that should stay so. *Do:* add a CEL rule to `Model` that limits `recipe` to an allowlist and each file to `.gguf`, `.safetensors`, `.onnx`, or ggml `.bin`, unless an operator sets an explicit opt-in. See [model-supply-chain.md](model-supply-chain.md#formats).

**F9. Lemonade's MCP gateway gives agents management tools.** `/mcp` lists `lemonade_pull_model`, `lemonade_delete_model`, `lemonade_load_model`, and `lemonade_install_backend` to the regular key. An agent that reads a malicious web page can be told to call them (OWASP LLM06, excessive agency). *Do:* the planned gateway passes only inference tools to session keys, or blocks `/mcp`. *Check:* garak or promptfoo prompt-injection probes against an agent wired to `/mcp`, plus an e2e test that `tools/list` from a session key lists no management tool.

**F11. Keys spread further than needed.** Both keys are in the container's environment and inherited by every backend subprocess, so a backend compromise (F1, F8) is an admin-key compromise. The PodMonitor copies the regular key into Prometheus's Secret. *Do:* give backends their own container or at least a scrubbed environment (ask Lemonade to drop `LEMONADE_*_API_KEY` when spawning); give `/metrics` its own read-only key upstream, or scrape through a sidecar that holds the key.

**F13. No TLS, and nothing between hosts yet.** Fine on one host behind port-forward or SSH. With more hosts, the gateway-to-engine hop carries prompts. *Do:* before multi-host, require encryption between nodes (WireGuard in the CNI, as Cilium, Calico, and Flannel offer, or mTLS from the gateway) and TLS at the edge.

**F14. Repudiation.** Neither Lemonade nor lemon8s records which person made a management call. *Do:* the planned gateway logs per-session metadata (it already decides on metadata only, so this fits the design), and the install docs turn on Kubernetes audit logging for `lemon8s.io` resources.

**F15. Cloud provider keys from the regular key.** `POST /v1/cloud/auth` takes the regular key. If any cloud-backed model is in use, a key holder can set their own provider key and see others' traffic in their provider account. Not tested here. *Do:* confirm, then ask upstream to require the admin key, as #4211 did for arguments; in lemon8s, deny egress to cloud providers (F3) unless an operator opts in.

**F16. No per-person limits.** One person can fill memory or disk for everyone. Planned gateway: rate limits and concurrent-request caps per `User`. Today: set `resources.limits.memory` and `settings.ctx_size`, and use a storage class that enforces size.

**F17. GPU memory between processes isn't tested.** LeftoverLocals (CVE-2023-4969) showed that some AMD GPUs leaked local memory between processes. On Strix Halo, VRAM is carved from system memory. *Check:* run the LeftoverLocals proof of concept (published by Trail of Bits) on gfx1151 with the pinned driver, once per backend (Vulkan and ROCm), before claiming that two engines on one node can't read each other.

### Low

**F12. Key comparison isn't constant-time.** `auth_token != api_key_` in `request_middleware.cpp`. Ask upstream for a constant-time compare; the planned gateway compares SHA-256 hashes, which also helps.

## Checks to adopt

Where a check exists in Lemonade's tests or as a standard tool, reuse it rather than writing a new one. In order of value:

| Check | What it covers | Where it comes from |
| --- | --- | --- |
| `test/server_backend_args_auth.py` cases, ported to `tests/e2e/` | F2 | Lemonade |
| `test/server_cli_apikey.py`, `test/server_websocket_auth.py`, `test/server_endpoints.py` auth cases | B1 on every route, including WebSocket and `/mcp` | Lemonade |
| A write test against the model and backend directories | F1, F6 | New, small |
| An egress test from the serving container | F3 | New, small |
| kube-bench (CIS Kubernetes Benchmark) and Kubescape (NSA/CISA and MITRE frameworks) | Cluster and pod hardening | Standard; owned by the Kubernetes hardening review |
| Trivy image and config scans | Image CVEs, misconfiguration | Already in `scan.yml` |
| OpenSSF Scorecard | Repository and CI practice | Standard; one workflow |
| garak or promptfoo red-team suites, mapped to the OWASP Top 10 for LLM Applications | F9, and prompt injection in general | Standard |
| MITRE ATLAS technique list | A cross-check that this model covers known AI attack techniques | Standard |
| LeftoverLocals proof of concept | F17 | Trail of Bits |
| modelscan or fickling on any non-GGUF file | F8 | Protect AI, Trail of Bits |

The first four belong in the e2e suite on every pull request; the red-team and GPU checks are slower and belong in a scheduled job on real hardware.

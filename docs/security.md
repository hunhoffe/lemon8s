# How Lemonnetes keeps data apart, and what it doesn't protect against

This page states what Lemonnetes's first release protects, from whom, what it trusts, and what remains. It's written so a reviewer can check each claim. [design.md](design.md) explains how each piece works, [findings.md](findings.md) gives each measurement's full conditions, and [ROADMAP.md](../ROADMAP.md) has the entries that close the gaps listed here. To report a vulnerability, follow [SECURITY.md](../.github/SECURITY.md).

**Status.** Nothing is released yet. Each mitigation is marked **on main** (built) or **planned** (part of the first release, not built yet). A **stated risk** is a gap the first release ships with, and a roadmap entry closes it; an **accepted** risk is one no release plans to close. Most measurements come from one Strix Halo (Ryzen AI Max+ 395, 128 GB), a few from a second one, and the rest from CI on the CPU; each number names its device, and [findings.md](findings.md) gives its conditions.

**Words,** as [design.md](design.md) defines them: a **host** is a computer running Lemonnetes; a **workstation** is a host someone also uses day to day, its **owner**. A **label** is the set of data tags a conversation carries, such as `{finance}`, fixed by the person's key. A person's **clearance** is the set of tags they may use. An **engine** is one model loaded for one label, running as its own process inside Lemonade. A **Session** is the record of one key, and an **operator** is a person in the `l8s:operators` group, who issues keys. **Control** is the policy library inside the gateway that decides each request.

## In short

- **The key decides the label, and labels don't share engines.** A conversation reaches only an engine whose label is exactly its key's label, and engines of different labels share no process and no prompt cache.
- **Within a label, engines share the prompt cache** (on main). Anyone with a key at a label can check whether someone else at that label recently sent a given prompt, a stated risk.
- **The host's root sees everything.** Cluster admins are root on the host, and if the host is a workstation, its owner is a cluster admin in effect.
- **Agents are contained, not isolated.** They run in hardened containers that reach only the gateway, Coder, and DNS, but they share the host's kernel and hold their person's key.
- **A tool serves only labels it's approved for, and the code runner runs each call in a sandbox of its own,** a container with no network, deleted after the call, that shares the host's kernel.
- **Revocation stops new requests at once, not answers already streaming.**

## What it protects

| Asset | Where it lives in the first release | Who can read it |
| --- | --- | --- |
| **Conversations:** prompts, answers, and tool results | In transit over TLS to the gateway, then over the pod network to Lemonade; in memory in the gateway, Lemonade, and the label's engine; in an agent's workspace; in a core dump on the host's disk, if an engine crashes on a host that saves them | The sender, the label's engine, the gateway, and the host's root |
| **State derived from them:** prompt caches, KV caches, GPU memory, and engine logs | The label's engine and the GPU; whether Lemonade and its engines write prompt content to their pod log isn't checked | The label's engine; others at the label can test a guessed prompt against its cache (a stated risk) |
| **Credentials:** people's keys, Lemonade's two keys, the gateway's CA and TLS key, and service account tokens | People's keys only as SHA-256 hashes, each a Session's name in etcd; Lemonade's `api-key` and `admin-api-key` in a Secret, the `api-key` held by the gateway, and by Prometheus if its PodMonitor is on, and both keys in the environment of Lemonade's pod, which every engine inherits; a workspace's key in its Secret and its container | A key in plaintext only on its client, in its workspace, and, once, on the issuing operator's terminal; anyone who can create a pod or a Deployment in the workspace namespace can read every workspace's key |
| **Policy:** Users, Sessions, Models, ModelDeployments, and Tools, and the audit trail | Objects in etcd; audit lines on stdout, and in the API server's audit log where the cluster turns it on | Admins and operators, through Kubernetes RBAC; control reads them; anyone who can read the gateway's pod logs reads its audit lines |
| **Availability:** the front door, people's response times, and a workstation owner's own use | The gateway, one replica; the engines' slots and the GPU's memory; the host's CPU | Everyone with a key, and the owner |
| **Integrity of models and software** | Model files pinned by SHA-256, except on the `vllm` and `flm` recipes, which approve a model name; images by digest | Changed only by the download Job, the release workflow, and admins |
| **Agents' workspaces** | A persistent volume per workspace, on the host's disk; on K3s's local-path storage, deleting the volume deletes its files without overwriting them | The workspace's agent; Coder |
| **A workstation owner's own data:** home directory, SSH keys, and VPN credentials | On the host, outside every pod | The owner; cluster admins; any pod that escapes |

## Who it defends against

- **Another person with a key,** at the same label or another, sending any request their key allows. This includes an honest mistake, such as sending with the wrong key.
- **A steered agent:** an agent following instructions it read in a document, web page, or tool result, with whatever its key allows.
- **An author of injected content,** with no key, whose text a model later reads.
- **A compromised engine:** an engine process running an attacker's code, from a malicious model file or a bug its input triggers. llama.cpp has had both, such as CVE-2025-52566 from prompt text and CVE-2026-33298 from GGUF files; the pinned llama-server b12233 is past them.
- **A LAN observer,** who sees and may alter traffic between clients and the host.
- **An unauthenticated client** on the LAN, with no key.
- **The supply chain:** a tampered model, image, binary, or dependency.
- **An operator acting outside policy,** by mistake: for accountability, not against a malicious admin.
- **A revoked person or agent,** whose key was closed or expired with answers still streaming.

## What it trusts

These are assumptions, not defenses. If one fails, the consequence follows it.

1. **Cluster admins, who are root on the host.** Root on the host reads etcd (every key's hash and every Secret), the CA, and the gateway's memory (every label's conversations in flight). So a workstation's owner is a cluster admin in effect, and a team that wants these assumptions to hold as written runs Lemonnetes on a server or on an admin's own workstation.
2. **Hardware and firmware.** On the Strix Halo, the iGPU's IOMMU runs in identity mode, so only the driver confines the GPU's access to memory.
3. **Pods isolate against unknown kernel and runtime bugs.** An escape reaches the host, and with it everything in item 1.
4. **The network plugin enforces NetworkPolicy.** Kubernetes always allows traffic between a pod and its own node, so processes on the host, including host-network pods, reach Lemonade's port whatever the policy says; Lemonade's key is then the only check. On K3s, kube-router leaves a new pod's traffic unfiltered until it programs the pod's rules ([k3s issue 14711](https://github.com/k3s-io/k3s/issues/14711)), and may fail to program them when policies land first in a fresh namespace ([k3s issue 15039](https://github.com/k3s-io/k3s/issues/15039)); neither is measured here.
5. **The host's clock is right.** Expiry and audit order depend on it.
6. **Clients keep their keys secret, and verify the gateway's certificate by name.** A stolen key works from anywhere on the LAN until it's revoked or expires.
7. **Models are public.** Private models aren't supported.
8. **Labels served by one Lemonade pod trust each other against a compromised engine** (see [the threats](#threats)).
9. **The client chooses the label.** A request's label is its key's; Lemonnetes doesn't inspect content, and an answer carries no label once a client has it.
10. **Clients fetch nothing an answer names without the person's action.** Lemonnetes can't enforce this: a link or image URL in an answer, fetched automatically by a client, carries data to whoever runs that server (the EchoLeak pattern, CVE-2025-32711). Rewriting links in answers doesn't close it, since EchoLeak got past link redaction. Accepted.

**Out of scope:** physical, firmware, and hardware attacks; confidential computing and attestation of engines; a malicious cluster admin; people moving content between labels by hand; model behavior (jailbreaks and harmful or false output, since Lemonnetes filters no content); client devices, and code an agent asks its person to run outside every sandbox; and side channels beyond the prompt cache and GPU local memory, such as CPU cache, power, and contention between labels on one GPU.

## Trust boundaries

```mermaid
flowchart LR
  client["Clients"] -->|"1: TLS and a key"| gateway["Gateway, with control"]
  gateway -->|"2: watches"| api["Kubernetes API server and etcd"]
  operator["Operators and admins"] -->|"8: RBAC and admission"| api
  gateway -->|"3: exact label"| lemonade
  subgraph lemonade["Lemonade pod"]
    e1["Engine, label A"]
    e2["Engine, label B"]
  end
  lemonade -->|"5: GPU memory"| gpu["GPU"]
  subgraph ns["Workspace namespace"]
    ws["Workspace: agent and key"]
  end
  ws -->|"6: the person's key"| gateway
  ws -->|"7"| coder["Coder's control plane"]
  job["Download Job"] -->|"9: pinned files"| lemonade
  internet["The internet"] --> job
  gateway -->|"10: answers and the label header"| client
  gateway -->|"11: l8s-tags"| agw["agentgateway"]
  agw --> runner["Code runner"]
  runner -->|"12: claims and exec"| sandbox["Sandbox namespace: a sandbox per call"]
```

| # | Boundary | Enforced by | Status |
| --- | --- | --- | --- |
| 1 | Clients and the gateway | TLS: with the chart's own trust material, a CA constrained to the gateway's names and addresses, or a self-signed certificate, while an operator's own certificate (`tls.existingSecret`) brings its own CA; clients check the certificate's name; a key per person, stored as its hash, sent as `Authorization: Bearer` or `x-api-key`; operator fields and cache and slot controls refused on every route, and on the other engines' routes every field Lemonade doesn't list for them; caps before the key is checked; only `invalid_api_key` to an unauthenticated caller | On main |
| 2 | Control and the API server | Control's RBAC; decisions from watched caches; refusing everything within 80 s of a stalled or failed watch | On main |
| 3 | The gateway and Lemonade | A NetworkPolicy that admits only the gateway; Lemonade's `api-key`, one per install; exact-label routing | On main |
| 4 | Engines of different labels in the Lemonade pod | A process per engine, and nothing else: same uid, environment, Lemonade's two keys included, and network namespace | On main |
| 5 | Processes sharing the GPU | GPU local memory cleared by each Vulkan engine (`radv_clear_lds=true`); no weights shared between engines | On main |
| 6 | A workspace and everything else | Restricted Pod Security; default-deny, with egress only to the gateway, Coder's control plane, and cluster DNS; `hostUsers: false` where the distribution supports it | On main, except `hostUsers: false`, which is planned |
| 7 | Coder's control plane and the workspaces | A ServiceAccount limited to the workspace namespace, which admits only restricted pods; Coder's own accounts or OIDC | On main |
| 8 | Operators and the API server | RBAC; an admission policy that lets only `l8s:operators` create Sessions, each owned by one User; the person's clearance, checked by the CLI when it issues a key and by control at every decision | On main; the API server's audit log only where the cluster turns it on, which K3s doesn't by default |
| 9 | The internet and Lemonade | Only the download Job has egress, and it ignores the settings Lemonade's pod saved; each file checked against its pin; Lemonade offline, with all egress denied, without its LAN beacon, and without the saved catalog URLs, telemetry, and cloud providers that offline mode doesn't cover; the volume read-only to it, apart from its settings and model definitions | On main |
| 10 | Answers and the client | The label header, which an engine can't forge, since the gateway copies only `Content-Type` and `Cache-Control` from Lemonade's headers; nothing else | On main |
| 11 | The gateway and agentgateway | agentgateway allows each tool by the `l8s-tags` header, which only the gateway sets: the gateway builds each request afresh, so no header a client sends passes, and a NetworkPolicy lets only the gateway reach agentgateway; control also decides each `tools/call` before it leaves | On main |
| 12 | The code runner and its sandboxes | Sandboxes in a namespace of their own, under restricted Pod Security, denying all traffic; the runner's Role there, and nowhere else, lets it claim, read, and delete SandboxClaims, read Sandboxes, and exec in pods (`pods/exec`, `create` and `get`), so its exec reaches no pod but a sandbox; each sandbox with no ServiceAccount token, limits, and no grace period, ready only once it can't reach the API server, and deleted after its call | On main |

Two boundaries have nothing holding them: the host's root and the pods on it, and an agent's runs and the workspace files they leave for the next run.

## Threats

Each row gives the first release's mitigation, what remains, and the roadmap entry that closes the rest, where one exists.

| Threat | Mitigation in the first release | What remains | Roadmap |
| --- | --- | --- | --- |
| **Inferring another person's prompt through the prompt cache.** A request that repeats someone's prompt prefix is answered faster: on a Strix Halo, a correct guess at another person's 2,130–2,142-token prompt was read in 28.0–41.1 ms, against 931–1,152 ms for a wrong guess ([findings](findings.md#a-shared-engine-tells-one-person-whether-another-person-sent-a-given-prompt)) | Across labels: an engine per label and model, exact-label routing, a client's cache and slot fields refused, and a CI check that the same prompt at a second label reuses no cached tokens (on main). Within a label, engines share the cache (on main) | **Stated risk, within a label:** one request confirms a guessed prompt, and engines report the exact count of cached tokens; hiding the count wouldn't close it, since time to first token shows the same reuse. Published attacks reconstruct prompts piece by piece, at 50–212 requests per token (PromptPeek, NDSS 2025, by its authors, on SGLang and an A100) | [A prompt cache per Session](../ROADMAP.md#a-prompt-cache-per-session) |
| **One conversation's content in another's answer,** from an engine or proxy bug | llama.cpp engines, on the `llamacpp` and `llamacpp-hrx` recipes, run with `--cache-ram 0 --no-cache-idle-slots`, since [llama.cpp issue 27148](https://github.com/ggml-org/llama.cpp/issues/27148) restores one conversation into another with no attacker; the gateway opens a new connection to Lemonade for every request, so no request's connection is reused (on main) | [Lemonade issue 3228](https://github.com/lemonade-sdk/lemonade/issues/3228), open, on ROCm. No test yet sends concurrent requests, cutting some, and checks that each answer belongs to its request | [Live cuts](proposals/live-cuts.md), whose tests add it |
| **Reading another process's GPU local memory.** On a Strix Halo with Mesa 25.2.8, a listening process recovered a writer's canary in 225 of 446 iterations | `radv_clear_lds=true` in Lemonade's pod, for every Vulkan engine: 0 of 430 with the setting in the writer, and 0 of 352,219 and 0 of 301,627 for ROCm listeners (on main) | **Stated risk:** the setting is Vulkan's, and ROCm has no counterpart. On a Strix Halo, a ROCm process left all of its local memory for the next process, ROCm or Vulkan, to read, 512 KiB in every iteration of the listener, on both ROCm runtimes measured, TheRock 10.1.0 and vLLM's ROCm 7.12.0 ([findings](findings.md#on-a-strix-halo-llamacpp-and-vllm-on-rocm-ran-in-a-restricted-pod-and-a-rocm-process-left-all-of-its-gpu-local-memory-for-the-next-process-to-read)). A workstation owner's own GPU programs don't set `radv_clear_lds`, so they leave theirs too, and GPU state beyond local memory isn't tested. AMD's bulletin AMD-SB-6010 lists Strix Halo as affected by LeftoverLocals | None yet; a test of amdgpu's `enforce_isolation` is planned, which serializes every GPU process, the owner's desktop included |
| **A compromised engine crossing labels inside the Lemonade pod** | A process per engine; only the gateway reaches Lemonade through the network (on main) | **Stated risk:** engines share Lemonade's uid, environment, and network namespace, so one can reach another's port and `/slots`, take over its port, and read another's open files; where `kernel.yama.ptrace_scope` is 0, one can read another's memory, and so every label's prompts. Every engine inherits Lemonade's environment, which holds the `api-key` and the `admin-api-key`: on Lemonade 2026.48.3, a llama-server engine's environment held both. With them, a compromised engine reaches every label's engine through Lemonade, past exact-label routing; reads `/v1/stats`, `/v1/slots`, and `/logs/stream`; and loads models with its own engine arguments, which can drop the chart's `--cache-ram 0` (Lemonade 2026.47.1). The pod isn't user-namespaced | [Engines as their own pods](proposals/engine-pods.md); [a user per engine](../ROADMAP.md#a-user-per-engine-then-a-pod-per-label); [Lemonade's keys kept from its engines](../ROADMAP.md#lemonades-keys-kept-from-its-engines) |
| **An engine escaping to the host** | A restricted pod with no capabilities and a read-only root file system (on main) | Every label's engines and the host's state are on one host. `/dev/kfd`, which AMD's device plugin gives every GPU pod, Vulkan or ROCm, adds to what an escape can reach | [Engines as their own pods](proposals/engine-pods.md) |
| **Using the service without a valid key, or with a stolen one** | Keys of `l8s-` and 32 random bytes, stored only as SHA-256 hashes; only `invalid_api_key` before a valid key; lifetimes capped at 30 days by default (on main) | A stolen key works from anywhere on the LAN until it's revoked or expires, and audit lines don't record the client's address. The operator sees each key they issue, so could act as its person | [Keys encrypted to each person](../ROADMAP.md#keys-encrypted-to-each-person) |
| **Sending with the wrong key.** A person cleared for two labels sends a conversation at the other label, an ordinary mistake | The label header on every answer to a valid key (on main) | The mistake puts content on an engine not cleared for it | [A front door per label](../ROADMAP.md#a-front-door-per-label) |
| **Content after revocation** | Closing a key, its expiry, deleting its person, or narrowing their clearance refuses new requests at once (on main) | **Stated risk:** an answer already streaming runs to its end, for minutes with Claude Code's 32,000 output tokens ([derived in design.md](design.md#bounds-before-and-after-the-key-on-main)). A revoked person's workspace runs until it's stopped in Coder | [Live cuts](proposals/live-cuts.md); [self-service agents](../ROADMAP.md#self-service-agents-through-an-agent-controller) |
| **Authorization going stale when the API server stalls** | Control refuses everything within 80 s of a stalled or failed watch; concurrency tests check that nothing is granted after a revocation (on main) | Up to 80 s of decisions on state that may be stale | — |
| **A backup restore reviving revoked keys** | The restore runbook keeps the gateway stopped until it has deleted every Session and every User and reapplied the Users from Git, so people get new keys; a drill checks that keys and Users revoked after the backup stay refused (planned) | Only if the runbook is followed | — |
| **Deleting Users by mistake,** such as every User in a namespace | Kubernetes RBAC (on main) | **Stated risk:** every deleted User's keys stop at once, and nothing alerts on a sharp drop in Users | — |
| **Floods at the front door, and one person holding an engine** | Before a key is checked: at most 64 connections per source address and 512 in all, a 10 s header timeout, and the connection closed after a refusal; 128 MiB of request bodies at once; per engine, 4 running and 32 waiting requests (on main) | 8 source addresses can hold all 512 connections. **Stated risks:** with no queue by priority, one key can hold an engine's 4 running requests; with no output cap, one request can hold a slot for minutes | [The queue by band](proposals/queue-by-band.md); [a per-engine output cap](../ROADMAP.md#a-per-engine-output-cap-in-the-gateway) |
| **Agents and engines starving each other on the host.** On a Strix Halo, 48 busy synthetic agents cut the engine's decode to 0.667 [0.654, 0.679] of the engine alone (5 randomized blocks, 95% t-interval) | Workspaces' CPU and memory requests and limits, Lemonade's memory request, and the gateway Guaranteed, with a PriorityClass (on main); Lemonade's CPU request, a ResourceQuota on workspaces, and the owner's CPU weight, documented for workstations (planned) | **Stated risks:** past the GPU's memory, an engine loads anyway and spills, on a Strix Halo decoding at 36.9 against 67.0 tok/s (n = 1 each); an OOM kill in the Lemonade pod ends every engine | [GPU memory that Kubernetes counts](proposals/gpu-memory-ledger.md); [the eviction ladder](proposals/gpu-memory-ledger.md#the-eviction-ladder) |
| **A steered agent sending data out** | Egress only to the gateway, Coder's control plane, and cluster DNS (on main) | **Stated risks:** the key sits in the agent's container, where the agent can read it; cluster DNS forwards external names, so lookups can carry data out; tool calls inside the workspace are neither checked nor logged. An answer's URLs reach the person's client (accepted) | [A key-holding sidecar](../ROADMAP.md#a-key-holding-sidecar); [the DNS allowlist](proposals/dns-allowlist.md) |
| **An agent escaping its container** | Restricted Pod Security, no ServiceAccount token, and limits (on main); `hostUsers: false` where the distribution supports it, checked on K3s before the release (planned), the mitigation runc's advisory GHSA-9493-h29p-rfm2 names | **Stated risk:** agents share the host's kernel, so an escape reaches the host, its Secrets, the cluster's database, and the CA | [Agents in Firecracker microVMs](proposals/firecracker-agents.md) |
| **Poisoning an agent's workspace** for later runs, such as allow rules in Claude Code's `.claude/settings.local.json` or a `CLAUDE.md` | None | **Stated risk:** workspace files persist across runs, bound to no label | [Wiping a workspace when its label changes](../ROADMAP.md#wiping-a-workspace-when-its-label-changes) |
| **An image reaching the engine** through `/v1/messages` | Lemonade drops images inside tool results, with a warning, so an agent reading an image file sends none (on main) | **Stated risk:** an image in a person's own message reaches the engine's image decoding; a vision model declared with its `mmproj` file reads it. A text-only model refuses it: Qwen3-0.6B, through Lemonade 2026.48.3, answered a base64 image with HTTP 500, "image input is not supported" | — |
| **An audio file reaching the engine** through `/v1/audio/transcriptions` | The gateway takes only an uploaded file, no path on the server, and the form's listed fields, and builds the form anew for Lemonade, with the file's name cut to its extension; the engine runs in the restricted pod, with the volume read-only (on main) | **Stated risk:** the person's audio reaches whisper.cpp's decoding in Lemonade's pod, so a bug there is a compromised engine (above) | [Engines as their own pods](proposals/engine-pods.md) |
| **Reading workspaces' keys through Coder** | Coder's ServiceAccount limited to the workspace namespace (on main) | Coder's control plane, and anyone who can edit templates, can mount any Secret in the workspace namespace, so can read every workspace's key. No signatures or attestations for Coder's chart and images were found (checked 2026-12-01) | — |
| **A tool passing one label's data to another, or out** | A tool serves only sessions whose every tag it's approved for, and one that reaches the internet only public sessions; control decides each call, and agentgateway allows it again by the session's tags, both from the Tool; the code runner runs each call in a new sandbox, with no network, deleted after it (on main) | **Stated risks:** the code runner's own process sees every label's programs and output in flight, as the gateway does, and keeps none. A call already running when its Tool is deleted runs to its end, at most `tools.codeRunner.runSeconds`. agentgateway's list of tools follows a Tool's change up to about a minute later, while control refuses at once. A Tool's `approval` other than `never`, and `perLabel` isolation, are refused until they're built | [Tools beyond the code runner](../ROADMAP.md#tools-beyond-the-code-runner) |
| **Forging the tags header to agentgateway** | The gateway builds each request to agentgateway afresh and sets `l8s-tags` from the key's Session; a NetworkPolicy lets only the gateway reach agentgateway (on main) | A pod that reaches agentgateway despite the policy, such as a process on its node, can claim any tags; the network plugin must enforce NetworkPolicy, as assumed above | — |
| **Code from a tool call reaching the network or the cluster** | Each sandbox's namespace denies all traffic, and agent-sandbox's own policy for it is set to deny everything; a sandbox is ready, and runs a program, only once it can't reach the API server, since on kind a new sandbox's first connections reached the internet and the API server before its policy applied ([findings](findings.md#a-new-sandbox-reached-the-internet-and-the-api-server-before-its-networkpolicy-applied-waiting-for-it-doubled-a-sandboxs-start-to-190-s)); no token, no service links (on main) | The check tries the API server only, so it shows the policy applies, not that every address is blocked | — |
| **Code from a tool call escaping its sandbox** | Restricted Pod Security, a read-only root, no capabilities, no token, CPU and memory limits, and deletion after the call; the code runner's exec rights reach only the sandbox namespace (on main) | **Stated risk:** a sandbox is a container that shares the host's kernel, so a kernel or container-runtime exploit reaches the host, as for agents; `tools.codeRunner.sandbox.runtimeClassName` takes a VM runtime class once one is installed | [Agents in Firecracker microVMs](proposals/firecracker-agents.md) |
| **Compromising the gateway,** which carries every label in flight | Rust; caps before a key is checked; dependencies checked by `cargo deny`; egress limited to cluster DNS, Lemonade, and the API server (on main) | A compromised gateway reads every label's conversations in flight and holds Lemonade's key. The gateway's request parsing isn't fuzzed. **Stated risk:** it can send data out in DNS lookups | [The DNS allowlist](proposals/dns-allowlist.md) |
| **Lemonade's key through monitoring** | The PodMonitor is off by default (on main) | With it on, Prometheus holds Lemonade's `api-key`, which, in the Lemonade release the chart pins, can load models with its own engine arguments, and its NetworkPolicy opens Lemonade's whole port to Prometheus | [A metrics-only key for Lemonade](../ROADMAP.md#a-metrics-only-key-for-lemonade) |
| **Tampered models, engine builds, or images** | Images by digest; every model file pinned by SHA-256 and checked before Lemonade starts, on a volume Lemonade's pod can't write; only the download Job reaches the internet (on main); releases attested, with SBOMs, Trivy scans, and zizmor (on main) | Lemonade's server image is unsigned, and Lemonade lists a SHA-256 for only a few engine builds, `llamacpp-hrx`'s among them, and none for llama.cpp's own builds, whisper.cpp, Kokoro, stable-diffusion.cpp, vLLM, FastFlowLM, or the ROCm runtime, so their pins rest on the first download. The weekly Trivy scan doesn't cover the llama.cpp builds the download Job fetches. A pin stops a swap, not a pin to an old, vulnerable release, and it keeps whatever chat template a GGUF file had when pinned, where hidden instructions can hijack an agent's tool calls while the weights stay clean (Fogel et al., arXiv 2602.04653). **Stated risk:** models on the `vllm` and `flm` recipes are approved by name, not by pinned files, so they load whatever files their source serves under that name at download time, and `flm` models' files stay writable by Lemonade's pod; `flm` isn't tested | [Verified engine builds and a signed Lemonade image](../ROADMAP.md#verified-engine-builds-and-a-signed-lemonade-image) |
| **The host's owner reading or altering what it serves** | None: if the host is a workstation, its owner is a cluster admin in effect | Accepted, as an assumption above | [Several hosts](proposals/several-hosts.md) serve a label only on workstations whose owners are cleared for it |
| **Traffic metadata.** Published: Whisper Leak (arXiv 2511.03675) inferred chat topics from TLS record sizes and timing ([numbers](../ROADMAP.md#padding-for-streamed-answers)) | TLS (on main) | Sizes and timing of streamed answers; the leak on Lemonnetes's own streams isn't measured | [Padding for streamed answers](../ROADMAP.md#padding-for-streamed-answers) |
| **Tampering with or denying the audit trail** | Content-free audit lines, shipped off the host by the cluster's log collector (on main) | Without an off-host collector, the host's root can alter the log, and a loop of refused requests can push the trail out of the kubelet's log rotation. Whether every decision writes a line isn't checked. The API server's audit log records operators' changes only where the cluster turns it on, which K3s doesn't by default, and the playbooks don't | — |
| **Shifting the host's clock** | None in Lemonnetes; chrony, as distributions configure it, steps the clock only in its first updates after it starts, and otherwise slews it, so shifting it by an hour takes at least 12 hours | **Stated risk:** a step forward expires every Session, and a step back revives expired ones that weren't yet swept; restarting chronyd or the host reopens its window for steps. `l8s session create` computes a key's expiry from the operator's own clock | None designed |
| **Unauthenticated clients reaching the host's other listeners** | Each listener's own authentication, such as Kubernetes' API server and kubelet | Lemonnetes adds no host firewall. The gateway's LoadBalancer Service also opens a NodePort on every node, since the chart doesn't set `allocateLoadBalancerNodePorts: false` | — |

## The first release's risks, at a glance

**Stated risks,** each closed by a roadmap entry where one exists:

| Risk | Roadmap entry |
| --- | --- |
| Within a label, anyone with a key there can test a guessed prompt against the shared prompt cache | [A prompt cache per Session](../ROADMAP.md#a-prompt-cache-per-session) |
| A revoked key's streaming answer runs to its end | [Live cuts](proposals/live-cuts.md) |
| No queue by priority: an agent burst, or one key, holds an engine's running requests | [The queue by band](proposals/queue-by-band.md) |
| No output cap: one request can hold an engine's slot for minutes | [A per-engine output cap](../ROADMAP.md#a-per-engine-output-cap-in-the-gateway) |
| The key sits in the agent's container | [A key-holding sidecar](../ROADMAP.md#a-key-holding-sidecar); [Firecracker agents](proposals/firecracker-agents.md) |
| Agents share the host's kernel | [Firecracker agents](proposals/firecracker-agents.md) |
| The code runner's sandboxes are containers that share the host's kernel | [Firecracker agents](proposals/firecracker-agents.md) |
| The code runner's process sees every label's programs and output in flight | [Tools beyond the code runner](../ROADMAP.md#tools-beyond-the-code-runner) |
| An agent's workspace persists across runs, bound to no label | [Wiping a workspace](../ROADMAP.md#wiping-a-workspace-when-its-label-changes) |
| Tool calls inside a workspace are neither checked nor logged | None yet |
| DNS lookups are a way out for a compromised workspace, gateway, or engine | [The DNS allowlist](proposals/dns-allowlist.md) |
| Engines in the Lemonade pod trust each other against a compromise, each holds both of Lemonade's keys, and the pod isn't user-namespaced | [Engines as their own pods](proposals/engine-pods.md); [Lemonade's keys kept from its engines](../ROADMAP.md#lemonades-keys-kept-from-its-engines) |
| ROCm engines leave all of their GPU local memory for the next process, ROCm or Vulkan, to read | None yet; a test of the kernel's isolation mode |
| An engine past the GPU's memory spills silently, and an OOM kill in the Lemonade pod ends every engine | [GPU memory that Kubernetes counts](proposals/gpu-memory-ledger.md) |
| The owner's desktop is protected only once the owner applies the documented CPU weight | [Several hosts](proposals/several-hosts.md), whose join writes it |
| A pasted image reaches the engine's image decoding; a text-only model answers it with an HTTP 500 | None yet |
| An uploaded audio file reaches whisper.cpp's decoding in Lemonade's pod | [Engines as their own pods](proposals/engine-pods.md) |
| Models on the `vllm` and `flm` recipes are approved by name, not by pinned files | None yet |
| A clock step on the host expires or revives Sessions | None designed |
| Nothing alerts when many Users are deleted at once | None yet |

**Accepted,** in every release:

- what clients fetch from the URLs in answers;
- a workstation owner reading and altering what the workstation serves, for labels they're cleared for;
- a malicious cluster admin.

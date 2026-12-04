# Roadmap

What's planned after the first release, which [docs/design.md](docs/design.md) describes. Each entry says what it is, the need or threat it answers, the evidence for it, and what brings it in: a team hitting the gap, or a measurement crossing a bound. Entries are ordered by the strength of their evidence: measured on a Strix Halo, then measured on an earlier private prototype of Lemonnetes or published by others, then design analysis only. The last group needs a change upstream first, whatever its evidence. The larger entries link to a worked-out design in [docs/proposals](docs/proposals), which holds their full evidence.

Lemonnetes aims to run on any host Lemonade serves from, with a GPU, an NPU, or only a CPU. Most of its measurements so far come from one Strix Halo (a Ryzen AI Max+ 395 with 128 GB of unified memory and a Radeon 8060S GPU, gfx1151), and the prototype's numbers across hosts from two; each entry names its device. [docs/findings.md](docs/findings.md) has the measurements' full conditions and limits, and [docs/security.md](docs/security.md) the threats.

**Words,** as [docs/design.md](docs/design.md) defines them: a **host** is a computer running Lemonnetes; a **workstation** is a host someone also uses day to day, its **owner**; a **label** is the set of data tags a conversation carries; an **engine** is one model loaded for one label; a **Session** is the record of one key; an **operator** issues keys; and **control** is the policy library inside the gateway. The **chat target**, which several triggers read, is a p99 time to first token of 2.0 s or less for a request a person is waiting on, with an uncached prompt of up to 2K tokens. The gateway's `l8s_gateway_first_token_seconds` for chat, requests without tools, measures its time to first token with 2 s as a bucket's bound, for prompts cached or not, of any length; the [dashboard](docs/playbooks/dashboards.md) shows its p95.

## Measured on a Strix Halo

### GPU memory that Kubernetes counts

- **What it is:** GPU memory as a resource on each node (`l8s.io/gtt-mib`, or VRAM on a discrete GPU) that engine pods request; a check when the chart renders that its engines fit; and the kernel's GTT limit and the kubelet's reservation set at the same budget. Later, GPU-memory metrics per engine, and Kubernetes' Dynamic Resource Allocation (DRA) or the GPU driver's own accounting, once it exists, in place of the extended resource.
- **Why:** Kubernetes can't see GPU memory, the VRAM of a discrete GPU or the GTT of a Strix Halo, so it can't refuse an engine that doesn't fit, and on a Strix Halo an engine past the cap spills into host memory with no warning.
- **Evidence:** on a Strix Halo, loading Qwen3-4B at a 262,144-token context took 40,155 MiB of GTT, while the pod's `memory.current` rose 158 MiB ([more in the proposal](docs/proposals/gpu-memory-ledger.md#the-evidence)).
- **Brought in by:** an engine that Kubernetes places, rather than one an operator names a host for, or a spill seen on a host.
- **Design:** [GPU memory as a resource, and the eviction ladder](docs/proposals/gpu-memory-ledger.md).

### More levers against contention

- **What it is:** a CPU request for Lemonade's pod sized for prefill, and a ResourceQuota on the workspace namespace; then levers past CPU requests and limits: Kubernetes' static CPU manager with L3 alignment, memory-bandwidth allocation (MBA) on the agents' cores, a frequency cap on those cores, a cap on vCPU overcommit per host, a CPU throttle on the agents during decodes, by in-place resize, and the kubelet's memory QoS, with its tiered reservation off on workstations, where it would shield pods from reclaim ahead of the owner.
- **Why:** busy agents slow the engine through three shared resources, CPU time, memory bandwidth, and the chip's power budget, and requests and limits reach only the first.
- **Evidence:** on a Strix Halo, with 48 busy synthetic agents beside Qwen3-4B, the engine's CPU weight plus a 16-CPU cap on the agents gave 1.229 [1.204, 1.254] times the unmitigated decode rate; adding a memory-bandwidth cap on the agents, 9.125 GB/s on each of the CPU's two L3 domains, gave 1.276 [1.252, 1.301], 85.1% of the engine alone. With the agents on their own chiplet, behind an 18.25 GB/s cap on its L3 domain, capping their cores at 3,000 MHz gave 92.6% of the engine alone, with the agents' work unchanged ([findings](docs/findings.md#cpu-priority-for-the-engine-and-a-cpu-cap-on-the-agents-recover-part-of-the-loss-at-a-cost-to-the-agents), [and on power](docs/findings.md#on-a-strix-halo-power-is-a-third-shared-resource-busy-cpu-cores-lower-the-gpus-clock-and-capping-their-frequency-raised-decode-under-load-to-926-of-the-engine-alone)). The static levers cost idle cores and a drain of the node, and pods under the static CPU manager can't resize in place.
- **Brought in by:** people's first tokens missing the chat target under real agent load, with requests and limits in place.

### Engines as their own pods, scaled to zero

- **What it is:** each engine, a label and a model, as its own pod that Kubernetes places, with pods sharing the GPU; idle engines scaled to zero by KEDA, Kubernetes' event-driven autoscaler, from the gateway's count of each engine's demand.
- **Why:** in the first release, labels sharing the Lemonade pod trust each other against a compromised engine, no engine can be placed or stopped on its own, and an OOM kill in the pod ends every engine.
- **Evidence:** on a Strix Halo, Lemonade loaded Qwen3-4B in 2.8–3.4 s at an 8,192-token context, and unloaded it in 2.1–2.2 s; scaling from zero isn't measured ([more in the proposal](docs/proposals/engine-pods.md#the-evidence)).
- **Brought in by:** a host whose engines don't all fit in its GPU's memory at once, an engine that Kubernetes places, or a team whose labels mustn't trust each other against a compromised engine.
- **Design:** [Engines as their own pods](docs/proposals/engine-pods.md), discussed in [issue 32](https://github.com/lemonade-sdk/lemonnetes/issues/32).

### Agents in Firecracker microVMs

- **What it is:** each hosted agent in a Firecracker microVM inside its pod, with no network device and no key in the VM; a relay container beside the VM holds the key.
- **Why:** in the first release, agents share the host's kernel, so a container escape reaches the host, its Secrets, and the cluster's database; and the key sits in the agent's container, where a steered agent can read it.
- **Evidence:** on a Strix Halo, an awake synthetic agent cost 370.0–371.3 MiB of host memory, and a cold boot took 199 ms; no real agent framework has run in one yet ([more in the proposal](docs/proposals/firecracker-agents.md#the-evidence)). It needs Linux with KVM.
- **Brought in by:** a team's review that requires no network device in the agent's VM, or a published container escape for the pinned kernel and runtime.
- **Design:** [Agents in Firecracker microVMs](docs/proposals/firecracker-agents.md).

### The eviction ladder

- **What it is:** steps under memory pressure, gentlest first and never killing in bulk: prevent (quotas, budgets, and fixed contexts); take memory back from idle agent VMs; scale idle engines down sooner; stop idle agent runs early, least recently active first, with time to save their files; then the kubelet's soft eviction, one pod at a time.
- **Why:** in the first release, the kernel's OOM killer and the kubelet act alone, and an OOM kill in the Lemonade pod ends every engine on the host.
- **Evidence:** on a Strix Halo, each mechanism works one agent at a time, but no signal warned before the OOM kills ([more in the proposal](docs/proposals/gpu-memory-ledger.md#the-evidence)). The steps together aren't measured.
- **Brought in by:** the first OOM-killed or evicted pod, plus a signal that warns before it. Taking memory back from VMs and stopping idle runs need agents in microVMs.
- **Design:** [GPU memory as a resource, and the eviction ladder](docs/proposals/gpu-memory-ledger.md#the-eviction-ladder).

### The owner's activity and sleep guard

- **What it is:** on workstations, the owner's desktop first: a systemd drop-in, `CPUWeight=10000` on `user.slice`, written at join; then memory protected for the owner (`MemoryLow`), Wake-on-LAN with the owner's consent, and a guard that lends the host only while its owner is idle, on AC power, and within hours they set. Within about 1 s of the owner's return, the guard taints the node `NoSchedule` and the gateway sends it fewer requests; then it slows engines or moves models to the NPU; then it unloads models and taints the node `NoExecute`. Before sleep, it does all of that within logind's 5 s delay.
- **Why:** a workstation that serves others must stay responsive for its owner, and sleep when they want it to. On the GPU, the guard can only slow or move work, since ROCm disables stream priority.
- **Evidence:** on a Strix Halo, the owner's CPU weight cut the share of the owner's frames running more than 1 ms late from 66.4% to 3.8% ([findings](docs/findings.md#under-busy-agents-and-an-engine-664-of-the-owners-frames-ran-more-than-1-ms-late-until-the-owners-session-got-a-higher-cpu-weight)). A mix of desktop apps beside engines and agents isn't measured.
- **Brought in by:** more than 5% of the owner's frames running more than 1 ms late with the CPU weight alone, measured with a real desktop mix.

### Several kinds of hosts in one cluster

- **What it is:** a cluster that mixes kinds of hosts: discrete GPUs with VRAM budgets and a conformance check of their own; a host's GPUs told apart, by a resource name per product (AMD's device plugin's `product` naming, from v1.31.0.12) or by DRA device attributes such as the GPU's family, so a ROCm host with GPUs of two families gets the one its build is for; routing weighted by each kind's measured speed, since Lemonade reports no engine's prefill or decode rate, queue depth, or KV-cache use; smaller APUs; CPU-only nodes; NPU nodes, once a Kubernetes DRA driver supports them ([ROCm/k8s-gpu-dra-driver issue 141](https://github.com/ROCm/k8s-gpu-dra-driver/issues/141)); and Windows hosts, once WSL2 gives pods a GPU. Built: hosts on Vulkan, ROCm, or the CPU in one cluster, with a ROCm build per GPU family.
- **Why:** a team brings the hosts it has. The first release runs on one host of any kind Lemonade serves from, but only the Strix Halo is measured.
- **Evidence:** on a Strix Halo, an NPU engine ran in a restricted pod once three host problems were fixed, through a generic device plugin ([findings](docs/findings.md#on-a-strix-halo-an-npu-engine-ran-in-a-restricted-pod-once-three-host-problems-were-fixed-but-only-through-a-generic-device-plugin)). On a host with a W7900 and a 780M, the device plugin gave a pod the 780M once in five times ([findings](docs/findings.md#on-a-host-with-a-w7900-and-a-780m-the-device-plugin-gave-a-pod-the-780m-once-in-five-times)).
- **Brought in by:** a host whose GPUs are of two families, a discrete GPU's VRAM budget, or routing that must weigh hosts by speed.

### Engine flags

- **What it is:** `-fa on` on every engine, and `-b 2048 -ub 2048` on mixture-of-experts models.
- **Why:** without them, engines leave measured speed unused.
- **Evidence:** on a Strix Halo with llama-server b12233 on Vulkan, turning flash attention off cost 19–30% of idle decode and 40–46% of idle prefill, and the larger batches added 25% to Qwen3-30B-A3B's prefill (one engine start per setting; [findings](docs/findings.md#two-engine-flags-changed-speed-the-others-measured-didnt-help)).
- **Brought in by:** the first release after this one; it needs only values.

### GPU regression tests and alerts

- **What it is:** a nightly GPU regression job on a dedicated Strix Halo, compared with main's last good build, with leak and spill checks, alarming at the larger of 3% and twice the noise floor's coefficient of variation; a GPU check on each pull request from the repository's own branches, never from forks, since GitHub advises against self-hosted runners on public repositories; and alerts for GPU memory, from node_exporter's `drm` collector, and version skew.
- **Why:** CI runs on the CPU, so it can't catch a regression on the GPU.
- **Evidence:** on a Strix Halo, the engine alone varied between fresh starts by a coefficient of variation of 0.05–0.54% in decode ([findings](docs/findings.md#on-a-strix-halos-gpu-with-the-engine-alone-qwen3-4b-decodes-at-7019-toks-and-qwen3-30b-a3b-at-8000-toks-after-a-2k-token-prompt-after-a-16k-token-prompt-the-first-token-takes-16157-s-and-19974-s)).
- **Brought in by:** a GPU regression that CI missed, or GTT filling up unseen on a host whose dashboard is installed.

## Measured on a prototype or published by others

### Several hosts

- **What it is:** the rest of several hosts, beyond the chart's `hosts`, which already serves `llamacpp` models from several hosts behind one gateway, with models shared over the LAN. Hosts join and leave with one command ([issue 81](https://github.com/lemonade-sdk/lemonnetes/issues/81)); admins set each host's trust and owner labels, checked against the owner's clearance; a workstation's owner consents at join; a conformance check keeps engines off a host until it passes; a Lemonade key per trust group, rotated when a host leaves it; agents' workspaces kept off workstations; the gateway noticing a lost host sooner than its Node going NotReady, and saying why a label has no engine; the server's datastore encrypted, with off-host snapshots; every recipe the chart serves on one host served across hosts too ([issues 75](https://github.com/lemonade-sdk/lemonnetes/issues/75), [76](https://github.com/lemonade-sdk/lemonnetes/issues/76), and [77](https://github.com/lemonade-sdk/lemonnetes/issues/77)); hosts of several CPU architectures ([issue 78](https://github.com/lemonade-sdk/lemonnetes/issues/78)); model sources beyond Hugging Face ([issue 79](https://github.com/lemonade-sdk/lemonnetes/issues/79)); an upgrade from one host to several ([issue 80](https://github.com/lemonade-sdk/lemonnetes/issues/80)); and the registry's egress capped.
- **Why:** one host is a single point of failure, and one host's GPU memory caps a team's engines: a Strix Halo's 62.5 GiB of GTT fits three Qwen3-30B-A3B engines, each taking 4 requests of 8,192 tokens. On the prototype, one such engine took 19.4 GiB of GTT (in Docker, one run), so three take 58.2 GiB (derived).
- **Evidence:** on the prototype, with two Strix Halos over 1 GbE, a new host answered its first request 180 s after its join, 158.5 s of it pulling a 17.4 GB model from a peer ([more in the proposal](docs/proposals/several-hosts.md#the-evidence)).
- **Brought in by:** a host joining without an operator at the server, or a workstation's owner joining.
- **Design:** [Several hosts](docs/proposals/several-hosts.md), discussed in [issue 34](https://github.com/lemonade-sdk/lemonnetes/issues/34).

### The queue by band

- **What it is:** a band on each key: interactive (a person is waiting, whatever the client) or agent (unattended work). Interactive requests go first, with one slot per engine kept for them; a request waits for its own trusted engine instead of failing; each person has caps, with their agents counted against them; and fairness counts tokens served.
- **Why:** in the first release, an agent burst fills an engine's 4 running requests and a person's request waits behind it, and one key can hold all 4.
- **Evidence:** on the prototype's gateway, on a Strix Halo, under an agent load that saturated the engine, a chat's first token came in 0.27 s at p50 with priority, against 40–70 s behind the agents without it ([more in the proposal](docs/proposals/queue-by-band.md#the-evidence)).
- **Brought in by:** people's first tokens missing the chat target while agents run, or the audit showing one person holding an engine's 4 running requests while others wait.
- **Design:** [The queue by band](docs/proposals/queue-by-band.md), discussed in [issue 30](https://github.com/lemonade-sdk/lemonnetes/issues/30).

### A per-engine output cap in the gateway

- **What it is:** the gateway clamps each request's `max_tokens` to a cap set per engine, and Claude Code's template sets `CLAUDE_CODE_MAX_OUTPUT_TOKENS` to match.
- **Why:** in the first release, the gateway passes `max_tokens` through, so one request can hold an engine's slot for minutes. A cap also shortens a revoked key's last answer.
- **Evidence:** in the Coder trial, Claude Code's `maxOutputTokens` stayed at 32,000 with a 32,768-token context, more than the context leaves after a prompt. On a Strix Halo, with its context set to 24,576 tokens, Claude Code refused every prompt without sending it until `CLAUDE_CODE_MAX_OUTPUT_TOKENS=4096` was set ([findings](docs/findings.md#on-a-strix-halos-gpu-qwen36-35b-a3b-and-gpt-oss-120b-each-passed-15-of-15-claude-code-tasks-and-recalled-a-planted-code-after-compaction)). How long 32,000 tokens take on a Strix Halo is [derived in design.md](docs/design.md#bounds-before-and-after-the-key-on-main).
- **Brought in by:** one long answer pushing a person's first token past the chat target.

### Live cuts and honest stream endings

- **What it is:** revoking a key, its expiry, or a narrowed clearance ends answers already streaming, each with its format's error event; and a stream that loses its engine ends visibly cut, never looking whole.
- **Why:** in the first release, a revoked key's current answer runs to its end, for minutes with Claude Code's output limit ([derived in design.md](docs/design.md#bounds-before-and-after-the-key-on-main)).
- **Evidence:** on the prototype's gateway, on a Strix Halo, narrowing a clearance cut a live stream 312–962 ms after an operator's `kubectl patch` ([more in the proposal](docs/proposals/live-cuts.md#the-evidence)). Whether Lemonade stops generating when the gateway drops a stream isn't measured; in [Lemonade issue 3719](https://github.com/lemonade-sdk/lemonade/issues/3719), open, a dropped stream stopped, and a dropped non-streamed request ran on to 3,000 tokens.
- **Brought in by:** a team policy that sets a revocation bound below that output time, or the first revocation with a stream open.
- **Design:** [Live cuts and honest stream endings](docs/proposals/live-cuts.md), discussed in [issue 31](https://github.com/lemonade-sdk/lemonnetes/issues/31).

### Padding for streamed answers

- **What it is:** random padding in each streamed frame, in the `obfuscation` field OpenAI's API uses.
- **Why:** someone watching the LAN can infer a streamed answer's topic from the sizes and timing of its encrypted packets.
- **Evidence:** published, by its authors: Whisper Leak inferred chat topics from TLS record sizes and timing at over 98% AUPRC for many of the 28 models it tested, and random padding cut one classifier's AUPRC from 97.5% to 92.9% (arXiv 2511.03675). The leak on Lemonnetes's own streams isn't measured.
- **Brought in by:** a team whose threat model includes observers on the LAN.

### High availability

- **What it is:** several control-plane nodes, on always-on hosts only; a standby gateway through a Kubernetes Lease, with the Lease's transition count as its fencing token; then several active gateways sharing keys by rendezvous hashing.
- **Why:** one host is a single point of failure, and a gateway restart is an outage of the front door.
- **Evidence:** on the prototype, after one upgrade, the front door silently dropped a new connection. Three control-plane nodes on workstations that sleep are worse than one: with two asleep, etcd loses its quorum and the API stops. kube-rs has no leader election with fencing, so the standby is Lemonnetes's own code.
- **Brought in by:** a team's measured downtime from gateway restarts or host outages.

### More routes

- **What it is:** `/v1/completions`, for Continue's autocomplete; Lemonade's routes that take an image, such as image edits; streamed speech; and CORS for Open WebUI's direct connections.
- **Why:** clients a team uses need them.
- **Evidence:** Lemonade 2026.48.3 serves each of them: `/v1/completions`, image edits, variations, and upscaling, and speech streamed as it's made.
- **Brought in by:** a client a team uses needing the route.

### Models larger than one host

- **What it is:** an opt-in recipe that splits one model by layers across hosts with llama.cpp's RPC back end, on a network only those hosts reach.
- **Why:** some models don't fit in one host's GPU memory.
- **Evidence:** published, second-hand: Qwen3-235B-A22B Q3_K_S decoded at about 10–15 tok/s on two Strix Halos linked by USB-C ([Starry Hope](https://www.starryhope.com/minipcs/sapphire-linked-strix-halo-mini-pc-cluster-llm-inference/)). Splitting a model that fits one host doesn't make it faster. The RPC protocol has no authentication, and [its README](https://github.com/ggml-org/llama.cpp/tree/master/tools/rpc) says never to run it on an open network.
- **Brought in by:** a team that needs a model larger than one host's GPU memory.

## Design analysis only

### User namespaces for workspaces

- **What it is:** `hostUsers: false` on workspace pods, written with `kubernetes_manifest`, since the typed Terraform provider lacks `host_users`, on the distributions that support it, starting with K3s.
- **Why:** root inside a workspace maps to an unprivileged user on the host, so an escape that relies on root's identity gains nothing there.
- **Evidence:** on kind, every user-namespaced pod failed to mount sysfs ([kind issue 3436](https://github.com/kubernetes-sigs/kind/issues/3436)); other distributions aren't checked.
- **Brought in by:** the first release after this one, distribution by distribution.

### A restore runbook

- **What it is:** a runbook and drill that keep the gateway stopped until a restored cluster's Sessions and Users are deleted and the Users reapplied from Git, so revoked keys stay revoked.
- **Why:** a restored cluster holds the backup's Sessions, revoked ones included.
- **Evidence:** design analysis.
- **Brought in by:** the first team to back up a cluster.

### Coder on the LAN over TLS

- **What it is:** Coder's Service facing the LAN over TLS, in place of the port-forward on 127.0.0.1.
- **Why:** the demo reaches Coder only from the computer that runs the port-forward.
- **Evidence:** design analysis.
- **Brought in by:** a team reaching Coder from more than one computer.

### A key-holding sidecar

- **What it is:** a second container in the workspace pod holds the person's key and passes the agent's calls to the gateway on localhost, adding the key, so the agent's own container holds none. nginx and Envoy's credential injector are the candidates, to be measured by memory per pod.
- **Why:** in the first release, the key sits in the agent's container, so a steered agent can read it, and use it until it expires.
- **Evidence:** design analysis.
- **Brought in by:** the audit showing a workspace's key used from outside its pod, or a team's review requiring the key out of the agent's container.

### A front door per label

- **What it is:** a host name per label, such as `finance.<parent>`, under one parent domain with one wildcard DNS record and the CA constrained to the parent. The gateway refuses a key at another label's name, and `l8s key create` won't issue a key without a label to anyone cleared for more than one.
- **Why:** a person cleared for two labels can send a conversation with the wrong key, an ordinary mistake that needs no attack, and so put data on an engine not cleared for it.
- **Evidence:** design analysis. Tag names would then appear in DNS queries and TLS server names; opaque names would keep them out but lose the cue to the person.
- **Brought in by:** the first person cleared for more than one label, or a wrong-label send seen in the audit.

### Keys encrypted to each person

- **What it is:** `l8s key create` encrypts each key to the person's public key, for example with `age` to their SSH key, so no operator sees it.
- **Why:** in the first release, an operator sees each key they hand over, so could act as anyone they issue keys to.
- **Evidence:** design analysis.
- **Brought in by:** more than one operator, or a team whose operator mustn't be able to act as the people they issue keys to.

### Self-service agents, through an agent controller

- **What it is:** control's library in its own Deployment and ServiceAccount, holding every right over agents' lifecycle: agent-band keys for the person who asked, through an object they create under their own Kubernetes identity; a namespace per person; stopping a revoked person's running agents; resizing; and the eviction ladder's steps.
- **Why:** in the first release, an operator issues each workspace's key, and a revoked person's workspace keeps running until it's stopped in Coder.
- **Evidence:** design analysis. Self-service needs a Kubernetes identity for each person, through OIDC in the API server's settings.
- **Brought in by:** issuing a key per workspace becoming an operator's bottleneck, with OIDC available, or revocation that must stop a person's running agents.
- **Design:** part of [Agents in Firecracker microVMs](docs/proposals/firecracker-agents.md#the-agent-controller).

### Wiping a workspace when its label changes

- **What it is:** a workspace bound to the label it was created at; a change of label, or its owner's revocation, wipes it within a set time. Naming the workspace's volume by agent and label gives a new label a fresh volume.
- **Why:** a workspace's files persist, so a steered agent can leave instructions that later runs act on.
- **Evidence:** Claude Code keeps permission approvals as allow rules in `.claude/settings.local.json`, by its settings docs, so a steered run can leave allow rules there, or a `CLAUDE.md`, for later runs to act on.
- **Brought in by:** a workspace's key changing label, or a steered run's leftovers found in a workspace.

### Keys for agent hosts outside Lemonnetes

- **What it is:** a Session kind for agents hosted outside Lemonnetes, such as PrimusClaw in its bring-your-own-key mode: one label an admin sets, the agent band by default, no tool routes, and audit lines with no content for an outside witness.
- **Why:** an outside host that runs agents with a person's own key otherwise holds a key with all of that person's access.
- **Evidence:** in its bring-your-own-key mode, PrimusClaw gives each sandbox the key the person brings, as its design intends, so a key made for it should reach one label only. It caches a valid key for 10 minutes, so after a revocation its own login passes for that long, though every model call fails at once (its source, read 2026-12-01).
- **Brought in by:** the first agent host outside Lemonnetes that connects.

### The code runner's sandboxes in VMs

- **What it is:** the code runner's sandboxes under a VM runtime class, through `tools.codeRunner.sandbox.runtimeClassName`, so a program from a tool call no longer shares the host's kernel; a call cut when its key is revoked, and its sandbox deleted within 1 s of a cancel; and an audit line with a keyed digest of a call's arguments, never their values.
- **Why:** each call already runs in a new container with no network, deleted after it ([design.md](docs/design.md#a-sandbox-per-call-on-main)), but a kernel exploit from that container reaches the host, and a running call outlives a revocation or a cancel.
- **Evidence:** the setting is in the chart; no VM runtime class is installed or measured on any distribution in CI.
- **Brought in by:** [Agents in Firecracker microVMs](#agents-in-firecracker-microvms), or a team running code from untrusted sources.

### Tools beyond the code runner

- **What it is:** a tool server per label in use, with team documents search, each label's documents mounted read-only into its own instance; web search, through a self-hosted SearXNG or a search API, for public sessions only, with untrusted results; the gateway holding a call until the person approves it, through `l8s approvals` or MCP elicitation; agents' keys, which name the agent and the tools it may call; tools that hold a credential in a Secret only their own server mounts, with a short-lived token from the gateway for each call that names the person and the Session, built with agents' keys; pinned tool definitions, with a changed tool hidden until it's approved again, and idempotency keys with the first tool that has side effects; labels on each tool result in MCP's `_meta`, beyond the answer's `L8s-Label` header; and links kept in the docs fetcher's pages, through Readability.js under Node.js, which kept 35 of a kubernetes.io page's links where the image's Python extractor kept none ([findings](docs/findings.md#without-nodejs-the-docs-fetcher-kept-none-of-a-pages-links-on-kubernetesio-or-helmsh-with-nodejs-it-kept-them-for-165-mib-more-in-its-image)).
- **Why:** the code runner keeps nothing between calls, and the docs fetcher reaches only listed sites for public sessions, but a tool with data, a credential, or side effects needs per-label instances and a person's approval.
- **Evidence:** design analysis, agentgateway v1.8.1 and agent-sandbox v1.0.12, measured with the code runner, and Envoy 1.40.2, with the docs fetcher.
- **Brought in by:** the code runner, plus a team asking for document search, web search, approvals, or a tool with a credential; for links, a model getting stuck navigating a listed site without them.
- **Design:** [Shared tools](docs/proposals/tools.md), discussed in [issue 53](https://github.com/lemonade-sdk/lemonnetes/issues/53).

### Cloud models for public data

- **What it is:** a `RemoteProvider` resource whose label the API server pins empty, so only public conversations reach it, on keys opted in when they're issued, at the providers' own front-door name. Busy or down never sends anything to the cloud, and only the gateway reaches providers.
- **Why:** a team may want a cloud model for public work, and a conversation with tags must never reach a third party.
- **Evidence:** design analysis; demand isn't measured.
- **Brought in by:** a team asking for cloud models on public data.
- **Design:** [Remote providers and remote engines](docs/proposals/remote-providers-and-engines.md), discussed in [issue 35](https://github.com/lemonade-sdk/lemonnetes/issues/35).

### A DNS allowlist

- **What it is:** DNS that answers external names for Lemonnetes's pods only from an allowlist, such as providers' API domains and model download hosts, and NXDOMAIN for every other name.
- **Why:** cluster DNS forwards every name it doesn't serve to the host's resolvers, so a compromised workspace, gateway, or engine can send data out in DNS lookups.
- **Evidence:** from each distribution's documentation and source, not yet tested ([the proposal](docs/proposals/dns-allowlist.md)).
- **Brought in by:** cloud models, or a team's review requiring that workspaces can't send data out through DNS.
- **Design:** [A DNS allowlist](docs/proposals/dns-allowlist.md).

### Remote engines

- **What it is:** outside endpoints an admin trusts for named labels, such as a company-approved cloud tenant, another team's servers, or Lemonade on a Windows host for Windows-only recipes such as Ryzen AI LLM. Each is shown as unverified and has a pinned certificate, a readiness URL, and a stated promise about cache isolation.
- **Why:** some labels need an engine that Lemonnetes can't run itself.
- **Evidence:** design analysis. Lemonnetes can't check a remote engine's isolation, so its trust rests on the admin's setting.
- **Brought in by:** a team that needs an outside endpoint, or a Windows-only recipe, for a label.
- **Design:** [Remote providers and remote engines](docs/proposals/remote-providers-and-engines.md#remote-engines), discussed in [issue 35](https://github.com/lemonade-sdk/lemonnetes/issues/35).

### Lemonade's router within a label

- **What it is:** Lemonade's router choosing among a label's models: rules first, stateless ONNX helpers only, and no semantic cache shared between people. The router never picks or changes a label, its fallback model stays within the label, and the gateway strips the route trace Lemonade adds.
- **Why:** a label with several models can send each request to the one that fits it.
- **Evidence:** design analysis. Helpers served by llama.cpp keep a prompt cache that the label's people share, and a shared semantic cache would return one person's answer to another's paraphrase.
- **Brought in by:** a team's request.

### Front-door protocol additions

- **What it is:** HTTP/2, caps on connections per key, `traceparent`, a cap per key on refusals written to the audit log, and TCP keepalive with `TCP_USER_TIMEOUT` on clients' connections.
- **Why:** some clients need HTTP/2, and refusals can flood the log. Without keepalive, the gateway doesn't notice a client that sleeps mid-stream, and the engine may generate to `max_tokens` for nobody.
- **Evidence:** design analysis.
- **Brought in by:** a client that needs HTTP/2, refusals flooding the log, or an answer seen running on after its client slept.

### GPU memory per pod on the dashboard

- **What it is:** each pod's GPU memory in the dashboard's View, beside its CPU and memory, read from each GPU process's DRM fdinfo and charged to its pod.
- **Why:** the View splits CPU and memory between serving, people's work, agents' work, and Lemonnetes's system, but GPU memory, which bounds how many engines fit, only for the whole host.
- **Evidence:** design analysis; neither node-exporter's drm collector nor cAdvisor reports GPU memory per process.
- **Brought in by:** an exporter that reads DRM fdinfo per process and maps it to pods, or [GPU memory that Kubernetes counts](#gpu-memory-that-kubernetes-counts).

### Timings in the audit line

- **What it is:** each request's audit line adds its duration, its wait for an engine, and its tokens, which the gateway's metrics count only in totals.
- **Why:** the metrics say how long requests wait and take, but not which request did, so a slow one can't be traced to its key or engine from the log.
- **Evidence:** design analysis.
- **Brought in by:** a slow request reported by a person that the totals can't place.

### An outside security review

- **What it is:** a security review of the gateway, control, the chart, and the agent hosting by reviewers outside the project.
- **Why:** Lemonnetes's security claims rest on its own tests and analysis.
- **Evidence:** the threats and remaining risks in [docs/security.md](docs/security.md), which the review checks.
- **Brought in by:** a beta release; the review comes before it.

## Waiting on upstream

### A prompt cache per Session

- **What it is:** a per-request cache key in each engine, passed through by Lemonade, which the gateway sets to an HMAC of the Session's ID, so reuse stays within one Session; then sticky routing within a label. The key scopes every way an engine reuses a prompt, its slots, its RAM cache, and its disk cache, with a test in Lemonade that it reaches every engine on every route.
- **Why:** in the first release, everyone at a label shares the prompt cache, so anyone there can check whether someone else sent a given prompt. A key per person would leave a person's steered agent sharing a cache with their own chats.
- **Evidence:** nearly all of the cache's gain is a conversation reusing its own history, which a per-Session key keeps: on a Strix Halo, with two conversations sharing one engine and the cache off, reading a turn's prompt of about 17K tokens took 17,693 ms, against 100.8 ms cached, on Qwen3-4B ([findings](docs/findings.md#turning-the-cache-off-would-make-every-turn-re-read-the-whole-conversation-17693-ms-a-turn-at-17k-tokens-against-1008-ms-with-the-cache)). The cost is reuse of a prefix Sessions share, such as a system prompt: through Lemonade 2026.47.1 on a Strix Halo, a repeated 1,995-token prompt to Qwen3-4B had its first token in 16 ms cached against 1.03 s without. vLLM and SGLang have `cache_salt`, and LocalAI salts its cache per user; llama.cpp, FastFlowLM, and Lemonade have no key ([llama.cpp issue 32336](https://github.com/ggml-org/llama.cpp/issues/32336)). [vLLM's security guide](https://docs.vllm.ai/en/latest/usage/security/#multi-tenant-deployments) says `cache_salt` isn't an isolation boundary, so an engine per label stays.
- **Brought in by:** a per-request cache key upstream, in a recipe Lemonnetes serves.

### A user per engine, then a pod per label

- **What it is:** each engine as its own user in a user-namespaced Lemonade pod, then a pod per label once a DRA driver shares one GPU between pods.
- **Why:** labels sharing the Lemonade pod trust each other against a compromised engine.
- **Evidence:** design analysis.
- **Brought in by:** the feature in Lemonade, or a DRA driver that shares one GPU between pods (for the Strix Halo, [ROCm/k8s-gpu-dra-driver issue 141](https://github.com/ROCm/k8s-gpu-dra-driver/issues/141)).

### Lemonade's keys kept from its engines

- **What it is:** Lemonade starting each engine without Lemonade's keys in its environment, and keeping its own environment unreadable to them; later, keys read from files, and a random key for each engine, which listens only on loopback or a Unix socket.
- **Why:** every engine inherits Lemonade's environment, so a compromised engine holds the `api-key` and the `admin-api-key`, and can call Lemonade's API and change its settings.
- **Evidence:** on Lemonade 2026.48.3, in Docker, a llama-server engine's environment held both keys, and a process with Lemonade's uid read Lemonade's own environment.
- **Brought in by:** the feature in Lemonade.

### One copy of the weights for all engines

- **What it is:** one copy of a model's weights per GPU, shared by every engine that serves it.
- **Why:** each engine holds a full copy: on a Strix Halo, a second Qwen3-30B-A3B engine at an 8,192-token context added 18,412 MiB of GTT.
- **Evidence:** on a Strix Halo, two processes shared one GPU buffer through dma-buf: the importer added 0.02 MiB and read at 234.5 GB/s, against 232.4 GB/s from a buffer of its own (n = 5). A model file can't be imported without a copy: libdrm's userptr takes only anonymous memory, and GGUF tensors are never 4 KiB-aligned. Whether an importer can write to the shared buffer isn't tested.
- **Brought in by:** a llama.cpp loader for dma-buf, and a way to keep importers from writing.

### ROCm with udmabuf

- **What it is:** ROCm's `HSA_USE_UDMABUF=1`, which charges GTT to the pod's own memory, so Kubernetes sees it.
- **Why:** Kubernetes could then count GPU memory without an extended resource.
- **Evidence:** on a Strix Halo, it charged GTT to the pod but prefilled 5.5% and decoded 3.9% slower than ROCm's default path, and on kernel 7.0 it panicked the host once, likely when large folios reached it ([findings](docs/findings.md#rocms-udmabuf-path-lets-kubernetes-see-gpu-memory-on-a-strix-halo-but-slowed-prefill-55-and-decode-39-and-once-crashed-the-host-on-kernel-70)).
- **Brought in by:** a kernel with the fix (Linux 7.2 or later), and a `/dev/udmabuf` that pods can use without privilege; the pinned Lemonade already ships TheRock 10.2.0.

### Private models and a revision pin

- **What it is:** authenticated registry reads for private and gated models, and a revision pin in Lemonade's model definition.
- **Why:** the first release serves public models, as its download Job holds no Hugging Face token, and Lemonade checks a download against Hugging Face's listing at download time ([its source](https://github.com/lemonade-sdk/lemonade/blob/v2026.48.3/src/cpp/server/model_registry.cpp#L379-L441)), with no revision an operator can fix in 2026.48.3.
- **Evidence:** design analysis. Lemonade's main branch specifies a pinned revision in its model management; whether a model's registration can set it isn't checked.
- **Brought in by:** a team with private or gated models, and Lemonade accepting a revision pin.

### Verified engine builds and a signed Lemonade image

- **What it is:** Lemonade pinning a SHA-256 for every engine build it downloads from GitHub, and refusing one without a pin, as it already does for builds from ModelScope; and a signed server image, with an SBOM.
- **Why:** Lemonnetes's pins on Lemonade's image, and on engine builds with no published hash, rest on what it first downloaded.
- **Evidence:** Lemonade 2026.48.3 lists hashes for a few GitHub builds, and none for llama.cpp's own, though GitHub publishes a digest for every release asset. Lemonade's server image, checked at 2026.47.1, has no SBOM, signature, or attestation.
- **Brought in by:** the features in Lemonade.

### A metrics-only key for Lemonade

- **What it is:** a Lemonade key that reads only `/metrics`, or `/metrics` on a port of its own.
- **Why:** without the gateway, which relays Lemonade's metrics to Prometheus with no key, collecting them takes the opt-in PodMonitor, and with it on, Prometheus holds Lemonade's `api-key`, which can call Lemonade's API, and a NetworkPolicy opens Lemonade's whole port to it.
- **Evidence:** `/metrics` takes the `api-key` in Lemonade 2026.48.3 and on its main branch, checked 2026-12-01.
- **Brought in by:** the feature in Lemonade.

### Lemonade noticing a stopped engine

- **What it is:** Lemonade connecting to each engine's port every time its watchdog wakes, so an engine that stops serving is restarted at once and leaves Lemonade's health report.
- **Why:** Lemonade's watchdog checks only whether an engine's process has exited, and `/live`, the readiness probe of Lemonade's pod, checks no engine, so an engine that stops serving before its process exits is reported healthy.
- **Evidence:** on the prototype, on a Strix Halo, after one SIGTERM to the llama-server serving a stream, its port refused connections within 0.84 s, and Lemonade reported it alive until 37.1 s (one run, llama.cpp b12109). Lemonade's code for this is the same on its main branch, checked 2026-11-24.
- **Brought in by:** the feature in Lemonade.

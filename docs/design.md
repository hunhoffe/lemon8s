# How Lemonnetes works, and why

Lemonnetes runs [Lemonade](https://github.com/lemonade-sdk/lemonade), AMD's local LLM server, on Kubernetes for a team. A gateway gives each person a key of their own and keeps conversations with different kinds of data on separate engines, and [Coder](https://github.com/coder/coder), an existing Helm chart, hosts each person's agents beside the engines. This page describes the first release, layer by layer: what each piece does, why, the measurement behind the choice, and the alternatives that were checked and where they stopped.

- [security.md](security.md) covers the threats and the risks that remain.
- [findings.md](findings.md) gives every measurement with its full conditions and limits.
- [ROADMAP.md](../ROADMAP.md) covers what comes after the first release.

**Status.** This page describes the first release, 0.1.0-alpha. Each choice is marked **on main** (built, and in the release) or **after the release** (not built yet; the [roadmap](../ROADMAP.md) has the larger pieces).

**Measurements.** Lemonnetes aims to run on any host Lemonade serves from. Most of its measurements so far come from one Strix Halo: a Ryzen AI Max+ 395 with 128 GB of unified memory and a Radeon 8060S integrated GPU (gfx1151). The Coder trial ran on a second Strix Halo's CPU, and CI runs on the CPU. Each number below names its device, and [findings.md](findings.md) gives its full conditions; numbers published by others name their source.

**Words.** A **host** is a computer running Lemonnetes. A **workstation** is a host someone also uses day to day, and that person is its **owner**; a **server** is a host nobody uses day to day. A **tag** names a kind of data, such as `finance` or `legal`, and a **label** is the set of tags a conversation carries: `{finance}`, `{finance, legal}`, or the empty label for public data. An **engine** is one model loaded for one label, running as its own process. A **client** is an app that calls the gateway. **Control** is the policy library inside the gateway that decides each request. A **Session** is the record of one key: its person, its label, and its expiry. An **operator** is a person in the `l8s:operators` Kubernetes group, who issues keys.

## What the first release does

With the first release, a team can:

- install the chart on one host, or on several hosts in one K3s cluster, on any Kubernetes distribution in Lemonnetes's CI, on Linux or Windows;
- serve models through Lemonade, with the recipes Lemonade serves on Linux from inside a pod ([which ones](#every-recipe-lemonade-serves-on-linux-on-main)), and a separate engine for each label;
- give each person a key of their own at one label, which an operator can revoke;
- reach it over HTTPS from any client that speaks OpenAI's chat completions or Responses API, or Anthropic's Messages API, such as curl, the OpenAI SDKs, Open WebUI, Goose, Continue's chat, and Claude Code;
- chat in Open WebUI, hosted in the cluster, whose only way out is the gateway;
- host any agent that runs from a container image, in a browser workspace per person, with the gateway as the agent's only path to a model;
- give keys shared tools over MCP: a code runner that runs each call in a sandbox of its own, and, for public work, a docs fetcher that reaches only the sites an operator lists;
- watch each host's GPU, CPU, and memory, and the requests and tokens through the gateway, on a dashboard of their own.

Four rules shape the design:

- **The key decides, not the request.** A key binds a person and a label, and the gateway routes by the key's label, never by a field the client sends.
- **Labels stay apart.** A conversation reaches only an engine whose label is exactly its own, and engines of different labels share no process and no prompt cache.
- **Agents reach models only through the gateway,** from hardened containers whose only routes out lead to the gateway, Coder, and cluster DNS.
- **Existing components first.** Helm values and Kubernetes YAML around existing components, with Lemonnetes's own Rust only where nothing existing fits: the gateway, control, and the CLI.

```mermaid
flowchart TB
  clients["Apps on people's computers: curl, the OpenAI SDKs, Goose, Continue, Claude Code"]
  browsers["People's browsers"]
  subgraph host["A host, or several in one K3s cluster"]
    gateway["Gateway, with control in its process"]
    lemonade["Lemonade: an engine per label and model, each its own process"]
    openwebui["Open WebUI: a chat app per person, reaching only the gateway"]
    tools["Tools through /mcp: agentgateway, the code runner, and the docs fetcher"]
    coder["Coder's control plane and PostgreSQL"]
    workspaces["Workspaces: a restricted pod per person, reaching only the gateway, Coder, and DNS"]
  end
  clients -->|"HTTPS on 13308, a key per person"| gateway
  openwebui -->|"HTTPS on 13308, a person's key"| gateway
  workspaces -->|"HTTPS on 13308, the person's key"| gateway
  gateway -->|"/mcp"| tools
  browsers --> openwebui
  gateway -->|"exact label"| lemonade
  workspaces -->|"Coder's workspace agent connects out"| coder
  browsers --> coder
  lemonade --- gpu["GPU"]
```

### The demo (on main)

[Run the demo](playbooks/run-the-demo.md) takes bare hosts to one team's private AI: a person reads documentation through a chat in Open WebUI, Claude Code fixes an issue in this repository from a Coder workspace, running a check in the shared code runner, and a dashboard shows the hosts' GPUs and the gateway's traffic. Every request goes through the gateway with the person's key, to Lemonade on two hosts' GPUs, and no cloud model is called. CI runs its one-host steps on kind on the CPU on every pull request. Claude Code's part is the [Host agents with Coder](playbooks/agents-with-coder.md) playbook's, set up with `deploy/coder/demo.sh`: Claude Code runs in the workspace's container, and every model call goes to the gateway's `/v1/messages`, then through Lemonade's converter to a llama.cpp engine. Anthropic doesn't support Claude Code against other models through a gateway, so the demo's checks are Lemonnetes's own.

A trial ran this path without the gateway, which didn't serve `/v1/messages` yet. On kind v0.33.0, on a second Strix Halo's CPU, shared with other users, it hosted Claude Code 2.1.334 in a Coder 2.40.0 workspace under restricted Pod Security, with egress only to cluster DNS, Coder, and Lemonade 2026.48.3 (llama-server b12233), serving Qwen3-0.6B Q4_0 at a `ctx_size` of 32,768. Each check ran once:

- Claude Code answered, and completed a task with its Write and Bash tools in 3 turns.
- A repeated 9,460-token prompt reused 9,459 tokens from llama-server's prompt cache, and its first token came in 0.041 s, against 10.150 s for the first call.
- Claude Code assumed a 1,000,000-token context window until `CLAUDE_CODE_MAX_CONTEXT_TOKENS=32768` set it to 32,768.

The trial didn't test the gateway, per-person keys, a model large enough for real tasks, a GPU, Windows, other distributions, or a person typing in Coder's browser terminal. CI runs the demo's path through the gateway, with a person's key, on every distribution and on Windows ([below](#coder-hosts-the-agents-on-main)). On a Strix Halo's GPU, with Claude Code calling Lemonade directly, Qwen3.6-35B-A3B passed 15 of 15 small tasks, and after Claude Code compacted its context, still answered with a code it had read before ([findings](findings.md#on-a-strix-halos-gpu-qwen36-35b-a3b-and-gpt-oss-120b-each-passed-15-of-15-claude-code-tasks-and-recalled-a-planted-code-after-compaction)). So it's the demo's model on a GPU host, with Qwen3-Coder-30B-A3B, which passed 14, as the fallback; [Claude Code's settings](#claude-codes-settings-on-main) gives the details.

## The host and the cluster

By default, everything runs on one host: Lemonade, the gateway, Coder, and the workspaces. With the chart's `hosts`, several hosts form one K3s cluster behind one gateway, each with a Lemonade of its own, and get their models as images from a registry on the server and from each other; the playbook's [Run it on several hosts](playbooks/lemonade-on-kubernetes.md#run-it-on-several-hosts) sets it up. Joining and leaving with one command, trust and owner labels, and conformance checks are on the [roadmap](../ROADMAP.md#several-hosts). A ROCm host's GPUs must all be of one family, since its llama.cpp build carries ROCm's runtime for one family, and its pod stops before Lemonade starts if it gets a GPU of another; telling a host's GPUs apart is on the [roadmap](../ROADMAP.md#several-kinds-of-hosts-in-one-cluster).

### Several hosts (on main)

With the chart's `hosts`, each host runs a Lemonade of its own for the engines that name it, and mounts its models and its llama.cpp build read-only as image volumes, which need Kubernetes 1.36. The download Job, on the server, downloads each model once, checks it against its pins, packs each file as one uncompressed, reproducible layer, and pushes it to zot, a registry on the server. Hosts pull from each other first, through K3s's embedded registry, then from zot, and each host's Lemonade checks every file against its pin again before it starts. Layers are uncompressed because gzip cost more to decompress than it saved on a 1 GbE LAN ([the evidence](proposals/several-hosts.md#the-evidence)); ModelPack and KitOps artifacts don't fit, since containerd mounts a pure OCI artifact empty ([containerd issue 11381](https://github.com/containerd/containerd/issues/11381)). zot holds every image because the embedded registry didn't offer images a host had before it joined.

Lemonade installs a ROCm build only where it sees the GPU, and the build holds ROCm's runtime for one GPU family, so a Job builds it on the first host of each family, stopping that host's Lemonade, and pushes it to zot. zot takes pushes only from those Jobs, with a password the chart makes, and serves pulls to the addresses in `registry.clients`, over TLS from a CA the operator keeps off the cluster.

For now, `hosts` serves `llamacpp` models from Hugging Face on hosts of the server's CPU architecture, and the chart refuses the rest; the hosts join with K3s's own commands, and a one-host install moves to several hosts by a new install, which keeps its models' volume. One pair of Lemonade keys serves every host. The gateway, the code runner, its sandboxes, and the docs fetcher run on the server; Coder, its workspaces, and agentgateway aren't placed, so they may run on any host. A host that stops answering keeps its engine's endpoints ready until Kubernetes marks its Node NotReady, after 50 s by default; until then, requests sent to its engine fail at the gateway's 5-second connect timeout, and its streams end after 60 s of silence (10 minutes on the Messages API). This isn't measured yet. The roadmap's [several hosts](../ROADMAP.md#several-hosts) lists the rest.

### Any Kubernetes distribution in CI (on main)

The chart supports Kubernetes 1.35 to 1.37. Every pull request runs the end-to-end tests, on the CPU, on K3s, kind (at 1.35), k0s, minikube, RKE2, upstream Kubernetes set up by kubeadm with Cilium, and Rancher Desktop on Windows. A team brings the cluster it has, and no piece of the first release depends on one distribution.

### NetworkPolicy, enforced (on main)

Every boundary between pods rests on NetworkPolicy: only the gateway reaches Lemonade, and workspaces reach only the gateway, Coder, and DNS. So the cluster's network plugin must enforce it. The playbook's [Run it on other distributions](playbooks/lemonade-on-kubernetes.md#run-it-on-other-distributions) says so, and CI checks it on every distribution: a probe pod is refused, then reaches Lemonade once the policy is deleted.

### Linux and Windows (on main)

On Windows, Rancher Desktop runs K3s in WSL2, which gives pods no GPU or NPU, so engines run on the CPU. The `l8s` CLI builds for Windows, its tests run there on x64 and Arm, and of the Windows CI jobs, one installs with `l8s install`, and both issue keys with `l8s key create`.

### One CLI over K3s's installer, Helm, and the Kubernetes API (on main)

People and admins use `l8s` for the steps on one host: `install`, `status`, `models`, `user`, `key`, `env`, `forward`, and `logs`, and `crds`, which prints the custom resource definitions. Several hosts, tools, Open WebUI, the dashboard, and Coder install with Helm and kubectl, as their playbooks show. `l8s models load` and `unload` run `lemonade` in Lemonade's pod with its `admin-api-key`, for someone who may exec there; `load` refuses the options the chart refuses in a model's arguments, and for an engine's model, any `--llamacpp-args`, `--hrx-args`, `--rocmfpx-args`, or `--save-options`, since a load's own arguments replace the engine's, the chart's slots and cache flags among them; its other options last until the model unloads or the pod restarts. It reimplements nothing it wraps. On Linux, `l8s install` runs K3s's install script, pinned by its SHA-256, then AMD's device plugin and the chart through Helm; on Windows, it starts Rancher Desktop's Kubernetes with `rdctl`. With `--dry-run`, it prints every step, those that run through sudo first: only K3s's script, reading K3s's kubeconfig, and handing K3s an image need root. Everything else goes through the Kubernetes API with kube-rs, so `l8s` needs only Helm beside it. Its settings come from flags, then `L8S_` variables, then a `config.json` in the user's XDG config directory, or `%APPDATA%` on Windows.

### The hardware

Lemonade serves models from a GPU, through Vulkan, ROCm, or CUDA, from an NPU, or from the CPU, so a host may have an APU such as the Strix Halo, a discrete GPU, or only a CPU. The chart requests whatever device a device plugin offers. Tested so far: a Strix Halo's GPU, with AMD's device plugin, and the CPU, in CI. NPUs in pods are on the roadmap.

GPU memory differs by device. A discrete GPU has its own VRAM. A Strix Halo's GPU has no memory of its own beyond a 512 MiB carve-out; it maps system memory instead, called GTT, up to 62.5 GiB by default. Kubernetes counts neither, so the operator sizes engines against the device's limit ([below](#engines-sized-under-the-gpus-memory-on-main)).

## Serving

Lemonade sits in front of every engine. Lemonnetes supports every engine and recipe Lemonade does, and the gateway and control carry no engine code, so a team gets new engines when Lemonade adds them. Calling llama-server directly would keep only llama.cpp, and give up Lemonade's Responses, Messages, and realtime routes and the fixes it makes to each request for its engine. One Lemonade pod holds the GPU.

### An engine per label (on main)

The chart registers each model in Lemonade once per label that uses it, under a name of its own, so each label's conversations run in their own process: for a llama.cpp model, a `llama-server` of their own. The gateway routes by exact label: a key labeled `{finance, legal}` reaches only the `{finance, legal}` engine, never the `{finance}` one. Engines share one pod and one uid, so Lemonade's pod starts only when the host's `kernel.yama.ptrace_scope` is 1 or more, which keeps one engine from reading another's memory, and turns core dumps off, so a crashed engine leaves no copy of its conversations on the disk.

The reason is the prompt cache. llama.cpp keeps each conversation's processed prompt, its KV cache, and skips that work when a new request starts with the same text. So an engine serving two people answers one person's correct guess at the other's prompt much sooner than a wrong guess. On a Strix Halo, with a shared `llama-server`, a correct guess at another person's 2,130–2,142-token prompt was read in 28.0–41.1 ms, against 931–1,152 ms for a wrong guess, on four llama.cpp builds ([findings](findings.md#a-shared-engine-tells-one-person-whether-another-person-sent-a-given-prompt)). llama-server's `--cache-ram 0` and `--no-cache-idle-slots` didn't close it. A process per label closes it between labels by construction.

What it costs, on a Strix Halo with Vulkan:

- **A weight copy per engine.** A second engine on the same model file added 3,645 MiB of GTT for Qwen3-4B and 18,412 MiB for Qwen3-30B-A3B, at an 8,192-token context ([findings](findings.md#each-labels-engine-holds-its-own-copy-of-the-models-weights)).
- **A shared GPU.** Two Qwen3-4B engines decoding at once ran at 43.3 tok/s each, against 75.1 tok/s for one alone: 15% more in total ([findings](findings.md#engines-of-different-labels-split-the-gpus-decode-throughput-with-no-priority-between-them)).

Checked instead:

- **One engine per model, with a cache key per request.** vLLM and SGLang accept a per-request `cache_salt`, and LocalAI salts its cache per user, but llama.cpp, FastFlowLM, and Lemonade have no per-request key. This waits on upstream.
- **Routing by subset,** where an engine trusted for `{finance, legal}` also serves `{finance}` keys. It saves weight copies, but puts two labels in one engine.
- **One copy of the weights shared between engines.** Two processes shared one GPU buffer through dma-buf, but llama.cpp has no loader for one, and a model file can't be imported without a copy: libdrm's userptr takes only anonymous memory, and GGUF tensors are never 4 KiB-aligned.
- **A mixture-of-experts model's experts on the CPU,** where engines share them through the page cache. On a Strix Halo with ROCm, a second engine cost 1.49 GiB instead of 16.65 GiB, but decoded 38% and prefilled 35% slower (one run), and pages shared between labels may open a timing channel.
- **Smaller engines,** through a quantized KV cache or lower-bit weights, both lossy; or prefill and decode split into separate engines, which on an APU still share the same compute units and memory.

### The prompt cache, shared within a label (on main)

Within one label's engine, a request may reuse the cached prefix of any earlier request: later turns of a conversation process only what's new, and so do agents that resend the same instructions. The gateway leaves `cache_prompt` unset, so llama.cpp's default (on) applies, and refuses the cache and slot controls a client could send: `cache_prompt`, `id_slot`, and `n_cache_reuse`. In CI, the same prompt sent twice at one label reused all but one token, and at another label none.

Turning the cache off makes hosted agents impractical. On a Strix Halo, with two conversations sharing one engine, reading a turn's prompt of 16,976–17,606 tokens took 17,693 ms with the cache off, against 100.8 ms with it, on Qwen3-4B (n = 10 turns each, [findings](findings.md#turning-the-cache-off-would-make-every-turn-re-read-the-whole-conversation-17693-ms-a-turn-at-17k-tokens-against-1008-ms-with-the-cache)), and published coding-agent calls carry 68K–122K prompt tokens. Coding agents' calls are mostly cache hits: across 43 developers' own Claude Code and Codex sessions (4,265 sessions and 357,161 model calls), 95.7% of input tokens were read from the providers' prompt caches (published by Zhu et al. as TraceLab, arXiv 2606.30560).

The cost is a risk within a label: anyone with a key at the label, or an agent running there, can check in one request whether someone else at the label recently sent a given prompt. [security.md](security.md) states it. Cloud providers draw the same line: OpenAI shares prompt caches within an organization and Anthropic within a workspace, by their documentation.

Checked instead:

- **The cache off everywhere,** at the cost above.
- **A label per person** for need-to-know work, such as `{legal, ana}`. Each person gets an engine of their own, at a weight copy each, with no code; it suits a few people on small models.
- **A cache per Session.** It keeps a conversation's reuse of its own history without sharing between people, and waits on a per-request key in llama.cpp (roadmap).
- **A slot per Session,** picked by the gateway through `id_slot`. It would put llama.cpp's slot logic in the gateway, and its gain shrinks as Sessions outnumber slots.

### llama.cpp's host-memory cache, off (on main)

llama.cpp engines, on the `llamacpp` and `llamacpp-hrx` recipes, run with `--cache-ram 0 --no-cache-idle-slots`. llama-server's prompt cache in host memory, up to 8 GiB per engine by default, can restore one conversation's content into another's answer with no attacker involved ([llama.cpp issue 27148](https://github.com/ggml-org/llama.cpp/issues/27148)). The chart puts the flags after a model's own arguments, so they win, and refuses a model whose arguments set them, quoted or not. The flags stay until a Lemonade release ships the fix.

### The back end, and GPU local memory cleared (on main)

The chart's `backend: auto` lets Lemonade choose the GPU back end, and on a Strix Halo it chose Vulkan.

A GPU program has a small on-chip scratch memory per workgroup, the local data share (LDS). Under Mesa's defaults on a Strix Halo's iGPU, one process can read what another left there, the LeftoverLocals pattern (CVE-2023-4969). Mesa's RADV setting `radv_clear_lds=true` clears it at the end of each shader, but only in the process that sets it, so the chart sets it in Lemonade's pod, for every Vulkan engine.

On a Strix Halo with Mesa 25.2.8, a listening process recovered a writer's canary in 225 of 446 iterations, and in 0 of 430 with the setting in the writer. No decode cost of the setting was detected: paired within each block, decode with it ran at 0.9945–1.0045 of decode without it in three of four conditions, and 1.0233 in the fourth (llama-server b12233; Qwen3-4B and Qwen3-30B-A3B, idle and under load; 3–4 runs per setting, one session). With so few runs, a cost of about 2% isn't excluded on Qwen3-30B-A3B under load.

ROCm engines are allowed, with a cost that [security.md](security.md) states: `radv_clear_lds` is a Vulkan setting, and ROCm has no counterpart: on a Strix Halo, a ROCm process left all of its local memory for the next process, ROCm or Vulkan, to read, 512 KiB in every iteration of the listener, on both ROCm runtimes measured ([findings](findings.md#on-a-strix-halo-llamacpp-and-vllm-on-rocm-ran-in-a-restricted-pod-and-a-rocm-process-left-all-of-its-gpu-local-memory-for-the-next-process-to-read)). `/dev/kfd`, ROCm's compute interface, adds to what an escaped engine can reach, and AMD's device plugin gives it to every GPU pod, so Vulkan engines hold it too. [Lemonade issue 3228](https://github.com/lemonade-sdk/lemonade/issues/3228), open, is a further leak between conversations on ROCm. ROCm's udmabuf path, which charges GTT to the pod's own memory, isn't used: on a Strix Halo it prefilled 5.5% and decoded 3.9% slower than ROCm's default path, and on kernel 7.0 it panicked the host once, likely when large folios reached it. The likely fix is in Linux 7.2.

### Every recipe Lemonade serves on Linux (on main)

Lemonade serves models through recipes, such as `llamacpp`, `vllm`, and `flm` (FastFlowLM, on the NPU). Lemonnetes's models schema accepts every recipe Lemonade serves chat with on Linux from inside a pod, `llamacpp`, `llamacpp-hrx`, `vllm`, and `flm`, and those for the gateway's other routes: `whispercpp` (speech to text), `kokoro` (text to speech), and `sd-cpp` (images). Embedding and reranking models run on `llamacpp`, with Lemonade's `embeddings` or `reranking` label. From Lemonade's source, read on 2026-12-01 and 2026-12-02:

- **Checked before the first release:** `llamacpp`, in CI on the CPU and on a Strix Halo with Vulkan and ROCm; `vllm` on ROCm, on a Strix Halo; and `whispercpp`, `kokoro`, `sd-cpp`, and `llamacpp`'s embedding and reranking models, in CI on the CPU, through the gateway. On ROCm, both loaded, served, returned a streamed `/v1/messages` tool call, and reused a cached prefix in a restricted pod as the chart's uid 10001, with no devices beyond the GPU's and no added capabilities or shared memory ([findings](findings.md#on-a-strix-halo-llamacpp-and-vllm-on-rocm-ran-in-a-restricted-pod-and-a-rocm-process-left-all-of-its-gpu-local-memory-for-the-next-process-to-read)). vLLM needs a uid listed in the image's `/etc/passwd`, which the chart's 10001 is; as a uid missing from it, vLLM crashed at import.
- **Accepted, and listed as untested until each passes the checks below, after the release:** `llamacpp-hrx`, and `flm`, which also needs the NPU device in the pod.
- **Excluded:** Lemonade's container back ends (nathanw, halobox, DS4, Gufo, Halogen, and ROCm FPX), which it starts through the `docker` or `podman` CLI that a restricted pod can't run; Ryzen AI LLM, which runs on Windows only, where pods get no NPU; and `moonshine`, whose server writes `tokenizer.bin` beside its model at its first load, which the read-only volume refuses. Lemonade's other recipes, such as OpenMOSS and ACE-Step, haven't been tried.

A recipe passes once:

1. each registered name runs in its own process;
2. GPU local memory is cleared between processes on its back end, or the gap is stated;
3. its files are pinned and checked, as for llama.cpp models, or the gap is stated;
4. for llama.cpp, the cache flags above hold.

Separation between labels rests on a process per registered name, which is measured for llama.cpp only. `/v1/messages` works for every recipe that serves chat completions: `llamacpp`, `llamacpp-hrx` (whose server is llama.cpp's), `vllm`, and `flm`.

Models on the `vllm` and `flm` recipes can't be pinned file by file yet, so the operator approves a model name, not fixed files, a risk [security.md](security.md) states.

### A fixed context per engine (on main)

llama-server divides its context among N slots, one for each request it works on at once. Each engine gets `--parallel N` and a fixed `ctx_size` of N times the context one request needs, and the chart refuses a model whose own arguments set `--parallel`. N is 4 by default (`engineParallel`), matching the gateway's 4 running requests per engine.

Left to itself, Lemonade sizes the context to the free GPU memory: on a Strix Halo, Qwen3-4B Q4_K_M got 262,144 tokens and 40,155 MiB of GTT, and a second engine got the 22,197 MiB that remained (136,154 tokens). On the CPU, it sizes the context from the host's free memory, not the pod's limit: in a container capped at 3 GB, Lemonade 2026.48.3 gave Qwen3-0.6B 40,960 tokens, and llama-server was killed for memory, where 8,192 tokens loaded in 1.56 GiB ([Lemonade issue 4302](https://github.com/lemonade-sdk/lemonade/issues/4302)).

### Engine flags (after the release)

The chart is to run every engine with `-fa on`, and mixture-of-experts models with `-b 2048 -ub 2048`; it doesn't set them yet. No engine is to get thread, priority, poll, or CPU-mask flags, or speculative decoding. On a Strix Halo, with llama-server b12233 on Vulkan and one engine start per setting:

- turning flash attention off cost 19–30% of idle decode and 40–46% of idle prefill;
- the larger batches added 25% to Qwen3-30B-A3B's prefill;
- the thread, priority, poll, and CPU-mask flags moved idle decode by −1.4% to +1.4%;
- a Qwen3-0.6B Q8_0 draft model made decode 30–47% slower at idle, and changed greedy outputs.

Larger batches cost the other conversations in an engine, since each step of llama-server carries up to a batch of prompt tokens beside every running slot's next token. In [llama.cpp issue 29175](https://github.com/ggml-org/llama.cpp/issues/29175), a 39K-token prompt gave a worst gap between tokens of 30.7 s at `-b 16384` and 8.1 s at `-b 4096`; the gap at `-b 2048` isn't measured.

### Models pinned file by file (on main)

Operators declare models in values, with the SHA-256 of every file. Lemonade lists a `kokoro` model by its `index.json` alone, which names the two files Kokoro loads beside it, its `model` and its `voices`, so a `kokoro` model pins the index and those two, whatever their names, hidden ones included. The download Job checks each file against its pin once it's downloaded, and Lemonade's pod checks them again every time it starts, before Lemonade does. Lemonade on its own checks a download against Hugging Face's listing at download time, by the SHA-256 in `lfs.oid` for files in LFS, otherwise by the Git blob hash ([its source](https://github.com/lemonade-sdk/lemonade/blob/v2026.48.3/src/cpp/server/model_registry.cpp#L379-L441)), not against a pin, and offers no fixed revision. Lemonade's server image is unsigned, and Lemonade lists a SHA-256 for only a few engine builds, `llamacpp-hrx`'s among them, and none for llama.cpp's own builds, whisper.cpp, Kokoro, stable-diffusion.cpp, vLLM, FastFlowLM, or the ROCm runtime, so Lemonnetes's pins on the image and those builds rest on what it first downloaded; [security.md](security.md) states it.

### Lemonade's keys, held by the gateway (on main)

Each install has two Lemonade keys, in their own Secret: `api-key`, for calling Lemonade's API, and `admin-api-key`, which can also change Lemonade's settings. A NetworkPolicy lets only the gateway reach Lemonade. The gateway holds the `api-key`, and so does Prometheus when Lemonade's opt-in PodMonitor is on; with the gateway, that PodMonitor isn't needed, since the gateway reads Lemonade's metrics with the key and relays them to Prometheus with none; the `admin-api-key` stays in Lemonade's pod, for `lemonade` commands run there. Both keys are in the environment of Lemonade's pod, and every engine Lemonade starts inherits it, so a compromised engine holds both, a risk [security.md](security.md) states. Clients never see either.

### Lemonade never reaches the internet (on main)

A download Job, which has egress, fetches the declared models, and the engine builds their recipes need, into Lemonade's volume, checks them against their pins, and exits. Lemonade then starts offline, with a NetworkPolicy denying it all egress. Only the Job reaches the internet, on port 443 outside `egress.excludedCIDRs`, the LAN's and the cluster's private ranges among them, since it runs code its downloads bring, and on any mirror `egress.mirrorCIDRs` lists; every install, upgrade, and rollback runs it again. On one host, Lemonade and the Job take turns, since the Job holds the pod's devices to install a GPU build: every upgrade and rollback stops Lemonade, ending what it serves, until the Job exits. With several hosts, the Job needs no host's devices, and only a host that builds its family's ROCm build stops.

Lemonade's pod holds every label's conversations in flight and runs engine builds it didn't build itself, so it should have no way out. Only downloads need the internet, and a Job that exits holds no conversation.

## The gateway

The gateway is Lemonnetes's own Rust program, and the only way in. It terminates TLS, checks each request's key, picks the engine by the key's label, checks the request's fields, and streams the answer back. Control runs in the same process: a library that reads people, keys, models, and engines from the Kubernetes API and decides each request. It sees metadata, never prompts. The gateway runs as one Deployment, with one replica and a `Recreate` rollout, so a restart is a short outage of the front door. Two replicas would each admit an engine's full `engineParallel`, so Lemonade would get twice that and queue the excess where the gateway can't see it. Kubernetes restarts it when it stops answering its liveness probe, which it answers in plain HTTP on a port of its own that only its node reaches, so neither a stalled API server nor a TLS port whose every connection is taken restarts it.

The gateway is on by default, and `gateway.enabled=false` keeps Lemonade's own Service instead. An install names its models from the chart's pinned catalog, or declares them in full. When values don't set them, the node is the cluster's only Node, the certificate names that node's InternalIP and ExternalIP, and each chat model gets one engine, for keys with no tags, at a `ctxSize` of 4,096. A model's first request loads it. The chart's certificate also always names the gateway's Service names inside the cluster, and `localhost` and 127.0.0.1, where `l8s forward` serves it.

Control defines five custom resources:

- a **User**: a person and the tags they're cleared for;
- a **Session**: one key, stored as its SHA-256, with its person, its label, and its expiry;
- a **Model**: Lemonade's definition of a model, with each file's pin, and with several hosts, an `Available` condition that says whether the registry holds every image of it;
- a **ModelDeployment**: an engine, a model served for one label;
- a **Tool**: an MCP server that keys reach through `/mcp` ([below](#tools)).

The API server refuses any change to a ModelDeployment, and to a Model's source, checkpoints, or approvals, so no engine's label changes while it holds a prompt cache: a new label is a new engine.

### A gateway of Lemonnetes's own (on main)

Lemonnetes's decisions read its own Users and Sessions, and no existing proxy made them without a plugin of Lemonnetes's own. Checked:

- **Envoy 1.40.2 and agentgateway 1.7.0** each needed a 740-line Rust plugin in front of control, and added 3.1 and 3.5 ms to the first token at p50 (on the Strix Halo's CPU, with Qwen2.5-0.5B, mostly single runs). The plugin, the queue, and the cuts would still be Lemonnetes's own, so a proxy would replace only the HTTP and TLS layer, which maintained Rust libraries (hyper, rustls, and tokio-rustls) already provide. Envoy also failed open: when the plugin refused a 5 MiB message and closed its stream, Envoy forwarded the request by the client's own routing header.
- **agentgateway** also documents that "a request that is already in flight when you delete a key can still complete". In the same tests it ended cut streams without an error event, and let the engine generate 1,500 tokens over 5 cut streams, against 31 through Envoy. Its default request log records the URL path, where a test canary appeared once.
- **Envoy Gateway's** API-key filter keeps keys in plain text in a Secret, and it adds a controller and two sets of CRDs to every single-host install. Two credentials with the same value make every route the policy covers answer 500 (read at v1.10.0).
- **The Gateway API Inference Extension and the llm-d router** don't wait for a slot among a subset of trusted engines; llm-d closed [issue 3077](https://github.com/llm-d/llm-d-router/issues/3077) by deprecating endpoint subsetting, which it plans to remove in v1.3 or later ([issue 4759](https://github.com/llm-d/llm-d-router/issues/4759)). On kind, requests with no body, such as `GET /slots`, skipped the Endpoint Picker's filters and reached any engine.
- **Traefik's** ForwardAuth can't choose the backend or cut a stream, and its JWT, OIDC, and API-key middlewares come only with Traefik Hub.

Lemonnetes's gateway could give way to agentgateway and the llm-d router once llama.cpp takes a cache key per request, and agentgateway ends a revoked key's answers in flight with an error event.

On a Strix Halo's GPU, the gateway added 0.7 ms at the median to a streamed request's first event, one request at a time ([findings](findings.md#on-a-strix-halos-gpu-the-gateway-added-07-ms-at-the-median-to-a-streamed-requests-first-event-tls-handshake-included)).

### HTTPS, and what trusting its certificate means (on main)

The gateway serves HTTPS on port 13308. What a client that trusts Lemonnetes's certificate also trusts depends on where the certificate comes from:

- **With cert-manager installed,** a CA of the install's own signs the gateway's certificate. The CA carries `nameConstraints` built from the certificate's names and addresses, so it can vouch only for those addresses and those names, `localhost` among them, subdomains included. cert-manager doesn't check a certificate's names against its CA's constraints, so the chart builds both from one list. Helm's `genCA` can't add `nameConstraints`, so a constrained CA needs cert-manager.
- **Without cert-manager,** the chart makes a self-signed certificate, with no CA, valid for 825 days, the longest Apple's platforms accept, and keeps it across upgrades, so trusting it trusts that one certificate.
- **With `tls.existingSecret`,** the operator brings the certificate and its CA, and Lemonnetes doesn't constrain what that CA may vouch for.

In every case, the client must still check that the certificate names the address it connects to.

### A LoadBalancer facing the LAN (on main)

The gateway's Service defaults to `LoadBalancer`, and the docs give a table of load balancers per distribution. The gateway authenticates every request, and is built to face the LAN.

### A key per person (on main)

A key is `l8s-` followed by 32 random bytes in hex. An operator runs `l8s key create` under their own Kubernetes credentials, acting in the `l8s:operators` group as kubectl's `--as-group` does; it checks the label against the person's clearance, creates the Session, and prints the key once. Lemonnetes keeps only the key's SHA-256, as the Session's name. Clients send the key as `Authorization: Bearer` or `x-api-key`, on every route. Lifetimes are capped install-wide, at 30 days by default. An admission policy lets only the `l8s:operators` group create Sessions, so the API server's audit log names who issued each key. An admission policy can't read another object, so the clearance check runs in the CLI, and again in control at every request. A Session is owned by its User, so deleting the User deletes its Sessions. That deletion runs later, and a User created again under the same name has a new UID, so control also checks each Session's owner by UID.

The CLI is a Rust binary, so it runs on Windows too, where a kubectl plugin script would lack bash and `sha256sum`.

### Open WebUI in the cluster (on main)

Open WebUI runs from its own chart, with values Lemonnetes ships and tests, in a namespace of its own under restricted Pod Security. Its server sends one key to the gateway for all of its users, so they share one person and label: a key per person would need its direct connections from each browser, which need CORS ([roadmap](../ROADMAP.md#more-routes)). So a team runs one Open WebUI per person, or per group that may share a key. A NetworkPolicy lets it reach cluster DNS and the gateway only, it trusts the gateway's CA for its model and tool connections, and offline mode turns off its update checks and downloads. It keeps accounts and chats on a volume of its own, a risk [security.md](security.md) states.

Checked instead:

- **Kubernetes ServiceAccount tokens.** Checking one costs a TokenReview, an API round trip, per request, or an offline check that accepts the token until it expires, even after its ServiceAccount is deleted.
- **Dex, Keycloak, and Authelia** handle logins, not keys that apps hold.
- **Authorino and Envoy's ext_authz** check a request once, when it starts.
- **LiteLLM and Portkey** issue keys, but have no labels or clearances.
- **A policy engine.** The label check is a subset test, written in control; OPA would add a second process.

### Routing by the key's exact label (on main)

For each request, control lists the ready engines whose label equals the key's label exactly and that serve the model asked for. The gateway sends the request to one of them and rewrites `model` to that engine's per-label name in Lemonade; the answer, and each event of a streamed one, gets back the name the client asked for. Nothing a client sends changes the label. An engine counts as ready only when every ready endpoint of its Service, in any of its EndpointSlices, is on the engine's node, and the gateway connects to that endpoint's address, never the Service's name, so a pod that becomes ready on another node before control's watch sees it takes no request. With engines of one label on several hosts, the gateway keeps each key's requests on the engine it last used while that engine admits them, running or waiting, so the key's prompt cache holds even while another engine is idle; it remembers the last engine of up to 1,024 keys. Otherwise it takes the engine with the most free slots, and among engines equally free, the one the fewest keys last used, so keys that start one at a time spread across idle engines. It takes the request's place in that engine's admission as it chooses, and when another request took the last place first, chooses again among the rest; a shuttle test runs requests racing for the last places under thousands of schedules.

### The routes (on main)

The gateway serves chat completions, the model list, the Responses API, Anthropic's Messages API, embeddings (`/v1/embeddings`), reranking (`/v1/rerank`), speech to text (`/v1/audio/transcriptions`), text to speech (`/v1/audio/speech`), and image generation (`/v1/images/generations`), and nothing else of Lemonade's API. It also serves tools, at `/mcp` ([below](#tools)), never Lemonade's own `/mcp`. Each routes by the key's label, to an engine per label. An answer that isn't streamed is cut off with `engine_answer_truncated` past 8 MiB, such as a long reading as a WAV file. Lemonade's routes that take an image, such as image edits, and streamed speech aren't served.

Speech to text takes a multipart form, as OpenAI's clients send it. The gateway reads the form and sends Lemonade one it builds anew, from the fields it allows, with the file's name cut to its extension, so Lemonade sees only what the gateway checked. Lemonade's route reads only the uploaded bytes, never a path on the server, so the audio reaches whisper.cpp's decoding in Lemonade's pod, a risk [security.md](security.md) states. An upload, like every request body, is at most 16 MiB.

The gateway serves `/v1/messages` because Claude Code takes no OpenAI format from a gateway: it takes Anthropic's Messages API, Amazon Bedrock's InvokeModel, or Google Cloud's rawPredict, and Lemonade serves the first. It's a pass-through, like chat completions: the gateway refuses the same fields as on every route ([below](#field-rules-per-route-on-main)), sets the model, and adds the label header. Everything else, including `thinking`, `cache_control`, `metadata`, blocks it doesn't know, such as documents, and images, goes to Lemonade, whose converter uses only what it names. The converter maps Messages to chat completions and back, with tools, images, and streamed tool-call deltas; it drops `thinking`, `metadata`, and `context_management` with a warning, and ignores `cache_control`. Lemonade drops images inside tool results, with a warning, so a Claude Code session survives reading an image file; it hands images in a person's own message to the engine, which reads them if the model has vision. So a pasted image reaches the engine's image decoding, a risk [security.md](security.md) states. A text-only model refuses it: a base64 image in a person's message to Qwen3-0.6B, through Lemonade 2026.48.3, got Lemonade's HTTP 500, "image input is not supported", with a hint to provide the model's `mmproj` file. A vision model declared with its `mmproj` file reads the image. Neither Lemonade nor the gateway serves `/v1/messages/count_tokens`, and Claude Code ran without it in the trial.

On `/v1/messages`, refusals come in Anthropic's error shape. Lemonade sends nothing while the engine reads the prompt, so the gateway sends Anthropic's `ping` event each second Lemonade is silent, and ends the stream as cut off only after at least 10 minutes of silence. Claude Code can send its reminders as `system` messages in mid-conversation, which Lemonade's converter would drop with a warning; the gateway refuses such a message in the words Claude Code's own fallback recognizes, so Claude Code retries with the reminders in user turns.

llama.cpp has a Messages route of its own, but Lemonade's converter works for every recipe that implements chat completions, through one route.

### Field rules per route (on main)

On every route, `/v1/messages` included, the gateway refuses the top-level fields that belong to the operator (`ctx_size`, `n_ctx`, `lora`, and any field ending in `_args`) and the cache and slot controls (`cache_prompt`, `n_cache_reuse`, and `id_slot`, which picks an engine's slot), and passes every other field to Lemonade. Lemonade hands request fields on to the engine, so these would let a client steer it: `ctx_size`, for one, reloads a model.

- **Refusals, not an allowlist:** The rules name what to refuse rather than what to allow, because Lemonade translates fields for each engine, and an allowlist would have to follow every engine's fields and Lemonade's; the cost is that a new field that steers an engine passes until the list names it.
- **Two fields that pass:** Two fields that touch the cache or the context pass: `cache_salt`, which vLLM mixes into its prefix cache's hashes, so it only narrows sharing within the label's engine; and `n_discard`, whose negative values made llama-server write out of bounds until llama.cpp clamped it (CVE-2026-21869), a fix in every llama.cpp build Lemonade 2026.48.3 and 2026.49.0 pin.
- **The Responses API:** On the Responses API, the gateway also refuses references to stored responses and items, and forces `store` off.
- **The other engines' routes:** The other engines' routes are the exception, since each serves one kind of engine: each takes only the fields Lemonade's API reference lists for each, less `ctx_size`, and refuse any other with `field_not_served`, so OpenMOSS's voice cloning (`reference_wav_b64`), llama-server's own embedding fields, and any field Lemonade adds later stay out until the gateway allows them.
- **The work one request starts:** One Lemonade pod holds every label's engines, so the gateway also bounds the work one request starts, and refuses more with `field_out_of_range`: one image a request, of 256, 512, 768, or 1,024 pixels a side, in at most 50 steps (diffusers' default; Lemonade's stable-diffusion.cpp models default to 20 at most), and at most 4,096 characters of text to speak, at a speed from 0.25 to 4, OpenAI's limits. Kokoro's audio grows as the speed falls: on Lemonade 2026.48.3 on the CPU, one sentence at speed 0.01 took 49 s and came to 16.8 MB.
- **Settings hidden in a prompt:** Lemonade passes an image's settings to stable-diffusion.cpp in a `<sd_cpp_extra_args>` block it appends to the prompt, and stable-diffusion.cpp's server reads the first such block, so the gateway refuses a prompt that holds one with `prompt_control`: on Lemonade 2026.48.3, a block in the prompt turned a request for 256x256 into a 128x192 image.

### The label on answers to a valid key (on main)

Once the gateway knows a request's Session, its answer carries an `L8s-Label` header, refusals included, such as `{"version":1,"confidentiality":["finance"],"integrity":"untrusted"}`, valid against a JSON Schema that ships with the chart. `confidentiality` lists the tags of data the answer holds, so an agent harness can track where data flows; `integrity` is always `untrusted`, because a model's output can be steered by its input. No versioned standard for such labels exists yet: the label convention for MCP's `_meta` field shipped behind flags, and Microsoft's FIDES reads principals, not tags. So the header is Lemonnetes's own versioned schema, shaped like the MCP convention. Answers given before the gateway knows the Session carry none: the readiness check, routes and methods it doesn't serve, and missing or invalid keys.

### Bounds before and after the key (on main)

Each engine admits `engineParallel` running requests (4 by default) and 32 waiting; a request that finds no place, or waits 30 s for a slot, gets 429 `engine_busy` with `Retry-After`. Before it checks a key, the gateway gives a client 10 seconds to send its headers, lets one address hold at most 64 of its 512 connections, and holds at most 128 MiB of request bodies at once. The gateway's pod is Guaranteed and has a PriorityClass. One person or host can't hold the front door or an engine's queue without bound. There's no queue by priority yet: an agent burst can fill an engine's 4 running requests while a person waits, a gap the roadmap's [queue by band](proposals/queue-by-band.md) closes.

There's no cap on output either: the gateway passes a request's `max_tokens` through, so one request can hold an engine's slot for minutes. Claude Code asks for up to 32,000 output tokens. On a Strix Halo's GPU, with the engine alone, Qwen3-4B decodes at 70.19 tok/s after a 2K-token prompt and 41.11 tok/s after a 16K-token prompt ([findings](findings.md#on-a-strix-halos-gpu-with-the-engine-alone-qwen3-4b-decodes-at-7019-toks-and-qwen3-30b-a3b-at-8000-toks-after-a-2k-token-prompt-after-a-16k-token-prompt-the-first-token-takes-16157-s-and-19974-s)), so 32,000 tokens take 456 s at a 2K-token context and 778 s at 16K (derived). [security.md](security.md) states the risk, and a [per-engine output cap](../ROADMAP.md#a-per-engine-output-cap-in-the-gateway) is on the roadmap.

### Revocation (on main)

Closing a key, its expiry, deleting the person's User, or narrowing their clearance refuses the key's new requests at once. If one of control's watches of the Kubernetes API stalls or fails, control refuses everything within 80 seconds. The bound is long on purpose: failing closed refuses every request, so a short one would turn a brief stall of the API server into an outage. Concurrency tests run control under thousands of schedules with shuttle: every request ends exactly once, and nothing is granted after a revocation.

An answer already streaming runs to its end, bounded by its `max_tokens` over the decode rate ([derived above](#bounds-before-and-after-the-key-on-main)). Cutting live answers is the roadmap's [live cuts](proposals/live-cuts.md).

### Audit (on main)

The gateway writes one content-free JSON line per decision to stdout, with OpenTelemetry's field names where they exist, a tool call's tool among them, never its arguments. The cluster's log collector ships them off the host, and must rejoin lines the container runtime splits, at 16 KiB on containerd. Without a collector, they share the kubelet's log rotation, 5 files of 10 MiB by default. Root on the host controls the writer, so the lines carry no hash chain, and tamper evidence belongs to the collector. Lemonnetes keeps no log of its own.

## Tools

Keys reach shared tools through the gateway's `/mcp`, in MCP's streamable HTTP, from chat apps such as Open WebUI and from agents such as Claude Code. The gateway checks the key and sets the session's tags; agentgateway, an existing MCP proxy, sends each call to its tool's server only if the tool is approved for every one of those tags. The code runner and the docs fetcher are the first tools. They're the first and third of four parts that the [tools proposal](proposals/tools.md) describes; per-label tool servers and approvals follow.

```mermaid
flowchart LR
  client["A chat app or an agent"] -->|"HTTPS /mcp, a key"| gateway["Gateway"]
  gateway -->|"l8s-tags, from the key's Session"| agw["agentgateway"]
  agw --> runner["Code runner"]
  runner -->|"claims, runs in, deletes"| sandbox["A sandbox per call: no network, no token"]
  agw --> fetch["Docs fetcher, public sessions only"]
  fetch -->|"CONNECT"| proxy["Egress proxy: listed hosts, port 443"]
  proxy --> internet["The internet"]
  control["Control, in the gateway"] -->|"its configuration, from the Tools"| agw
```

### A Tool, and the sessions it serves (on main)

A Tool names its server, a Service in the gateway's namespace; states whether it reaches the internet, holds a credential, or has side effects; lists the tags it's approved for; and sets its isolation, `perCall` or `perLabel`. It may also replace the descriptions its server gives its tools, by each tool's name, so a model reads what this install lets a tool do. The API server keeps all but the descriptions fixed, as it does a Model's approvals: a new label is a new Tool. Its name is the prefix of its tools' names, as agentgateway gives them, such as `code-runner_run`.

A tool serves a session whose every tag it's approved for: a code runner approved for `[finance, legal]` serves `{}`, `{finance}`, `{legal}`, and `{finance, legal}`. An engine serves exactly one label because it keeps a prompt cache; a per-call tool keeps nothing between calls. A tool that reaches the internet serves public sessions only, whatever it's approved for. So its one server is its per-label instance, and control accepts it as `perLabel`. Until per-label instances are built, control refuses any other `perLabel` Tool, with the reason in the Tool's status, so no rule looks enforced while it isn't. Each Tool's status says whom it serves, and whether its Service has a ready endpoint.

### `/mcp` on the gateway (on main)

`/mcp` takes POST, each request one JSON-RPC message, and DELETE, which ends an MCP session. An MCP session belongs to the key that began it: the gateway refuses it to any other key, and forgets it after 30 minutes unused, as agentgateway does, so the client begins a new one. GET, which opens a stream for the server's own messages, gets 405 with `Allow: POST, DELETE`, as MCP allows: no tool sends such messages yet, and what a tool sends during a call comes on that call's own stream. MCP's Python SDK 2.3.0, which Open WebUI pins, tries the GET twice, a second apart, then stops; the gateway logs and audits neither try. Passing GET on instead would hold an idle stream open for each session, which agentgateway answers with 200 and keeps open, and which would outlive a revoked key. The gateway builds the request to agentgateway afresh: it passes `Accept`, `Mcp-Session-Id`, and `MCP-Protocol-Version` on, keeps the key, and sets `l8s-tags` to the key's tags and `l8s-caller-kind` to its caller's kind, so no such header a client sends reaches agentgateway. agentgateway passes a request's headers on to tool servers, and the code runner refuses a call that comes without the caller's kind, so the end-to-end tests, which call it through both, show the header arrives. The caller's kind is `person`, `agent-supervised`, `agent-unattended`, or `unknown`, never an identity; Sessions don't record it yet, so it's `unknown` until agents' keys arrive.

A body is one JSON-RPC 2.0 object of at most 1 MiB, with only JSON-RPC's own fields. The gateway reads only its top-level fields and a call's tool name, and never parses `params` or a call's arguments, so a body takes no more memory than its own size. The gateway refuses a batch: MCP's streamable HTTP has taken none since its 2025-06-18 revision, and a batch would carry several calls past one decision. It passes the methods tools need, `initialize`, `ping`, `tools/list`, `tools/call`, and their notifications, and responses to agentgateway's own requests; resources, prompts, completions, logging, and sampling wait until a tool needs them. MCP's 2026-07-28 revision replaces `initialize` with `server/discover`, which the gateway doesn't pass yet, so a client speaks the 2025-11-25 revision or an earlier one. For each `tools/call`, control decides from the tool its name starts with, before the call leaves, and writes the decision to the audit log; a refused call comes back as a JSON-RPC error, so the model reads why. Answers carry the `L8s-Label` header, as on every route.

### agentgateway behind the gateway (on main)

agentgateway v1.8.1 runs standalone, a Deployment with a configuration file and no CRDs or controller. Control writes that file into a ConfigMap from the Tools: one route, `/mcp`, to every Tool control serves, each allowed by a CEL rule on the tags header, such as `request.headers["l8s-tags"].split(",").all(t, t in ["finance", "legal"])`. agentgateway applies the same rules to `tools/list`, so a session lists only the tools it may call. A Tool's descriptions become one more policy on the route, an expression agentgateway runs on each `tools/list` answer, which replaces the description of each tool named. The file changes only when a Tool does; the kubelet updates the mounted ConfigMap up to about a minute later, and agentgateway then reloads it, while control refuses a call to a deleted Tool at once. CI checks both.

agentgateway skips a tool server that doesn't answer, where by default one would fail every session's `initialize`, and waits up to 600 seconds for a tool's answer, as the gateway waits for agentgateway, where by default it waits 10. A NetworkPolicy lets only the gateway reach it, since it trusts the tags header, and lets it reach only tool servers, whose pods carry `l8s.io/tool-server: "true"`, and DNS. Its pod resolves with `ndots` at 1, so a tool server's name is looked up as given first, not after each of the host's search domains, which a network may answer slowly or not at all. It seals its MCP session IDs with a key from a Secret the chart makes and keeps.

Checked instead:

- **A route per label with a live key.** A new label's first key would wait up to a minute for the kubelet; the rule per tool doesn't.
- **agentgateway's controller, through the Gateway API.** Its 1.3.1 CRDs fail on K3s 1.37, with 51 CEL rules over the cost budget; 1.4.0 and later install, but the standalone binary needs neither CRDs nor a controller.
- **kmcp 0.4.0 and ToolHive 0.73.0,** operators for MCP servers: kmcp has no tool allowlist or egress fields, and ToolHive's broker and authorization repeat the gateway's and agentgateway's.

### The code runner (on main)

The code runner is Lemonnetes's own MCP server, in the gateway's image, built on the MCP project's Rust SDK and kube. No open-source MCP server ran each call in a fresh sandbox: agent-sandbox's own lets the model create, name, and keep sandboxes across calls, and Pyodide-based servers run code in their own process. Its one tool, `run`, takes a Python program or a shell script. Each call:

1. claims a sandbox from an agent-sandbox v1.0.12 warm pool, which hands each claim a pod no call has used, one it started ahead or a new one;
2. waits until the sandbox is ready, which it is only once it reaches neither cluster DNS nor the internet ([below](#a-sandbox-per-call-on-main));
3. writes the program to its stdin through the API server's exec, so the sandbox has no port of its own, and the sandbox saves all of it to `/tmp` before running it, since an exec whose program exits with more of its stdin unread than the node buffers never ends;
4. returns the exit code and the first 64 KiB of stdout and of stderr, with their full sizes, even if the program exited before reading all of its code; a program that runs out of time returns what it wrote until then, and Python runs unbuffered, so that's what it printed;
5. deletes the claim, which deletes the pod at once, with no grace period, trying again for up to 3 tries; a call dropped at any point, from the claim's creation on, still deletes it.

A program runs for at most `tools.codeRunner.runSeconds`, 30 by default and at most 480, so a call ends before the gateway stops waiting at 600 s, and the runner runs `tools.codeRunner.parallel` at once, 4 by default, answering more with a busy error. The gateway lets one key run 2 tool calls at once, and answers a third with 429, so one key can't hold every run. When a call's client leaves, or cancels it, the runner stops and deletes its sandbox at once. A claim carries a shutdown time, so agent-sandbox deletes it if the runner stops first. The runner is stateless and answers in JSON; it sees every label's programs and output in flight, and keeps none. Only agentgateway reaches it, and it reaches only the API server and cluster DNS. With several hosts, it runs on the server, beside the gateway, since it runs from the gateway's image, and so do its sandboxes, so model-written code never runs on a workstation; agentgateway's image is public, so its pod pulls it wherever it lands. It logs each sandbox's start time, each call's exit code, and its caller's kind, never the program or its output.

The pool keeps `tools.codeRunner.warmSandboxes` sandboxes waiting, 1 by default, so a call usually takes one whose policy already applies. In kind on a Strix Halo's CPU, shared with other users, a call 5 s after the one before ran 63 ms after its claim, with one sandbox waiting; with none waiting, a sandbox was ready a median of 2.90 s after its claim, against 0.90 s without the network check, when the check tried each address for 0.3 s; it now tries each for 2 s, so a slow path doesn't read as cut off, which adds up to about 3.4 s (derived, not measured) ([findings](findings.md#a-new-sandbox-reached-the-internet-and-the-api-server-before-its-networkpolicy-applied-waiting-until-it-reaches-neither-cluster-dns-nor-the-internet-made-a-sandboxs-start-290-s)).

### A sandbox per call (on main)

Sandboxes run in a namespace of their own, `<namespace>-sandboxes`, shortened with a hash when that would pass 63 characters, under restricted Pod Security, denying all traffic, with a pod quota, so the runner's right to exec reaches only them.

- **The pod:** Each is a pod with no service-account token, no service links, a read-only root, a 64 MiB `/tmp` in memory, counted against its memory limit, CPU and memory limits, and no grace period, labeled `l8s.io/caller-kind` with the caller's kind from the gateway; agent-sandbox takes that label once its controller allows the `l8s.io` domain. agent-sandbox's own NetworkPolicy lets sandboxes reach the internet, so the template sets it to deny everything.
- **Ready only once cut off:** A network plugin may apply NetworkPolicy to a new pod only after its network is up: in kind, a new sandbox's first connections reached the internet and the API server before its policy applied, while an older pod in the same namespace was blocked. So a sandbox's readiness check, run once a second, passes only once the sandbox reaches neither cluster DNS's Service, which leads to pods, nor the internet, and the runner runs a program only in a ready sandbox.
- **Which addresses it tries:** The API server is no canary: some network plugins always admit a pod's traffic to its node, where the API server may run, and in kind it was refused about a second before the others. Nor is the nameserver in the sandbox's `resolv.conf`, which with NodeLocal DNSCache is a cache on the node: the chart reads cluster DNS's Service address at install, from kube-system's Service labeled `k8s-app: kube-dns`, or takes it from `tools.codeRunner.sandbox.dnsServiceIP`. NodeLocal DNSCache's iptables mode also answers on that address from the node, so under a plugin that always admits node traffic no sandbox would become ready: the check fails closed.
- **Cluster DNS, checked first:** A sandbox that can't reach cluster DNS shows its policy applies only while cluster DNS answers, so before each call the runner checks that it answers the runner's own pod, and refuses the call if it doesn't.
- **Installing agent-sandbox:** A cluster admin installs agent-sandbox first, from its release's manifest; the chart doesn't bundle it, since Helm never upgrades a dependency's CRDs.

The sandbox is a container, not a VM, so it shares the host's kernel, a risk [security.md](security.md) states. `tools.codeRunner.sandbox.runtimeClassName` runs it under a VM runtime class once one is installed, as the [Firecracker proposal](proposals/firecracker-agents.md) describes.

### The docs fetcher (on main)

The docs fetcher fetches pages, as Markdown, from the hosts an operator lists in `tools.docsFetch.hosts`: a name, such as `kubernetes.io`, or `*.` and a domain for every name under it. With no hosts, the chart makes none. It reaches the internet, so it serves public sessions only, as one `perLabel` instance, and its answers carry the label header with `integrity` `untrusted`, as every answer does. Its tool is `docs-fetch_fetch`.

It's the MCP project's own fetch server, mcp-server-fetch 2026.11.27, unchanged, in an image Lemonnetes builds from its wheels, each pinned by hash, on distroless Python. The server checks every request against the list, redirects and robots.txt fetches included; honors robots.txt; refuses private addresses; reads at most 5 MiB of a body; and returns 5,000 characters at a time by default, from an offset the model gives. It runs without Node.js, so it simplifies HTML with readabilipy's Python extractor, which keeps headings, text, and tables but drops link targets: of the links in a kubernetes.io API reference page and a helm.sh guide, it kept none of 51 and none of 18. docs.github.com answered in Markdown, which the server asks for first, and kept 235. A model still fetches URLs it knows, and the tool's `raw` argument returns a page's HTML, links included. The server's own description says the tool reaches the whole internet, and its refusal names only the host it refused, so the chart replaces the description with one that names the listed hosts. A call control refuses, such as one from a key with tags, counts in the gateway's metrics under its refusal, `internet_tool_public_only`; the fetcher's own refusals, of an unlisted host, a page robots.txt disallows, or the proxy's 403, are answers the gateway doesn't read, so they count as `ok`, as a program the code runner runs counts whatever its exit code.

The MCP project calls its servers reference implementations, not production-ready, so the network enforces the list too. The fetcher reaches only cluster DNS and an egress proxy, Envoy 1.40.2, whose configuration the chart writes from the same list. The proxy tunnels with CONNECT only to port 443 of a listed host, answers 403 to anything else, plain HTTP included, and ends a tunnel after 60 seconds. It reaches only cluster DNS and port 443 outside `egress.excludedCIDRs`, by default the private, shared, loopback, link-local, IETF protocol, benchmarking, reserved, and NAT64 ranges, so a listed host that resolves to the cluster or the LAN is refused too. Only agentgateway reaches the fetcher, and only the fetcher reaches the proxy. With several hosts, both run on the server, beside the gateway. CI checks each path from a pod with the fetcher's labels: a listed host through the proxy, an unlisted one, another port, plain HTTP, a listed name that resolves to the API server, and the internet without the proxy. Envoy keeps a failed DNS lookup for 60 seconds by default, so one slow answer would refuse a listed host for a minute; the proxy tries again after 1 second, backing off to 10.

Checked instead:

- **Squid and tinyproxy** as the proxy: a 2023 audit reported 55 vulnerabilities in Squid, 35 of them unfixed when it was published, and tinyproxy 1.11.1 had a use-after-free that ran an attacker's code, CVE-2023-49606.
- **The [DNS allowlist](proposals/dns-allowlist.md) alone:** a compromised fetcher could still connect to any address it knew.
- **A fetcher of Lemonnetes's own,** in the gateway's image: about 300 lines of Rust that would repeat the MCP project's allowlist, address guard, size cap, and robots.txt handling.
- **Web search,** through SearXNG or a search API: SearXNG scrapes search engines, which makes it unreliable, and an API needs a key and a bill. Both stay options.
- **A site's own search:** kubernetes.io's runs in the browser, with Pagefind and Google's search, and helm.sh's is Algolia's, on another host. docs.github.com's JSON search answers a fetch once its host is listed.

### Metrics and the dashboard (on main)

The gateway serves Prometheus metrics in plain HTTP on a port of its own, 13310, apart from the front door, and they take no key. The chart's NetworkPolicy opens that port only to Prometheus's pods in `metrics.namespace`. They count requests by route, `/mcp` among them, the key's tags, and outcome; the prompt and completion tokens each engine's answers report; the time from a request's arrival to the first generated output of its streamed answer, for agents, whose requests offer tools, and for chat, so a chat app that offers its tools with each request, as Open WebUI does with native function calling, counts as an agent; the time to the end of each answer, by route; the requests each engine is running and holding, and how long each waited for a slot; the bytes of request bodies held against the gateway's budget; whether control is current; when the served certificate expires; and the Users and Sessions control knows. No metric's label names a person, key, Session, or request, or carries a prompt or an answer, and an end-to-end test sends a marker through every route and checks that neither the log nor the metrics hold it or any key. Lemonade's own `/metrics` needs its `api-key`, so the gateway reads it with the key it already holds and serves it at `/metrics/lemonade` on the same port, keeping only the labels that name a model or an engine's kind and adding the engine's Service: Prometheus never holds a Lemonade key.

Deleting a User revokes it, so a mistaken mass delete cuts a team off with no error anywhere. With the gateway's PodMonitor, the chart adds a PrometheusRule whose `L8sUsersDropped` fires when more than half of a namespace's Users are deleted within an hour. Its other alerts: `L8sCertificateExpiring`, once the served certificate has been within 30 days of its end for an hour, past cert-manager's renewal; `L8sControlStale`, once control has refused everything for 2 minutes; `L8sInvalidKeys`, at more than 1 request a second with an unknown key for 5 minutes, which no person reaches by hand, since the OpenAI and Anthropic SDKs don't retry a 401, and which no guess can turn into a hit, since keys are 256 random bits; and `L8sLemonadeUnreachable`, once the gateway hasn't reached an engine Service's Lemonade for 5 minutes.

- **What it installs:** The [dashboards playbook](playbooks/dashboards.md) installs kube-prometheus-stack, for one Prometheus, its operator, node-exporter with its drm and hwmon collectors, which read AMD GPUs' busy time and memory and the hosts' temperatures and power, kube-state-metrics, which reads the nodes, and the pods, Jobs, Models, and ModelDeployments of Lemonnetes's namespace and its own, and the kubelets' cAdvisor, for each pod's CPU and memory, and Perses, which draws the chart's dashboard. Both come from their own charts, pinned by version and image digest. Perses, not Grafana, because its dashboard is a file the chart ships and it needs no database server.
- **Who reaches it:** Perses runs read-only, with no accounts, and opens only through a port-forward. NetworkPolicies let only Perses reach Prometheus, only Prometheus reach node-exporter, kube-state-metrics, and the operator, and no pod reach Perses.
- **No names of people:** kube-state-metrics reads no other namespace, since a pod's name there, such as a workspace's, can name a person, and no Users or Sessions, whose names do. cAdvisor's relabeling keeps pod names only in Lemonnetes's, the monitoring stack's, and Coder's server's namespaces; workspaces and Open WebUI keep only their pods' UIDs, sorted into a scope before Prometheus stores them.
- **The View:** Recording rules in the monitoring stack's values sort every other pod, once for the cluster, by their component, or a sandbox by the kind of its caller, so the dashboard's View splits each host's CPU and memory between serving (Lemonade and its engines, which serve chat and agents at once), people's work, agents' work, supervised or unattended, unattributed work, which is a tool sandbox whose caller's kind is `unknown`, as every sandbox's is until agents' keys arrive, and Lemonnetes's system, and a component no rule names counts as system.
- **Panels:** A graph shows a quantity over time, a stat how many are ready of how many, and a table only what's wrong, with one row reading None when all is well, so no panel of a healthy, idle cluster is blank. A percentile or a share of requests keeps a 24-hour line beside its 5-minute ones, rather than a zero no request measured.
- **CI:** CI installs the stack with the playbook's commands on kind and on Windows, and requires each of the dashboard's queries to read only metrics Prometheus knows and to answer as its panel needs: data for a graph, one number for each of a stat's, and one row reading None for a table of what's wrong; no query may fail.

## Hosted agents

An agent is a program that calls a model in a loop and acts with tools: it edits files, runs commands, and calls the model again with the results. Lemonnetes hosts the agent and its sandbox through Coder, an existing Helm chart. Each person gets a workspace: a pod built from a Terraform template, reached from a browser. A workspace runs whatever agent its image carries. Claude Code is the documented example, tested by hand, and agents that speak chat completions, such as Goose and OpenHands' CLI, don't need `/v1/messages`. The [Host agents with Coder](playbooks/agents-with-coder.md) playbook installs it, from the values, template, and policies in `deploy/coder/`.

```mermaid
flowchart LR
  browser["A person's browser"] -->|"Coder login"| coder["Coder's control plane"]
  subgraph ns["Workspace namespace: restricted Pod Security, default-deny"]
    ws["The person's workspace pod: the agent, its files, and the person's key"]
  end
  ws -->|"Coder's workspace agent connects out"| coder
  ws -->|"HTTPS on 13308, the key"| gateway["Gateway"]
  ws -->|"53"| dns["Cluster DNS"]
  gateway --> lemonade["Lemonade"]
```

### Coder hosts the agents (on main)

Coder 2.40.0, from its own chart `coder-v2/coder`, hosts arbitrary agents through templates, and the trial hosted Claude Code with no Lemonnetes code: a template of 160 lines and 100 lines of namespace, RBAC, and NetworkPolicy YAML. CI runs the demo's script, `deploy/coder/demo.sh`, on every distribution and on Windows: a check workspace from the same template sends a streamed `/v1/messages` request with one tool through the gateway, using the person's key, and the script checks that the workspace reaches the gateway but not the internet or Lemonade's pod. CI doesn't build or run Claude Code itself. Coder is actively maintained: its last five releases, from 2026-11-24 to 2026-12-01, were on five release lines, and it publishes security advisories.

Checked:

- **Zero to JupyterHub** gives each person a browser terminal with no PostgreSQL, and others have run Claude Code in it against their own base URL. Its user pods need three added settings to meet restricted Pod Security (`runAsNonRoot`, dropped capabilities, and a seccomp profile), and it isn't trialed with Lemonnetes yet.
- **code-server** serves one person per install, so each person would be a Helm release that Lemonnetes manages.
- **kubernetes-sigs/agent-sandbox** runs any image as a sandbox, and leaves the way a person reaches the agent, a terminal or a web page, to the platform built on it, which Lemonnetes would then write. Its default NetworkPolicy allows egress to the internet, and at v1.0.12 a warm pool can't hand out a person's key.
- **E2B** runs on Kubernetes only as a single-node package, and **Docker Sandboxes** isn't open source.
- **OpenHands, kagent, and Mastra** each center on their own agent framework.
- **PrimusClaw** runs agent CLIs in a sandbox for each session, and by design puts the caller's model key in every sandbox, and in ordinary sessions their stored GitHub, Hugging Face, and W&B tokens too. Its sandboxes run under runc by default, its optional egress proxy needs `NET_ADMIN` and `NET_RAW`, which only privileged Pod Security admits, and its chart's defaults request 13.2 CPUs and 33 GiB before any sandbox (read at claw-v0.6.6). **IronClaw** runs as a single process with its tools sandboxed in WebAssembly, and has no Kubernetes packaging; its last release, 1.4.1, is from 2026-09-29, with updates to its WebAssembly runtime unmerged since.

Coder's core is AGPL-3.0, and Coder needs PostgreSQL 11 or newer and ships none. So Lemonnetes doesn't make Coder's chart a dependency, which `helm package` would bundle into Lemonnetes's chart. Operators install Coder from Coder's own chart, with a values file Lemonnetes ships and tests. Coder's free tier caps "Active Coder Agents" at 5, which, by Coder's docs, counts Coder's own agent product, not agents run in workspace templates; Coder hasn't confirmed that in writing. The release's licensing check covers both.

### Coder's Kubernetes template (on main)

Workspaces come from a Kubernetes template, `deploy/coder/template` (Terraform, with the `coder/coder` and `hashicorp/kubernetes` providers). Coder's Docker template needs the host's Docker socket, which is root on the host; the Kubernetes template needs only the right to create workspaces in one namespace. Coder's own Agents, Chats, and Tasks products run Coder's own agent loop, not other agents, so Lemonnetes doesn't use them.

### Coder's control plane (on main)

Coder's control plane, coderd, provisions workspaces and relays people's browser sessions to them. It runs with one replica, telemetry off, PostgreSQL on a persistent volume, and a ServiceAccount that creates Deployments, pods, and PVCs only in the workspace namespace, through a Role that Coder's chart makes there. More replicas are a Coder Enterprise feature. Coder's guidance for its control plane is 2 CPUs, 4 GB of memory, and 20 GB of disk; its footprint beside the engines on one host, and what it needs to reach outside the cluster, aren't measured yet.

### The hardened workspace pod (on main)

A workspace is one pod in a namespace that enforces restricted Pod Security: uid and gid 1000, `runAsNonRoot`, seccomp `RuntimeDefault`, no privilege escalation, every capability dropped, no ServiceAccount token, and a PVC for the home directory. The template sets `runAsNonRoot` in the container's own block: otherwise the `hashicorp/kubernetes` provider writes `false` there, and Kubernetes refused the trial's first pod.

The sandbox is a plain container, not a VM. Kata Containers and Firecracker need `/dev/kvm`, which no option gives on every distribution and on Windows, and Kata and gVisor each need a RuntimeClass and containerd configuration on every node. kata-deploy 4.4.0 needs a machine ID and systemd on the node, and finds K3s only through its systemd unit, which the K3s-in-Docker test cluster lacks, so Kata isn't measured here. Agents in Firecracker microVMs are on the roadmap, with a [worked-out design](proposals/firecracker-agents.md). Meanwhile agents share the host's kernel, a risk [security.md](security.md) states.

### User namespaces where supported (after the release)

With `hostUsers: false`, the pod gets its own user namespace, so root inside it maps to an unprivileged user on the host, and an escape that relies on root's identity lands with no privilege on the host. A kernel or container-runtime exploit can still escalate, as [security.md](security.md) states. The workspace is to set it on the distributions that support it, checked on each, with the docs listing the results; today's template doesn't, so workspaces aren't user-namespaced. The typed Terraform provider doesn't expose `host_users` ([terraform-provider-kubernetes issue 2818](https://github.com/hashicorp/terraform-provider-kubernetes/issues/2818)), so the template will write the pod with `kubernetes_manifest`. On kind, every user-namespaced pod failed to start (`error mounting "sysfs" to rootfs at "/sys": operation not permitted`), because kind mounts files over the node's sysfs, so the kernel won't mount sysfs in a user namespace there ([kind issue 3436](https://github.com/kubernetes-sigs/kind/issues/3436)); a second sysfs mount on each node works around it, which wasn't tried. User namespaces are beta, on by default, in Kubernetes 1.35, and stable from 1.36.

### The agent comes in the image (on main)

The workspace image carries the agent, pinned: Claude Code 2.1.334's Linux build from npm, `@anthropic-ai/claude-code-linux-x64`, checked by its SHA-256, on `debian:trixie-slim` by digest. Claude Code's license doesn't let others redistribute it, so Lemonnetes publishes no image with it, and the operator builds the image from `deploy/coder/claude-code`. Nothing installs when a workspace starts, since the workspace has no internet.

### Claude Code's settings (on main)

The template sets:

- `ANTHROPIC_BASE_URL` to the gateway, and `ANTHROPIC_AUTH_TOKEN` to the person's key, which Claude Code sends as `Authorization: Bearer`;
- `L8S_KEY` to the same key, for the headers of Claude Code's connection to `/mcp`, where it leaves `ANTHROPIC_AUTH_TOKEN` empty;
- `ANTHROPIC_MODEL`, `ANTHROPIC_DEFAULT_OPUS_MODEL`, `ANTHROPIC_DEFAULT_SONNET_MODEL`, `ANTHROPIC_DEFAULT_HAIKU_MODEL`, and `CLAUDE_CODE_SUBAGENT_MODEL` all to the label's one model, so Claude Code's background calls don't need a second engine and a second weight copy;
- `CLAUDE_CODE_MAX_CONTEXT_TOKENS` to the engine's context for one request, since Claude Code assumes 1,000,000 tokens for a model it doesn't recognize, and `CLAUDE_CODE_MAX_OUTPUT_TOKENS` to 4,096, the room it keeps for an answer inside that context;
- `CLAUDE_CODE_ATTRIBUTION_HEADER=0`, without which the prompt changes on every call and the prompt cache misses;
- `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` and `DISABLE_AUTOUPDATER=1`;
- `NODE_EXTRA_CA_CERTS` to the gateway's CA.

`lemonade launch claude` writes the same model settings. A measurement on a Strix Halo's GPU, with Claude Code calling Lemonade directly, chose the model and checked compaction ([findings](findings.md#on-a-strix-halos-gpu-qwen36-35b-a3b-and-gpt-oss-120b-each-passed-15-of-15-claude-code-tasks-and-recalled-a-planted-code-after-compaction)):

- **Compaction.** Claude Code saw 0 for every usage count, because Lemonade's Messages route doesn't ask llama-server for usage when it streams; llama-server b12233 reports usage when asked with `stream_options.include_usage`, as Lemonade already asks of vLLM, so the fix is a two-line change upstream. Claude Code estimates its context itself, though, and compacts on its own: in the trial, Qwen3-0.6B returned an empty summary, but on the Strix Halo, with Claude Code's context at 24,576 tokens, Qwen3.6-35B-A3B's 3 summaries kept a code planted in the first file it read, and the next turn answered with that code from memory. At that context, Claude Code refused every prompt without sending it until `CLAUDE_CODE_MAX_OUTPUT_TOKENS=4096` was set, since it reserves its default output budget inside the context. At the demo's 32,768 tokens without it, through the gateway on the same GPU, Claude Code compacted in every one of 15 task runs, 12 of them three times, where it stops with "Autocompact is thrashing", and refused some prompts as too long; with it, Claude Code compacted once and the next turn answered with the planted code, and over 15 task runs at those settings it passed every task and never compacted ([findings](findings.md#through-the-gateway-on-a-strix-halos-gpu-with-claude-codes-answers-capped-qwen36-35b-a3b-passed-15-of-15-tasks-at-each-of-four-settings-and-never-compacted-in-60-runs)). So the template sets it.
- **The model.** Over five small tasks, each passed or failed by a test command, 3 times per task per model in randomized order, Qwen3.6-35B-A3B passed 15 of 15, at a median of 28.3 s per run. gpt-oss-120b also passed 15 of 15, at 27.8 s, but loaded, it left 3,076 MiB of the 64,043 MiB of GTT free for anything else on the host. So Qwen3.6-35B-A3B is the demo's model on a GPU host, and Qwen3-Coder-30B-A3B, which passed 14, its fallback. Qwen3-30B-A3B-Instruct-2507 passed 10, and so did gpt-oss-20b, which got 43 HTTP 500 errors from llama-server's output parser and waits on a fix to that parser in llama.cpp; [llama.cpp issue 32624](https://github.com/ggml-org/llama.cpp/issues/32624), open, is a bug on gfx1151 in gpt-oss's tool-call arguments.

### The person's key in the workspace (on main)

Each workspace holds a key owned by its person, at one label. The operator runs `l8s key create` for the person and stores the key in a Secret named for their Coder user ID, which stays theirs when usernames change. The template passes that Secret only to that person's workspaces, as `ANTHROPIC_AUTH_TOKEN`. It needs no Lemonnetes code in Coder. The key then sits in the agent's container, where a steered agent can read it, and coderd and anyone who edits templates can read it too: risks [security.md](security.md) states. A sidecar that holds the key, so the agent's container holds none, is on the [roadmap](../ROADMAP.md#a-key-holding-sidecar). Also considered: the person pastes their key into a sensitive workspace parameter, which Coder stores in PostgreSQL and in its Terraform state.

### Only the gateway, Coder, and DNS (on main)

The workspace namespace denies all traffic by default. Workspaces may reach the gateway on 13308, Coder's control plane (Coder's workspace agent connects out to it), and cluster DNS on 53. So the gateway is the agent's only path to a model, and workspaces can't reach each other or Lemonade. `demo.sh`, in CI on every distribution and on Windows, checks from a workspace that the gateway answers, and that the internet and Lemonade's pod don't.

### Reaching the agent (on main; Coder on the LAN over TLS after the release)

A person logs in to Coder, with Coder's own accounts or OIDC, and opens the workspace's browser terminal, where a button runs `claude`. `coder ssh` and VS Code Remote also work. Coder's Service is a ClusterIP, which the demo reaches through `kubectl port-forward` on 127.0.0.1; a Service facing the LAN over TLS comes after the release.

## Resources

Kubernetes divides CPU and host memory among pods by their requests and limits. It can't see GPU memory, so the operator sizes engines by hand.

### Lemonade's share of the CPU (memory on main, CPU after the release)

Lemonade's pod holds the whole GPU through the GPU vendor's device plugin (AMD's, on the Strix Halo), and requests host memory for its engines. A CPU request sized for prefill comes after the release. Busy agents slow the engine through CPU time, memory bandwidth, and the chip's power budget, and of these, Kubernetes controls only CPU: on a Strix Halo, 48 agents busy in their caches cut decode to 0.740 of the engine alone, and 48 streaming memory cut it to 0.506 ([findings](findings.md#busy-agents-slow-the-engine-even-when-they-move-no-memory-and-more-when-they-do)).

In a stress test on a Strix Halo, 48 synthetic agents, each saturating a vCPU and allocating and filling memory at 88.9 GB/s in total, ran beside Qwen3-4B Q4_K_M (llama-server b12109, `-c 8192`, a 1,995-token prompt and 256 output tokens). Decode fell to 0.667 [0.654, 0.679] of the engine alone: 46.3 against 69.7 tok/s. Raising the engine's CPU weight to 10,000 and capping the agents at 16 CPUs gave 1.229 [1.204, 1.254] of the unmitigated rate: 57.2 tok/s. Both are per-block ratios over 5 randomized blocks, with 95% t-intervals; their Holm-adjusted p-values are 5.6 × 10⁻⁶ and 6.4 × 10⁻⁵. That run wrote the CPU weights by hand, on BestEffort pods; the weights Kubernetes sets from CPU requests and limits aren't tested yet. A CPU request can't reach that weight of 10,000: on K3s v1.37.2, the kubelet sets a pod's weight to 1 + (shares − 2) × 9,999 ÷ 262,142, with 1,024 shares per CPU requested, so a pod requesting 4 CPUs gets 157, against 1 for BestEffort agents, and only a pod requesting all 32 of a Strix Halo's CPUs gets 1,250 (derived). So the 1.229 doesn't carry over to a CPU request.

### Workspaces' share (requests and limits on main, the quota after the release)

Workspaces are Burstable: the template requests 250m of CPU and 512 MiB, with limits of 2 CPUs and 2 GiB. A ResourceQuota on the workspace namespace comes after the release. The CPU limit is the agents' cap above. The memory limit is a value each team sets: published agent sandboxes held a median of 396–635 MB per container at the end of a task (Can et al., arXiv 2611.35212, on 100 SWE-bench Verified and 100 DABStep tasks), and one session peaked at 28 GB during compilation and unit tests (Chang et al., AgentSysBench, arXiv 2608.15127).

### Engines sized under the GPU's memory (on main)

The operator sizes each engine as its weights plus KV cache at its fixed `ctx_size`, from the playbook's [table of measured sizes](playbooks/lemonade-on-kubernetes.md#give-each-person-a-key), and keeps the total under the GPU's memory: its VRAM on a discrete GPU, or the 62.5 GiB GTT cap on a Strix Halo. Kubernetes doesn't help here. On a Strix Halo with Vulkan:

- **GTT is invisible to it.** Loading Qwen3-4B Q4_K_M at 262,144 tokens took 40,155 MiB of GTT, while the pod's `memory.current` rose 158 MiB (one snapshot).
- **Past the cap, an engine spills silently.** A third engine put 21,691 MiB in GTT and 20,091 MiB in ordinary process memory, with no warning, and decoded at 36.9 tok/s against 67.0 for an engine inside GTT (n = 1 each; the engines also differ in context, 262,144 against 131,072 tokens).
- **At agent lengths, the KV cache dominates.** Qwen3-4B's f16 KV cache takes 144 KiB per token, so one 68,000-token conversation takes 9,562.5 MiB (derived from the model's configuration).

A GPU-memory resource that Kubernetes counts is on the roadmap, with a [worked-out design](proposals/gpu-memory-ledger.md).

### The owner's desktop on a workstation (after the release)

On a workstation, a systemd drop-in for its owner, `CPUWeight=10000` on `user.slice`, would keep the desktop's priority over pods; the docs don't give it yet. On a Strix Halo under the 48-agent load, the share of a synthetic desktop's 4 ms frames finishing more than 1 ms late fell from 66.4% to 3.8% (difference −62.4 points, 95% t-interval [−66.2, −58.6], Holm-adjusted p = 1.7 × 10⁻⁵), and p99 frame lateness from 4.43 to 3.10 ms (ratio 0.698 [0.634, 0.769], Holm-adjusted p = 0.00097), over 5 randomized blocks. Scheduler wake-ups late by more than 1 ms rose from 0.17–0.37% to 0.59–0.70% of samples. Windows has no equivalent, since Rancher Desktop's K3s runs in WSL2.

Checked instead: the kubelet's `systemReserved`, which would have to hold back about 29 of a Strix Halo's 32 CPUs from pods to bring their weight down to the desktop's 100 (derived); and CPU limits on engines, whose throttling adds tail latency.

### No eviction steps yet

Under memory pressure, the kernel's OOM killer and the kubelet act alone, and an OOM kill in the Lemonade pod ends every engine on the host. GTT counts in no process's memory, so on a workstation the kernel's OOM killer can pick the owner's desktop processes before the engine that holds it (from the kernel's rules, not measured). The roadmap's [eviction ladder](proposals/gpu-memory-ledger.md#the-eviction-ladder) adds gentler steps first.

## Releases and tests

- **CI:** every job runs on every pull request, as [CONTRIBUTING.md](../.github/CONTRIBUTING.md#tests) lists them.
- **Releases:** versions are `0.MINOR.PATCH-alpha`, marked as alpha everywhere a release shows. [RELEASING.md](../.github/RELEASING.md) lists what each release publishes, built twice and published only where both builds match byte for byte, and how to verify it. Nothing publishes from main.
- **Upgrades:** Helm never upgrades CRDs, so every upgrade first applies `crds/` with `kubectl apply --server-side`, as the upgrade job tests.
- **Restore (after the release):** a restored cluster holds the backup's Sessions, revoked ones included, so a restore runbook must keep the gateway stopped until it has deleted every Session and every User and reapplied the Users from Git. People and workspaces then get new keys, and a restore drill checks that a key and a User revoked after the backup stay refused. Neither the runbook nor the drill exists yet. K3s's server token decrypts its backups, so it's kept apart from them.

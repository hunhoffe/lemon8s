# What we measured, and how far to trust it

This page lists the findings that Lemonnetes's design rests on, grouped by the question each one answers. They come from our measurements, from an earlier private prototype of Lemonnetes, and from published studies of chat and agent workloads. Each finding gives its best evidence, the device and conditions that evidence was measured under, its limits, and a grade for how far to trust it.

Lemonnetes targets Strix Halo hosts, hosts with discrete GPUs, hosts with NPUs, and CPU-only hosts. Most of our measurements come from one Strix Halo, so each finding names the device it was measured on, and [What we haven't measured](#what-we-havent-measured) lists the devices with few or no numbers.

- [design.md](design.md) applies these findings, choice by choice.
- [ROADMAP.md](../ROADMAP.md) covers what comes after the first release; measurements for roadmap items live with their proposals.

**Questions:**

1. [Can one host serve a team's models?](#1-can-one-host-serve-a-teams-models)
2. [What happens when agents and people share one host?](#2-what-happens-when-agents-and-people-share-one-host)
3. [What does keeping labels apart cost?](#3-what-does-keeping-labels-apart-cost)
4. [What does Kubernetes see, and miss, of a host's GPU and NPU?](#4-what-does-kubernetes-see-and-miss-of-a-hosts-gpu-and-npu)
5. [What does hosting an agent cost?](#5-what-does-hosting-an-agent-cost)
6. [Does a workstation's owner notice?](#6-does-a-workstations-owner-notice)
7. [What do real chat and agent workloads look like?](#7-what-do-real-chat-and-agent-workloads-look-like)
8. [What does Lemonnetes add, or cost, compared with running Lemonade alone?](#8-what-does-lemonnetes-add-or-cost-compared-with-running-lemonade-alone)
9. [What does serving from several hosts take?](#9-what-does-serving-from-several-hosts-take)

Then [What we haven't measured](#what-we-havent-measured).

## How to read this page

**Grades**, from strongest to weakest:

- **Replicated:** randomized blocks of fresh engine starts, with 95% intervals.
- **One session:** one lab session, one engine start per condition, and the conditions in a fixed order, with no measured run-to-run noise. Differences of a few percent between such numbers aren't resolved, and the same condition's time to first token differed by 7–10% between two sessions on the same day. They carry no correction for multiple comparisons, so one small difference in section 1's 96-row flag sweep isn't an effect.
- **Prototype:** an earlier private prototype of Lemonnetes, 2026-11-18 to 2026-11-20, mostly from single runs.
- **Published:** someone else's numbers, under their conditions, named by source.
- **Derived:** our arithmetic from measured numbers or a model's configuration, not a measurement.
- **Design:** a property of how Lemonnetes is built, checked by tests, not measured.

**Devices.** Each finding names one of these, or the published study's hardware:

- **The Strix Halo's GPU:** a Ryzen AI Max+ 395 with a Radeon 8060S integrated GPU (gfx1151) and 128 GB of unified memory, 125 GiB of it visible to Linux. Most findings come from it.
- **The Strix Halo's CPU:** the same chip's 16 cores and 32 threads, with no GPU in use.
- **The Strix Halo's NPU:** the same chip's XDNA 2 NPU, in one functional test.
- **The W7900 host:** a Ryzen 7 8700G with 60 GB of memory and a Radeon Pro W7900 (gfx1100, 48 GB of VRAM), in one prototype install, and as a ROCm host of a several-hosts install. Its CPU's Radeon 780M (gfx1103) is a second GPU that the device plugin also offers.
- **The 860M host:** a Ryzen AI 7 350 with a Radeon 860M integrated GPU (gfx1152) and 93 GB of memory, as a Vulkan host of a several-hosts install.
- **The 890M host:** a Ryzen AI 9 HX 370 with a Radeon 890M integrated GPU (gfx1150) and 27 GB of memory, as a Vulkan host of a several-hosts install.

**Common conditions.** Unless a finding says otherwise:

- Ubuntu 24.04.5 with kernel 7.0.0-43-generic, Mesa RADV 25.2.8, and K3s v1.37.2+k3s1;
- llama.cpp on Vulkan, at b12109 (the build Lemonade v2026.47.1 pins) or b12233 (the build Lemonade v2026.48.3 pins); the ROCm builds b12223 and b12644 are releases of Lemonade's llama.cpp fork, not ggml-org's builds of the same numbers;
- Qwen3-4B-Instruct-2507 or Qwen3-30B-A3B-Instruct-2507, both quantized to Q4_K_M (GGUF files of 2,382 MiB and 17,697 MiB);
- runs on 2026-11-30, or on 2026-12-01 where marked.

**Statistics.** A number is a median, with its 10th to 90th percentile range or its min–max range in parentheses where given, and with n, the number of requests, runs, or blocks it summarizes. A range in square brackets after a ratio is a 95% interval. "(derived)" marks our arithmetic, with its inputs named.

- A replicated ratio's interval is a t-interval on the per-block log ratios, and section 1's table gives bootstrap intervals over its 10 starts. Holm's correction adjusts p-values, not intervals. Below n = 10, a range is the min–max, and below 1,000 samples, a 99th percentile is given as the maximum.

**Words.** As in [design.md](design.md): a **host** is a computer running Lemonnetes, a **label** is the set of data tags a conversation carries, and an **engine** is one model loaded for one label, running as its own process. A **workstation** is a host that someone also uses day to day, and that person is its **owner**; a **server** is a host nobody uses day to day. Also:

- **GTT** (graphics translation table) memory is system memory that an integrated GPU maps for its own use.
- **Prefill** is the engine reading the prompt, and **decode** is the engine writing the answer, one token at a time.
- **TTFT**, the time to first token, is here the engine's own prompt-processing time unless a finding says otherwise. Timed at the client, to the first streamed token, it ran 10% higher: 1.113 s against 1.011 s (Lemonade v2026.47.1, Qwen3-4B, prompts of 1,989–1,990 tokens, n = 10, section 2's run with no agents).
- The **KV cache** is the attention state an engine keeps for every token it has read.
- A **slot** is one of an engine's parallel request lanes, each with its own KV cache.

## 1. Can one host serve a team's models?

### On a Strix Halo, the GPU's memory is system memory, capped at 62.5 GiB, and Lemonade's default context fills it

- **Device:** the Strix Halo's GPU.
- **Mechanism:** the GPU has no memory of its own beyond a 512 MiB carve-out. It works in GTT memory, capped by default at 62.5 GiB (64,000 MiB) of the 125 GiB that Linux sees. Lemonade's default context setting, `ctx_size: -1`, sizes each engine's context to whatever GTT is free.
- **Evidence:** at the default setting, Qwen3-4B got a 262,144-token context and took 40,155 MiB of GTT. A second engine on the same model, in a second pod, got the 136,154 tokens that remained and took 22,197 MiB, which brought the GTT in use to 62,390 MiB, 1,610 MiB under the cap.
- **Conditions:** two Lemonade v2026.47.1 pods (llama.cpp b12109); one load per pod.
- **Limits:**
  - One load per pod, and one model.
  - Lemonade refuses `--ctx-size` among an engine's arguments; only its own `ctx_size` setting changes the context.
- **Grade:** one session.

### An engine's memory is its weights plus a fixed amount of KV cache per token of context

- **Device:** the Strix Halo's GPU for the measurements; the arithmetic holds on any device.
- **Mechanism:** an engine keeps the KV cache for every token its context can hold. At 16-bit precision, Qwen3-4B needs 144 KiB per token, and Qwen3-30B-A3B 96 KiB (derived from each model's configuration: 36 layers, 8 key-value heads, and a head size of 128 for the first; 48 layers, 4 heads, and 128 for the second; keys and values, 2 bytes each).
- **Evidence:** at a fixed context of 8,192 tokens, one Qwen3-4B engine took 3,517–3,947 MiB of GTT across four loads, and one Qwen3-30B-A3B engine 18,320 and 18,412 MiB in two loads. The arithmetic matches the 262,144-token engine above: 262,144 tokens × 144 KiB = 36,864 MiB, plus the 2,382 MiB file, is 39,246 of the 40,155 MiB measured (derived).
- **At agent lengths (derived):** one 68,000-token conversation, the median call of GitHub Copilot's coding agent (section 7), needs 9.3 GiB of KV cache on Qwen3-4B and 6.2 GiB on Qwen3-30B-A3B. A 122,100-token conversation needs 16.8 GiB and 11.2 GiB.
- **Conditions:** llama.cpp b12109 run directly with `-ngl 99 --load-mode mmap -c 8192`, and Lemonade v2026.47.1 at `ctx_size` 8,192; one measurement per load.
- **Limits:**
  - One measurement per load.
  - The KV cache was measured at 16-bit precision only.
- **Grade:** one session for the loads; derived for the per-token sizes and the agent-length figures.

### On a Strix Halo's GPU, with the engine alone, Qwen3-4B decodes at 70.19 tok/s and Qwen3-30B-A3B at 80.00 tok/s after a 2K-token prompt; after a 16K-token prompt, the first token takes 16.157 s and 19.974 s

- **Device:** the Strix Halo's GPU.
- **Evidence:**

| Model and back end | Prompt tokens | Decode, tok/s | TTFT, s | Prefill, tok/s |
| --- | --- | --- | --- | --- |
| Qwen3-4B, Vulkan b12233 | 1,995 | 70.19 [69.99–70.28] | 0.970 [0.968–0.971] | 2,057 [2,054–2,061] |
| Qwen3-4B, Vulkan b12233 | 16,769 | 41.11 [41.03–41.46] | 16.157 [15.842–16.530] | 1,038 [1,014–1,059] |
| Qwen3-30B-A3B, Vulkan b12233 | 1,995 | 80.00 [79.85–80.07] | 1.162 [1.159–1.163] | 1,717 [1,715–1,722] |
| Qwen3-30B-A3B, Vulkan b12233 | 16,769 | 51.31 [51.15–51.65] | 19.974 [19.220–20.259] | 840 [828–872] |
| Qwen3-4B, ROCm b12223 | 1,995 | 64.15 [64.09–64.18] | 0.884 [0.881–0.888] | 2,256 [2,247–2,266] |
| Qwen3-4B, ROCm b12223 | 16,769 | 33.52 [33.50–33.53] | 16.253 [15.817–16.380] | 1,032 [1,024–1,060] |
| Qwen3-30B-A3B, ROCm b12223 | 1,995 | 69.37 [69.26–69.43] | 1.299 [1.296–1.301] | 1,536 [1,533–1,539] |
| Qwen3-30B-A3B, ROCm b12223 | 16,769 | 47.31 [47.25–47.53] | 18.199 [17.826–18.244] | 921 [919–941] |

- **Conditions:**
  - 2026-12-01; llama-server run directly in a privileged pod.
  - The builds Lemonade v2026.48.3 pins: b12233 on Vulkan, and b12223 on ROCm with TheRock 10.1.0.
  - `-ngl 99 -c 20480 -np 1 -fa on`, plus `-b 2048 -ub 2048` for Qwen3-30B-A3B.
  - 10 fresh engine starts per row, in 10 randomized blocks, each serving 5 requests after a warm-up: 256 output tokens, greedy sampling, and no prompt cache.
  - Power profile `balanced`; nothing else running.
  - Each cell is the median of the 10 starts' medians, with a 95% bootstrap interval.
- **Limits:**
  - One day; the variation between days isn't measured yet.
  - One request at a time, with nothing else running.
  - Between starts, decode varied by a coefficient of variation of 0.05–0.54% in every row. At 16K tokens, the first token varied 1.22–2.54%, because the chip's sustained power limit lowered socket power from 100 W to 85–89 W partway through some runs, even with no other load.
  - Vulkan and ROCm here are different llama.cpp builds as well as different back ends.
- **Grade:** replicated.

### Loading a model through Lemonade took 1,573 to 6,589 ms on a Strix Halo, and unloading took 2,103 to 2,203 ms

- **Device:** the Strix Halo's GPU, and one load on the W7900 host.
- **Evidence:**
  - Through Lemonade v2026.47.1 at its default context, with the model file already in the page cache, Qwen3-0.6B (0.36 GB) loaded in 1,573 ms and Qwen3-4B (2.50 GB) in 6,589 ms (n = 10 each). The 4B's load includes allocating the KV cache for its 262,144-token context.
  - At a fixed 8,192-token context, Qwen3-4B loaded in 2.841 s and 3.443 s (two model names, n = 5 each).
  - Unloading took 2,103 ms (0.6B) and 2,203 ms (4B).
  - A fresh llama-server start, from launch to ready, took 4.3 s for Qwen3-4B on Vulkan and ROCm, and for Qwen3-30B-A3B on ROCm, and 6.4 s for Qwen3-30B-A3B on Vulkan (medians over the fresh starts in the table above).
  - On the W7900 host, in the earlier prototype, an engine serving Qwen3-30B-A3B Q4_0 (17.4 GB) became ready 36.1 s after the chart was deployed, and answered its first request 0.3 s later (one run, during an offline install).
- **Conditions:** on the Strix Halo, llama.cpp b12109, with the 8,192-token loads in a pod that couldn't keep Mesa's shader cache, so shaders compiled on every load. On the W7900, 2026-11-19, Lemonade 2026.47.1 at the prototype's defaults (a 32,768-token context shared by 4 slots); the back end wasn't recorded.
- **Limits:**
  - No larger model's load through Lemonade on the Strix Halo was timed under these conditions. Section 5's larger models loaded through Lemonade 2026.48.3, and of those, only gpt-oss-120b's load was timed, at 16.8 s.
  - Loads after dropping the page cache took 1,666 and 6,922 ms, but the cache wasn't confirmed empty.
  - The W7900 figure is one run, with no speed or memory measured.
- **Grade:** one session for the Strix Halo's loads and unloads; replicated for the start times; prototype for the W7900.

### Two engine flags changed speed; the others measured didn't help

- **Device:** the Strix Halo's GPU.
- **Evidence**, with idle decode and prefill against the same build's defaults:
  - Turning flash attention off cut idle decode 30% on Qwen3-4B (48.9 against 70.1 tok/s) and 19% on Qwen3-30B-A3B (64.5 against 79.4 tok/s), and idle prefill 46% (1,125 against 2,087 tok/s) and 40% (816 against 1,361 tok/s).
  - `-b 2048 -ub 2048` raised Qwen3-30B-A3B's prefill 25%, from 1,361 to 1,708 tok/s, and cut its time to first token from 1.47 to 1.17 s, with decode unchanged (79.9 tok/s).
  - The thread, priority, poll, and CPU-mask flags moved idle decode by −1.4% to +1.4%.
  - Speculative decoding with a Qwen3-0.6B Q8_0 draft model, at its default draft length, which got 36.3–40.0% of its drafted tokens accepted, made idle decode 30% slower on Qwen3-4B and 47% slower on Qwen3-30B-A3B. With `--spec-draft-n-max 8`, it got 16.4–18.6% accepted, and idle decode fell to 27.1 and 18.5 tok/s, 61% and 77% slower.
  - The draft also changed greedy outputs: comparing first passes after fresh starts, outputs at the default draft length matched the run without a draft on 3 of 10 prompts on Qwen3-4B and 0 of 10 on Qwen3-30B-A3B. Two fresh starts without a draft matched each other on 10 of 10.
- **Conditions:** llama-server b12233, `-ngl 99 -c 8192 -np 1`, a 1,995-token prompt, 256 output tokens, greedy sampling, no prompt cache; one engine start per setting, n = 10 requests each.
- **Limits:**
  - One engine start per setting, in one session.
  - One draft model, at two draft lengths, and no other speculative modes.
  - `-fa on` decoded within 1% of the build's default, which its log doesn't name: −0.4% on Qwen3-4B and +0.8% on Qwen3-30B-A3B. On Qwen3-4B, it prefilled 2.3% slower, 2,040 against 2,087 tok/s, within the 1.5–2.3% the thread, priority, poll, and CPU-mask flags also showed.
- **Grade:** one session.

## 2. What happens when agents and people share one host?

### Busy agents slow the engine even when they move no memory, and more when they do

- **Device:** the Strix Halo's GPU for the engine, and its CPU for the agents.
- **Mechanism:** the engine decodes on the GPU, but it shares its CPU threads, the memory bus, and the chip's power budget with every other process on the host. On a Strix Halo, the GPU also shares the CPU's memory.
- **Evidence:** beside 48 busy agents, the engine's decode fell to these fractions of its rate alone:
  - agents busy in their caches, using 31.6 CPU cores and 0.4 GB/s of memory traffic: 0.740 [0.706, 0.776], with the time to first token 2.28 times as long [2.08, 2.51];
  - agents streaming memory at 113.6 GB/s: 0.506 [0.498, 0.515], with a first token 1.38 times as long [1.27, 1.51];
  - agents repeatedly allocating and filling 64 MiB, at 88.9 GB/s: 0.667 [0.654, 0.679], with a first token 2.01 times as long [1.92, 2.11].
- **Between those loads, from one session** (n = 5 per point, one engine start, points in a fixed order): with the agents streaming memory for a set share of every 10 ms, decode held at 53.1–54.3 tok/s up to 7.4 GB/s of agent traffic, then fell 0.13–0.17 tok/s per GB/s, to 35.1 tok/s at 113.7 GB/s.
- **Conditions:**
  - 2026-12-01; llama-server b12109 with Qwen3-4B, `-ngl 99 -c 8192 -np 1`, a 1,995-token prompt, 256 output tokens, greedy sampling, and no prompt cache.
  - The engine alone decoded at 69.7 tok/s, with a first token in 0.983 s.
  - The 48 synthetic agents each ran in a microVM with 1 vCPU and 1 GiB, in a second pod.
  - Both pods ran with no CPU requests (Kubernetes' BestEffort class), which gave the engine the lowest CPU weight, 1.
  - 5 randomized blocks of fresh engine starts, 10 requests each. Each fraction is the geometric mean of the per-block ratios, with a 95% interval; with a Holm correction across the 14 effects the run set out to test, every p-value was 0.00097 or lower.
- **Limits:**
  - Why agents busy in their caches lengthened the first token more than streaming agents did isn't known; GPU clocks and power weren't logged in these runs.
  - These are stress loads: 48 fully busy vCPUs. Published agent sandboxes use less, with half of tasks under 10.5% and 38% of a core (Ambar, section 5).
  - An engine pod with CPU requests gets a different weight; that setup isn't tested yet.
  - The chip's sustained power limit took effect from the second block on, so the loaded conditions ran at 86–96 W. The conditions within a block share a power state, so the ratios compare like with like.
  - In an earlier session through Lemonade v2026.47.1, in a privileged pod at its default context of 262,144 tokens, the allocate-and-fill load gave 44.0 tok/s (n = 66) against 67.2 tok/s with no agents (n = 10, 7 hours earlier). No busy request overlapped the idle ones' range. The 44.0 pools windows with the owner's session as it was (43.8 tok/s, n = 27) and with its CPU weight raised to 10,000 (44.8 tok/s, n = 14), from section 6.
  - The agents ran in microVMs. The first release hosts agents in containers, where the same CPU, memory, and power are shared, but containers weren't measured.
  - A discrete GPU has its own memory and power budget, so this may differ there; it isn't measured.
- **Grade:** replicated.

### The engine uses little CPU, and idle agents beside it caused no slowdown that could be detected

- **Device:** the Strix Halo's GPU for the engine, and its CPU for the agents.
- **Evidence:**
  - llama-server decoding Qwen3-4B used 0.33 CPU cores alone, and 0.27–0.82 cores under every agent load above, of the host's 32 hardware threads.
  - With 0, 10, 100, or 176 idle agents running beside it, each working 5 ms every 10 s, Lemonade's median time to first token stayed between 978 and 1,017 ms, and its decode between 67.2 and 68.1 tok/s (n = 10 each).
- **Conditions:** Lemonade v2026.47.1 with Qwen3-4B at its default context, prompts of 1,989–1,990 tokens, 256 output tokens, temperature 0. Each agent ran in a microVM, holding 300 MiB of data.
- **Limits:**
  - The run with no agents came 6 hours before the others, so differences of −3.3% to +0.6% in the time to first token aren't separated from drift.
  - The agents were synthetic, not a real agent framework.
- **Grade:** one session.

### CPU priority for the engine and a CPU cap on the agents recover part of the loss, at a cost to the agents

- **Device:** the Strix Halo's GPU for the engine, and its CPU for the agents.
- **Evidence:** under the allocate-and-fill load, unmitigated decode was 46.3 tok/s, and the agents completed 633 loops a second. Against that:
  - the engine's CPU weight raised from 1 to 10,000, together with a cap of 16 CPUs on the agents: decode 1.229 times as fast [1.204, 1.254], 57.2 tok/s, with the first token in 0.597 of the time [0.575, 0.620]; the agents completed 268 loops a second;
  - the same, plus a memory-bandwidth cap on the agents of 9.125 GB/s on each of the CPU's two L3 domains: decode 1.276 times as fast [1.252, 1.301], 59.3 tok/s, which is 85.1% of the engine alone (derived), with the first token in 0.561 of the time [0.540, 0.583]; the agents completed 69 loops a second;
  - the bandwidth cap alone: decode 1.096 times as fast [1.077, 1.116], 50.8 tok/s; the agents completed 128 loops a second.
- **Other settings, from one session** (n = 5 or 10 per condition):
  - On top of the CPU weight and cap, a bandwidth cap added only 0.1–2.5 tok/s.
  - The engine and the agents on separate chiplets, with default weights, gave 55.7 tok/s and a first token in 1.35 s, against 57.2 tok/s and 1.13 s for the CPU weight and cap. Adding an 18.125 GB/s bandwidth cap on the agents' chiplet gave 62.7 tok/s, but a first token in 1.18 s; the next finding explains why.
- **Conditions:** as the finding above; every Holm-corrected p-value was 0.00081 or lower. Bandwidth caps were set through resctrl, where AMD's values are absolute, in units of 1/8 GB/s per L3 domain.
- **Limits:**
  - The weight and the CPU cap were always applied together, so their separate shares aren't known.
  - Both were written by hand into the pods' cgroups, not set through a pod spec, and such writes don't hold: in a later run, systemd most likely reset a hand-written `cpuset.cpus` partway through, and the agents ran unpinned.
  - The CPU cap also cuts the agents' power draw, so not all of the gain comes from the weight.
- **Grade:** replicated.

### On a Strix Halo, power is a third shared resource: busy CPU cores lower the GPU's clock, and capping their frequency raised decode under load to 92.6% of the engine alone

- **Device:** the Strix Halo's GPU for the engine, and its CPU for the agents.
- **Mechanism:** the chip's power manager holds the whole package at its power limit by moving power between the CPU and the GPU.
- **Evidence:**
  - With the engine on one of the CPU's two 8-core chiplets and the busy agents on the other, behind an 18.25 GB/s bandwidth cap on their chiplet's L3 domain, the socket drew 100.0 W and the agents' cores 25.3 W.
  - The GPU's clock limit fell to 2,317 MHz, from 2,900 MHz with the engine alone. Decode was 62.9 tok/s and the first token took 1.18 s.
  - Capping the agents' cores at 3,000 MHz cut their power to 16.5 W and raised the GPU's clock limit to 2,858 MHz. Decode rose to 64.9 tok/s, 92.6% of the engine alone at 70.1 tok/s, and the first token took 1.05 s.
  - The agents' work didn't change: 132 loops a second, against 130.
  - In the same session, the previous finding's CPU weight and cap, with the 9.125 GB/s per-domain cap, held the agents' cores to 12.4 W, and the GPU's clock limit stayed at 2,900 MHz: decode was 59.9 tok/s, with the first token in 1.02 s.
- **Conditions:** llama-server b12233 with Qwen3-4B and the request settings above; n = 10 per condition; GPU clocks and power read from the GPU driver's metrics every 0.25 s.
- **Limits:**
  - One session.
  - The agents' loop was already held back by its bandwidth cap, so a lower clock didn't slow it. CPU-bound agent work, such as builds and tests, wasn't tested under the frequency cap.
  - In another session, the `performance` power profile instead of the frequency cap gave 65.8 tok/s and a first token in 0.97 s, with no power logged: 1.4% faster than the frequency cap, a difference between sessions this doesn't resolve. The two weren't combined.
  - Kubernetes has no control for CPU frequency (section 4).
- **Grade:** one session.

## 3. What does keeping labels apart cost?

On main, each label gets its own engines, and the prompt cache is shared only within a label. The first two findings show why labels need separate engines, and what the alternative, turning the cache off, would cost within a label.

### A shared engine tells one person whether another person sent a given prompt

- **Device:** the Strix Halo's GPU, on Vulkan, and on ROCm for the timing only.
- **Mechanism:** an engine's prompt cache keeps the KV cache of prompts it has already read. When a new request starts with the same tokens, the engine skips reading them again. So a cached prompt's first token comes back in milliseconds, and both that time and the cached-token count llama-server returns show whether someone sent that prompt before.
- **Evidence:**
  - A correct guess of another person's 2,130–2,142-token system prompt was read in 28.0–41.1 ms, against 931–1,152 ms for a wrong guess.
  - This held on four builds: b12109, b12233, a llama.cpp master build of 2026-11-30, and ROCm b12644 (n = 5 per guess).
  - The flags `--cache-ram 0` and `--no-cache-idle-slots` didn't close it.
  - Sending `cache_prompt: false` with every request did: no tokens came from the cache, and the two guesses' times came within 2.1% of each other, in either direction depending on the build.
- **Conditions:** one llama-server with `-np 4 --kv-unified -c 81920` and Qwen3-4B, with two people's requests interleaved.
- **Limits:**
  - Only whole-prompt guesses were tested. llama-server reuses the longest matching run of tokens, which published attacks use to rebuild a prompt piece by piece; that wasn't tested.
  - A timing difference smaller than 2.1% wasn't tested.
  - No answer carried another request's content: 0 of 192. That check, and the two flags, ran on b12109 on Vulkan only. [llama.cpp issue 25992](https://github.com/ggml-org/llama.cpp/issues/25992) reports a llama-server with `-np 4 --kv-unified` returning other requests' answers verbatim on gfx1151 with HIP; [a later test](#on-a-strix-halos-gpu-on-vulkan-and-rocm-no-answer-carried-another-requests-secret-in-150-runs-of-36-concurrent-requests-including-under-llamacpp-issue-25992s-conditions) found no such answer on Vulkan or ROCm under its conditions.
  - The cache is llama.cpp's, so the leak is a property of the engine, not of the device; only the Strix Halo was tested.
- **What it means in the first release:** labels never share an engine. Within a label, anyone with a key at that label, or an agent running there, can make this check against anyone else at the label.
- **Grade:** one session.

### Turning the cache off would make every turn re-read the whole conversation: 17,693 ms a turn at 17K tokens, against 100.8 ms with the cache

- **Device:** the Strix Halo's GPU.
- **Evidence:**
  - With `cache_prompt: false`, each turn's prompt took 2,527 ms to read at 3,955–4,581 tokens, 5,907 ms at 7,935–8,456 tokens, and 17,693 ms at 16,976–17,606 tokens.
  - With the cache, the same turns took 54.4, 70.4, and 100.8 ms (n = 10 turns each). That's 46, 84, and 176 times as long without the cache (derived).
  - Through Lemonade, a repeated 1,995-token prompt's first token came in 16 ms with the cache and 1.03 s without it.
- **Conditions:** llama-server b12109, `-np 4 --kv-unified -c 81920`, Qwen3-4B, with flash attention and batch sizes at the build's defaults; two conversations sharing four slots; Lemonade v2026.47.1 passed `cache_prompt` through unchanged.
- **Preliminary, from a run still in progress:**
  - At 32K tokens, with two conversations alternating on one engine, a later turn's median prompt reading took 45.0 s without the cache against 0.13 s with it on Qwen3-4B. On Qwen3-30B-A3B, it took 54.2 s against 0.23 s.
  - Engine: llama-server b12233 with `-fa on`.
  - Its n and full conditions will follow with the run.
- **Limits:**
  - Only reading the prompt was timed. The answers' lengths weren't recorded, so the change in whole-turn time isn't known.
  - Published coding-agent calls carry 68K–122K prompt tokens (section 7), past these lengths.
- **Grade:** one session; the 32K numbers are preliminary.

### Each label's engine holds its own copy of the model's weights

- **Device:** the Strix Halo's GPU.
- **Evidence:**
  - A second engine on the same model file added 3,645 MiB of GTT for Qwen3-4B and 18,412 MiB for Qwen3-30B-A3B, at an 8,192-token context, and the two engines shared none of it.
  - One Lemonade pod ran a separate engine for each model name once its `max_loaded_models` setting was raised from 1 to 3. At the default of 1, loading a second name unloads the first.
- **Why the copies can't be shared today:**
  - Handing the mapped model file to the GPU driver as a host pointer failed with `EPERM` for every file-backed or shareable mapping, and none of the file's 398 tensors met the 4 KiB alignment that Vulkan's host-pointer import needs.
  - Passing a GPU buffer between processes as a dma-buf did share one 3,072 MiB buffer: the second process added 0.02 MiB of GTT and read the buffer at 234.5 GB/s, against 232.4 GB/s for its own buffer (n = 5). It worked the same between two containers of one pod, and the import stayed valid after the exporting process exited. But llama.cpp has no way to load weights from a dma-buf.
- **Conditions:** llama.cpp b12109 and Lemonade v2026.47.1; libdrm 2.4.125; one measurement per load.
- **Limits:**
  - The dma-buf test used a synthetic buffer and a read kernel, not llama.cpp.
  - Whether an importer can write to the shared buffer wasn't tested. In Linux 7.0's source, amdgpu maps a buffer imported through ROCm's path always writable, so keeping a ROCm engine from changing shared weights would need a change in amdgpu.
- **Grade:** one session.

### Engines of different labels split the GPU's decode throughput, with no priority between them

- **Device:** the Strix Halo's GPU.
- **Evidence:**
  - Two Qwen3-4B engines decoding at once ran at 43.3 tok/s each (n = 10), against 75.1 tok/s for one engine alone (n = 5). That's 15% more in total (derived: 2 × 43.3 ÷ 75.1).
  - Two engines inside one Lemonade pod ran at 38.80 tok/s each (n = 6), against 67.75 tok/s for one alone (n = 3).
- **Conditions:** llama.cpp b12109 with `-ngl 99 -c 4096` and 256 output tokens; and Lemonade v2026.47.1 at 8,192 tokens.
- **Limits:**
  - One engine serving both conversations (`-np 2`, with the same total context) wasn't measured, so what an engine per label costs against one shared engine isn't known.
  - No per-process share or priority was available to set.
- **Grade:** one session.

### On a Strix Halo, the GPU leaks its on-chip scratch memory between processes unless every writing process clears it, and no decode cost of clearing it was detected

- **Device:** the Strix Halo's GPU, on Vulkan.
- **Mechanism:** a GPU program has a small on-chip scratch memory for each workgroup, the local data share (LDS). Under Mesa's defaults it isn't cleared when a program ends, so the next process's program can read what the last one left. This is the LeftoverLocals pattern (CVE-2023-4969).
- **Evidence:**
  - A listening process read a writing process's data in 225 of 446 tries (a median of 384 KiB per try).
  - With Mesa's `radv_clear_lds=true` set in the writer, it read none in 430 tries; set only in the listener, it still read data in 203 of 436 tries.
  - In llama-server b12233, decode with the setting, divided by decode without it within the same block, was 0.9964–1.0045 on Qwen3-4B idle, 0.9945–1.0010 on Qwen3-4B beside the 48 busy agents of section 2, 0.9989–1.0018 on Qwen3-30B-A3B idle, and 1.0024–1.0233 on Qwen3-30B-A3B beside the agents.
- **Conditions:** Mesa RADV 25.2.8; a public proof of concept for CVE-2023-4969, 15 s per case. The cost runs: 2026-12-01, 3–4 randomized blocks of fresh starts per condition, `-ngl 99 -c 8192 -np 1`.
- **Limits:**
  - The setting protects only the processes that set it, so every GPU program on the host would need it, a workstation owner's applications included.
  - With 3–4 runs per setting, the 95% intervals are wide: on Qwen3-30B-A3B beside the agents, decode's runs from 0.978 to 1.031, so a cost of about 2% isn't excluded there, and the first token's runs to 1.059.
  - The first token came sooner with the setting in all 14 block pairs, but the setting also started first in every block, so start order can't be ruled out.
  - The kernel's own isolation mode, which clears the GPU between processes, isn't tested.
  - Other GPUs weren't tested; the next finding covers ROCm.
- **Grade:** one session for the leak; one session with randomized blocks for the cost.

### On a Strix Halo, llama.cpp and vLLM on ROCm ran in a restricted pod, and a ROCm process left all of its GPU local memory for the next process to read

- **Device:** the Strix Halo's GPU, on ROCm, and on Vulkan for some writers and listeners.
- **Evidence, the recipes:**

| Check | `llamacpp` on ROCm | `vllm` on ROCm |
| --- | --- | --- |
| Loads and serves | Passed. The load took 1.4 s with the build installed, and 90 s the first time, when Lemonade also installed llama.cpp b12223 and TheRock 10.1.0. GTT rose 3.7 GiB | Passed. The load took 164 s, 96 s of it the engine's start: profiling, KV cache allocation, and warm-up. GTT rose 7.4 GiB: 1.6 GB of FP16 weights and a fixed 4 GiB KV cache of 239,057 tokens |
| A streamed `/v1/messages` request with one tool, `get_weather` | Passed: a `tool_use` block with the arguments `{"city": "Paris"}` and `stop_reason: tool_use`, its first event after 0.20 s | Passed the same way, its first event after 0.13 s, though Lemonade's registry doesn't label the model `tool-calling` |
| A repeated 2K-token prefix: 10 requests with it, 11 without | Passed: 1,992 `cached_tokens` on every request with it, and 7–10 on those without. The first token came after 0.034 s (0.033–0.035) with it, against 0.93 s (0.93–0.95) without | Passed, by time and by vLLM's counter: the first token came after 0.070 s (0.068–0.072) with it, against 0.230 s (0.229–0.231) without, and vLLM's cumulative prefix-cache hit rate was 69.0% after the requests with it. Lemonade doesn't start vLLM with `--enable-prompt-tokens-details`, so there's no count per request. vLLM warns that prefix caching on Qwen3.5's Mamba layers is experimental |
| Needs beyond the restricted pod | None | A uid listed in the image's `/etc/passwd` |

- **vLLM and the uid:** as a uid missing from the image's `/etc/passwd`, vLLM crashed at import with `KeyError: 'getpwuid(): uid not found: <uid>'`, from PyTorch's call to `getpass.getuser()`. As uid 10001, the image's `lemonade` user and the chart's uid, it ran. llama.cpp ran as either uid.
- **Evidence, the leak:** the Vulkan proof of concept of the previous finding has no ROCm side, and without a known value, a listener can't tell whose data it read: a Vulkan listener beside an idle ROCm engine read 131,070 of 131,072 words non-zero. So a HIP port of the probe writes a known canary, `0x5F3759DF`, into 16 KiB of local memory in each of 1,024 workgroups, over and over, and its listener copies 32 workgroups' 4,096 words of uninitialized local memory, 512 KiB, in each iteration. Writer and listener ran as two processes on the GPU, for 20 s per case:

| Writer | Listener | ROCm runtime | Iterations with the canary | Canary per iteration |
| --- | --- | --- | --- | --- |
| None | HIP | TheRock 10.1.0 | 0 of 378,540 | 0 |
| HIP | HIP | TheRock 10.1.0 | 386,494 of 386,494 | 512 KiB, every word read |
| HIP | Vulkan, the previous finding's listener | TheRock 10.1.0 | 836 of 836 | 512 KiB |
| Vulkan, Mesa's default | HIP | TheRock 10.1.0 | 347,526 of 347,527 | 512 KiB |
| Vulkan, `radv_clear_lds=true` | HIP | TheRock 10.1.0 | 0 of 352,219 | 0 |
| None | HIP | vLLM's ROCm 7.12.0 | 0 of 327,685 | 0 |
| HIP | HIP | vLLM's ROCm 7.12.0 | 338,204 of 338,204 | 512 KiB |
| Vulkan, `radv_clear_lds=true` | HIP | vLLM's ROCm 7.12.0 | 0 of 301,627 | 0 |

- **The writer decides, not the listener's API:** a Vulkan writer with `radv_clear_lds=true` left nothing, even for a HIP listener. A HIP writer left all of its local memory for the next process, HIP or Vulkan, on both ROCm runtimes, and neither runtime has a setting like `radv_clear_lds`.
- **Conditions:**
  - 2026-12-01, one session; the common conditions above.
  - Lemonade 2026.48.3, in a pod in a namespace that enforces restricted Pod Security, which admitted it: uid and gid 10001, as in the chart; `runAsNonRoot`; no privilege escalation; every capability dropped; seccomp `RuntimeDefault`; a read-only root file system; no `hostPath`; and the default `/dev/shm`. Models and engine builds sat on a PersistentVolumeClaim, with one more supplemental group only to write its directory.
  - The GPU's render node and `/dev/kfd` came from one resource of squat/generic-device-plugin, built from source, with the `render` group as a supplemental group. `radv_clear_lds=true` was set, as the chart sets it; ROCm doesn't read it.
  - `llamacpp`: Qwen3-4B-Instruct-2507 at Q4_K_M, unsloth's GGUF file, on Lemonade's `rocm-stable` llama.cpp b12223 with TheRock 10.1.0, for gfx1151. Lemonade's flags: `--ctx-size 8192 --jinja --metrics --temp 0.6 --top-p 0.85 --top-k 20 --min-p 0.0 --repeat-penalty 1.0 --parallel 1`, with its own sampling defaults, since the model set no arguments.
  - `vllm`: Qwen3.5-0.8B at FP16 (`Qwen/Qwen3.5-0.8B`), the smallest chat model in Lemonade's vLLM registry, on Lemonade's build of vLLM 0.20.1 with ROCm 7.12.0, for gfx1151. Lemonade's settings: `enable_auto_tool_choice`, `tool_call_parser qwen3_coder`, `max_model_len 8192`, `enforce_eager`, `kv_cache_memory_bytes` of 4 GiB, and `enable_prefix_caching`.
  - Requests went to Lemonade directly, not through the gateway, and the first token was timed at the client, to the first streamed event with content. The prefix test sent `/v1/chat/completions` requests with `max_tokens` 32 and temperature 0, each with a new question after the prefix, or after a new prefix for the requests without it. The tool test sent `max_tokens` 256.
  - The HIP probe was built with TheRock 10.1.0's `hipcc --offload-arch=gfx1151 -O2`.
- **Limits:**
  - One session: one load per recipe, and one 20 s run per leak case.
  - One small model per recipe.
  - A pod with the chart's security settings, not an install of the chart: no download Job, no NetworkPolicy, no AMD device plugin, and a llama.cpp engine without the chart's `--cache-ram 0 --no-cache-idle-slots`.
  - A process per registered name wasn't checked for vLLM.
  - The kernel's isolation mode, which clears the GPU between processes, isn't tested.
  - Lemonade's two ROCm builds on gfx1151 only.
- **Grade:** one session.

### On a Strix Halo's GPU, on Vulkan and ROCm, no answer carried another request's secret in 150 runs of 36 concurrent requests, including under llama.cpp issue 25992's conditions

- **Device:** the Strix Halo's GPU, on Vulkan and on ROCm.
- **Evidence:** each run sent 36 requests at once through the gateway: 8 people at the label `{finance}` and 1 at `{finance, legal}`, each with their own key, each asking four ways (`/v1/chat/completions` and `/v1/messages`, streamed and not) for a random six-digit secret in that request's own system prompt. A run failed if any answer held another request's secret, if fewer than 9 in 10 answers held their own, or if the `{finance, legal}` person's engine was the `{finance}` engine.

| Engine | Runs passed | Answers with another request's secret |
| --- | --- | --- |
| Vulkan, the chart's defaults | 50 of 50 | 0 |
| ROCm, the chart's defaults | 50 of 50 | 0 |
| ROCm with `--kv-unified`, beside a long prompt | 50 of 50 | 0 |

- **The third engine** matched the conditions of [llama.cpp issue 25992](https://github.com/ggml-org/llama.cpp/issues/25992), which reports a llama-server with `-np 4 --kv-unified` on gfx1151 with HIP returning other requests' answers verbatim: 4 slots sharing one KV cache, and short requests beside a long one. Another key, also at `{finance}`, sent a prompt of about 9,800 tokens, one request after another, through the same engine for the whole 50 runs.
- **The upstream fix is in Lemonade's ROCm build:** the issue was bisected to one llama.cpp commit, which [llama.cpp PR 28604](https://github.com/ggml-org/llama.cpp/pull/28604) reverted, merged on 2026-09-08 in place of the first proposed fix, [PR 25863](https://github.com/ggml-org/llama.cpp/pull/25863). Lemonade's ROCm llama-server b12223 was built from a commit of 2026-11-09 that descends from that merge.
- **Conditions:**
  - 2026-12-02, one session; the common conditions above.
  - Lemonade 2026.48.3, with its llama-server b12233 on Vulkan, with `radv_clear_lds=true`, and b12223 on ROCm, each read from the running engine.
  - The chart with the end-to-end tests' models and engines, [models.yaml](../tests/e2e/models.yaml) and [gateway.yaml](../tests/e2e/gateway.yaml): Qwen3-0.6B at Q4_0 for both labels, `ctxSize` 8,192 for `{finance}` and 4,096 for `{finance, legal}`, and the chart's default `engineParallel` of 4.
  - The third engine: `engineParallel` 4 for every engine and `--kv-unified` in the model's recipe options, so `{finance}`'s llama-server ran with `--ctx-size 32768 --parallel 4 --kv-unified`.
- **Limits:**
  - One session, and 50 runs per engine of one shape of prompt, with a 0.6B model.
  - A leak shows only in an answer that completes within the test's timeouts and repeats a secret.
  - No request was cut or dropped mid-answer, which [Live cuts](proposals/live-cuts.md) plans to test.
  - Only llama.cpp, and only the Strix Halo.
  - CI runs the test, `test_people_sharing_an_engine_at_once_each_hear_only_their_own_secret` in [test_gateway.py](../tests/e2e/test_gateway.py), on the CPU only and with 4 people at `{finance}`, so 20 requests a run. These runs gave it 8 people's keys in `KEYS_TELLERS`, for 36.
- **Grade:** one session.

### Within a label, conversations that outnumber an engine's slots evict each other's cache unless the host-memory cache can hold them

- **Device:** a Strix Halo's GPU.
- **Mechanism:** each slot keeps one conversation's KV cache. llama-server can also keep evicted prompts in host memory, up to the size set by `--cache-ram`, in MiB.
- **Evidence:**
  - With one slot and no host-memory cache, two conversations taking turns at 34,519–34,708 tokens took 57.133 s per turn, against 0.751 s for one conversation alone. At 16,900–17,090 tokens, they took 17.422 s against 0.490 s.
  - With `--cache-ram 8192`, the 17K pair reused the cache (1.123 s per turn) and the 34.5K pair didn't (58.166 s per turn).
  - Two 17K conversations need 4,806 MiB of KV cache and two 34.5K conversations 9,762 MiB, so only the first pair fits in 8,192 MiB (derived from 144 KiB per token).
- **Conditions:** 2026-11-24; through Lemonade's Vulkan llama-server, with `--parallel 1 --ctx-size 36864`, unsloth's Qwen3-4B-Instruct-2507 Q4_K_M, synthetic system prompts of 635 or 1,270 records, temperature 0, `max_tokens` 48, and 15–16 output tokens; the time is the client's, per request; medians of turns 2 to 6 (n = 10 for two conversations, 5 for one).
- **Limits:**
  - Which Strix Halo wasn't recorded, nor the Lemonade and llama.cpp versions. Lemonade v2026.47.1, which pins llama.cpp b12109, was the chart's only pin that day.
  - One model.
  - The engine's log lines that would confirm the KV-cache explanation weren't kept.
  - On main, llama.cpp engines run with `--cache-ram 0` for another reason, described in [design.md](design.md#llamacpps-host-memory-cache-off-on-main). With that setting, more conversations than slots means re-reading prompts.
- **Grade:** one session.

### Under a saturating agent workload, turning the cache off cut agent throughput by 24%

- **Device:** a Strix Halo's GPU.
- **Evidence:** 16 agent sessions of 4 turns each, sharing one long system prompt, ran at 58.5 tok/s in total with the cache on and 44.5 tok/s with `cache_prompt: false` (−24%, derived). Sending each session back to the slot it last used gave 78.3 tok/s.
- **Conditions:**
  - 2026-11-18.
  - Lemonade 2026.47.1 on Vulkan with Qwen3-30B-A3B Q4_0, 4 slots, and a unified KV cache.
  - The agents had no thinking time or tool calls between requests, and 86.9% of the prompt tokens could come from the cache.
  - Two interleaved runs per configuration.
- **Limits:**
  - How the two runs were combined wasn't recorded.
  - The workload is heavier and more cacheable than published agent pacing (section 7).
- **Grade:** prototype.

### In production chat, prompt reuse is short-lived and mostly within one user

- **Device:** cloud services' datacenter hardware.
- **Evidence:**
  - In Alibaba's consumer-chat trace, the hit ratio with an unlimited cache was 62%, 80% of reuses came within 10 minutes, and reuse between users was low: "users tend to customize their own system prompts". Its business-API trace reached 54%, with 80% of reuses within 10 seconds.
  - On Chutes, 99% of reuse came within 15 minutes, counted per user and model; the paper doesn't state the period this covers.
  - Anthropic and OpenAI document their prompt caches as shared only within an organization or a workspace. An audit published at ICML 2025 found caches shared across users at seven API providers at the time, OpenAI's text-embedding-3-small API among them, since patched.
- **Limits:** these are cloud services, not a team. That a cache shared within a label keeps most of this reuse is our inference, not a measurement.
- **Grade:** published: "KVCache Cache in the Wild" (Alibaba's traces, two weeks, with results from one representative day of each); "A Year in LLM Serving" (Chutes); the providers' documentation, read 2026-12-01; Gu et al., "Auditing Prompt Caching in Language Model APIs", ICML 2025.

## 4. What does Kubernetes see, and miss, of a host's GPU and NPU?

### On a Strix Halo, Kubernetes doesn't see the GPU's memory

- **Device:** the Strix Halo's GPU, on Vulkan and ROCm.
- **Mechanism:** a pod's memory limit and the kubelet's eviction signal both count memory charged to Linux cgroups, and GTT memory isn't charged to any cgroup.
- **Evidence:**
  - Loading Qwen3-4B at 262,144 tokens added 40,155 MiB of GTT and took 40,482 MiB from the host's available memory.
  - Meanwhile, the pod's `memory.current` rose 158 MiB, and the kubelet's `memory.available`, which its eviction threshold reads, fell 86 MiB.
  - On ROCm's default path, the pod's cgroup saw 651 of 3,781 MiB, and a 2 GiB memory limit didn't stop the engine loading.
- **Which number to read:** the driver's node-wide `mem_info_gtt_used` gives the true total. The engine's own `drm-total-gtt` read 584 MiB while the memory showed under `drm-resident-gtt` (40,157 MiB), and adding up `drm-resident-gtt` across processes counts a shared buffer twice. On this GPU, the `vram` keys also count GTT: the same engine showed `drm-total-vram` at 39,574 MiB.
- **Conditions:** Lemonade v2026.47.1 on Vulkan, one reading before and one 3 s after the load; ROCm: llama.cpp b12644 on TheRock 10.2.0.
- **Limits:**
  - One reading, one model, and one context size.
  - A discrete GPU's VRAM is also outside the cgroup, but that wasn't measured.
- **Grade:** one session.

### Past the GTT cap, a new engine still loads, with no warning, and runs slower from ordinary memory

- **Device:** the Strix Halo's GPU.
- **Evidence:**
  - In one Lemonade pod already holding two Qwen3-4B engines at 131,072 tokens, a third at 262,144 tokens loaded in 10.5 s.
  - GTT in use stopped at 63,620 MiB. The third engine put 21,691 MiB in GTT and 20,091 MiB in ordinary process memory, and the pod's `memory.current` rose to 22,613 MiB.
  - It decoded at 36.9 tok/s, against 67.0 tok/s for an engine inside GTT.
  - Neither Lemonade nor llama.cpp logged a warning.
- **Conditions:** Lemonade v2026.47.1 with `max_loaded_models` set to 3.
- **Limits:**
  - One decode request per engine.
  - The two engines also differ in context: 262,144 against 131,072 tokens.
  - The prompt wasn't recorded.
- **Grade:** one session.

### Kubernetes bills a shared model file's page cache to the first pod that reads it, and keeps counting it after the pods are gone

- **Device:** a Strix Halo host's NVMe drive and page cache; no GPU involved.
- **Evidence:**
  - Two pods read the same 2,382 MiB model file and shared its page cache.
  - The first reader's cgroup was charged 2,388 MiB and the second's 0.4 MiB (n = 5). The second read took 0.076 s, against 0.666 s for the first, which came from the NVMe drive.
  - The kubelet's `memory.available` fell 2,364 MiB after the first read, and was still 2,367 MiB lower after both pods were deleted. The host's available memory didn't fall.
- **Mechanism:** the kubelet counts a cgroup's working set as `memory.current` minus `inactive_file`, and with the multi-generational LRU, freshly read pages count as active. When the first pod is deleted, its charge moves to the parent slice, not to the pod still using the pages ([Kubernetes issue 43916](https://github.com/kubernetes/kubernetes/issues/43916), open).
- **Conditions:** two pods with a 64 MiB memory request and a 4 GiB limit; cgroup v2 with the kernel's multi-generational LRU on; the reader mapped the file and touched every 4 KiB page, as llama.cpp's loader does.
- **Limits:**
  - One file size.
  - No run with the multi-generational LRU off.
  - How long the pages take to drop out of the kubelet's count wasn't measured.
- **Grade:** one session.

### Kubernetes has no control for memory bandwidth, CPU frequency, or package power

- **Device:** the Strix Halo's CPU, for the caps' effects.
- **Evidence:**
  - Every bandwidth cap and frequency cap in section 2 was written by hand, through Linux's resctrl file system and the CPU's `scaling_max_freq`.
  - The Kubernetes proposal that covered memory bandwidth, KEP-3008 (QoS-class resources), was closed unmerged as inactive on 2026-07-17.
  - The CPU manager's `static` policy, with its `full-pcpus-only` and `prefer-align-cpus-by-uncorecache` options, can give a Guaranteed pod whole cores or one chiplet's cores. It doesn't keep a workstation owner's processes off them.
- **Limits:** containerd can assign bandwidth classes per pod, and its NRI resource-policy plugins set frequency limits per CPU pool. Neither was tested here.
- **Grade:** published (Kubernetes and containerd documentation, read 2026-12-01), with one session for the caps' effects.

### The GPU goes to one pod whole, and nothing in Kubernetes accounts GPU memory between pods

- **Device:** the Strix Halo's GPU.
- **Evidence:**
  - AMD's device plugin offered the host's one `amd.com/gpu`, which the Lemonade pod held, so the test pods had to run privileged to reach the GPU.
  - AMD's Dynamic Resource Allocation (DRA) driver published the GPU as one whole device (65,579,952 KiB of memory and 40 compute units), with no way to share it by memory between pods, and no NPU device.
  - Kubernetes' extended resources and DRA count an amount declared when a pod is scheduled, not the memory actually used.
  - In the earlier prototype, a generic device plugin (squat/generic-device-plugin 0.2.0) shared the GPU's device files between two restricted Lemonade pods on ROCm. Each pod held its own 16.645 GiB of GTT, and neither pod's memory cgroup was charged for it.
- **Conditions:** K3s v1.37.2+k3s1; the DRA driver tested on 2026-11-24; the generic plugin on 2026-11-18, with Qwen3-30B-A3B Q4_0 on TheRock 10.1.0, in one run.
- **Limits:**
  - With DRA, several pods can reference one shared claim to a device; that wasn't tested with AMD's driver on this GPU.
  - The generic plugin's 0.2.0 image had 36 high-severity CVEs in a Trivy scan, so it can't be used as shipped.
- **Grade:** one session for the plugin and driver; published (Kubernetes documentation) for the counting; prototype for the shared pods.

### On a Strix Halo, an NPU engine ran in a restricted pod once three host problems were fixed, but only through a generic device plugin

- **Device:** the Strix Halo's NPU.
- **Evidence:**
  - FastFlowLM, Lemonade's NPU engine, refused to load with NPU firmware 1.0.0.166; it needs 1.1.0.0 or later.
  - K3s's containerd allowed 8 MiB of locked memory. Raising its `LimitMEMLOCK` to 64M failed, and 128M worked.
  - The NPU driver package from Lemonade's PPA didn't build for kernel 7.0; the kernel's own `amdxdna` driver, with firmware 1.1.2.65, worked.
  - Once those were fixed, FastFlowLM ran in a restricted pod that got `/dev/accel/accel0` from the generic device plugin above, and the pod's memory limit bounded the NPU's memory.
  - No AMD-supported route gives a pod the NPU: AMD's DRA driver doesn't publish it.
  - In a pod without `/dev/accel`, FastFlowLM v1.0.11 in Lemonade v2026.47.1 reported "Requires AMD XDNA 2 AMD NPU".
- **Conditions:** 2026-11-24, K3s on kernel 7.0; the FastFlowLM version in the working run wasn't recorded.
- **Limits:**
  - A functional test, with no speed measured.
  - FastFlowLM ignores a request's `cache_prompt` (read from its source); its prompt cache can only be turned off for the whole engine.
  - That an engine per label keeps labels apart is measured for llama.cpp only.
- **Grade:** one session.

### ROCm's udmabuf path lets Kubernetes see GPU memory on a Strix Halo, but slowed prefill 5.5% and decode 3.9%, and once crashed the host on kernel 7.0

- **Device:** the Strix Halo's GPU, on ROCm.
- **Evidence:**
  - With `HSA_USE_UDMABUF=1` and a raised udmabuf size limit, the pod's `memory.current` read 4,283 MiB, against 653 MiB on ROCm's default path.
  - The kubelet's `memory.available` fell 4,308 MiB, and a 2 GiB pod limit stopped the engine with an out-of-memory kill during the load.
  - Prefill fell from 2,313 to 2,186 tok/s, and decode from 64.32 to 61.84 tok/s (n = 5).
  - Once, on kernel 7.0.14, a ROCm engine on this path, started outside the test harness, set off a warning in the GPU driver's buffer import; kernel memory was then corrupted, and the host panicked. From the warning's site and the kernel source, the likely cause is a udmabuf bug fixed in Linux 7.2, and not in 7.0's stable releases. The crash wasn't reproduced, and `shmem_enabled` at the time wasn't recorded; about 8 runs at `never` earlier that day were clean.
- **What it needs:** `/dev/udmabuf` beside `/dev/kfd` and the render node, so the pod needs the `kvm` group as well as `render`; and udmabuf's `size_limit_mb` raised above the largest allocation, since at its default of 64 the model didn't load.
- **The likely cause of the cost,** from the source, not tested: udmabuf hands the GPU scattered 4 KiB pages, while ROCm's default path allocates contiguous chunks of up to 4 MiB.
- **Conditions:** llama.cpp b12644 on TheRock 10.2.0, Qwen3-4B with `-ngl 99 -c 8192`, a 1,987-token prompt and 256 output tokens; privileged pods with `/dev/kfd`, the render node, and `/dev/udmabuf`; the kernel's `shmem_enabled` at `never`.
- **Limits:**
  - The bug needs 2 MiB pages behind the buffer. From the source and a probe, ROCm gets those only when `shmem_enabled` is `within_size` or `always`; so on kernel 7.0, the settings that avoid the bug also leave every page at 4 KiB.
  - The fix is in Linux 7.2 and wasn't marked for the stable releases, which ended at 7.0.14, so only a distribution's backport brings it to a 7.0 kernel.
  - Lemonade 2026.48.3 ships ROCm b12223 on TheRock 10.1.0, which predates this path.
  - A pod without privileged mode wasn't tested.
- **Grade:** one session.

## 5. What does hosting an agent cost?

### Coder hosted Claude Code in a restricted container with no Lemonnetes code, and the shared prompt cache cut a repeated call's first token from 10.150 s to 0.041 s

- **Device:** a second Strix Halo's CPU, shared with other users.
- **Evidence:**
  - Coder's own Helm chart hosted Claude Code in a workspace pod, from a template of 160 lines and 100 lines of namespace, RBAC, and NetworkPolicy YAML.
  - The workspace ran under restricted Pod Security: uid 1000, every capability dropped, and no ServiceAccount token. A request from it to the internet got no HTTP response.
  - Claude Code's first call sent 9,460 prompt tokens for a one-word task. All of them were read, and the first token came in 10.150 s.
  - A repeat of that call reused 9,459 tokens from llama-server's prompt cache, and its first token came in 0.041 s. Claude Code reported 15,108 ms and 2,865 ms of API time for the two calls.
  - A task with Claude Code's Write and Bash tools (write a Python file, run it, and report its output) finished in 3 turns, with 27,003 ms of API time.
- **Two settings it needs:**
  - For a model it doesn't recognize, Claude Code assumed a context window of 1,000,000 tokens, against the engine's 32,768. Setting `CLAUDE_CODE_MAX_CONTEXT_TOKENS` to the engine's context changed what it reported.
  - Every usage count it received was 0, because Lemonade's Anthropic Messages route doesn't ask llama-server for usage when it streams.
- **Conditions:**
  - 2026-12-01, on kind v0.33.0 (Kubernetes v1.35.8, containerd 2.3.4, kernel 7.0.0-42-generic).
  - Other users' work held 97 GiB of the host's 125 GiB of memory.
  - Coder 2.40.0 with PostgreSQL 17, and Claude Code 2.1.334 on a `node:24-bookworm-slim` image.
  - The workspace requested 250m of CPU and 512 MiB, with limits of 2 CPUs and 2 GiB.
  - NetworkPolicy let the workspace reach only cluster DNS, Coder, and Lemonade.
  - Lemonade 2026.48.3 ran llama-server b12233 on the CPU, with Qwen3-0.6B Q4_0 at a `ctx_size` of 32,768.
  - Claude Code called Lemonade directly, since Lemonnetes's gateway didn't serve Anthropic's Messages API yet.
  - Each check ran once.
- **Limits:**
  - The workspace's own memory, CPU use, and start time weren't measured.
  - Nor were the gateway in the path, per-person keys, a model large enough for real tasks, a GPU, a long session, or a person typing in Coder's browser terminal.
  - On a shared host, the times are observations, not benchmarks.
- **Grade:** one session.

### On a Strix Halo's GPU, Qwen3.6-35B-A3B and gpt-oss-120b each passed 15 of 15 Claude Code tasks and recalled a planted code after compaction

- **Device:** the Strix Halo's GPU.
- **Evidence:** five small tasks, each passed or failed by its test command, 3 times per task per model, so 15 runs per model:

| Model and quantization | Tasks passed, of 15 | Passed per task: implement, bug fix, flag, rename, CSV | Wall time per run, median (p10–p90) | TTFT of a session's later calls, median (p90), n | TTFT of a session's first call, median | Share of a later call's prompt read from the cache, median |
| --- | --- | --- | --- | --- | --- | --- |
| Qwen3.6-35B-A3B, UD-Q4_K_XL | 15 | 3, 3, 3, 3, 3 | 28.3 s (22.1–41.8) | 0.30 s (0.53), 106 | 9.1 s | 0.988 |
| Qwen3-Coder-30B-A3B-Instruct, Q4_K_M | 14 | 2, 3, 3, 3, 3 | 38.9 s (28.7–46.5) | 0.32 s (0.44), 189 | 10.4 s | 0.994 |
| Qwen3-30B-A3B-Instruct-2507, Q4_0 | 10 | 2, 2, 3, 2, 1 | 52.2 s (25.7–83.6) | 0.32 s (0.56), 192 | 9.1 s | 0.988 |
| gpt-oss-20b, Q4_K_M | 10 | 3, 3, 1, 0, 3 | 46.8 s (17.2–168.5) | 0.21 s (0.28), 122 | 5.3 s | 0.985 |
| gpt-oss-120b, Q4_K_M | 15 | 3, 3, 3, 3, 3 | 27.8 s (17.7–55.1) | 0.51 s (0.73), 160 | 0.40 s, with the previous run's prefix still cached | 0.989 |

- **Failed runs,** one cause per run, taken from its logs in this order of precedence: an HTTP 500 from llama-server's output parser, work on files outside the repository, then the 30-turn cap. No failed run had another cause.

| Model | Failed runs | HTTP 500 from llama-server's output parser | Worked on files outside the repository | Hit the 30-turn cap |
| --- | --- | --- | --- | --- |
| Qwen3.6-35B-A3B | 0 | 0 | 0 | 0 |
| Qwen3-Coder-30B-A3B-Instruct | 1 | 0 | 1 (implement) | 0 |
| Qwen3-30B-A3B-Instruct-2507 | 5 | 0 | 5 (CSV twice, implement, rename, and bug fix) | 0; the bug-fix run also hit it |
| gpt-oss-20b | 5 | 4 (rename 3 times, flag once) | 0 | 1 (flag, with no test added) |
| gpt-oss-120b | 0 | 0 | 0 | 0 |

- **The prompt cache:** a session's first call read Claude Code's instructions and tools, a median of 9.6K–9.8K prompt tokens with the Qwen models' tokenizers and 7.8K with gpt-oss-20b's. At the median, each model's later calls read 98.5–99.4% of their prompts from the slot's cache.
- **gpt-oss-20b's errors:** 43 HTTP 500 responses on `/v1/messages`, in 5 of its 15 runs, each with llama-server's message "The model produced output that does not match the expected peg-native format", and 7 errors in mid-stream. Claude Code retried, then ended 4 of those sessions on the error. No other model got an HTTP error.
- **Work outside the repository:** in the 6 such runs, Qwen3-Coder-30B-A3B-Instruct and Qwen3-30B-A3B-Instruct-2507 opened or wrote files under `HOME` instead of in the repository, Claude Code's working directory, then reported success. Qwen3-30B-A3B-Instruct-2507's files included Claude Code's own `~/.claude/projects/` directory.
- **gpt-oss-120b's memory:** loaded, it left 3,076 MiB of the 64,043 MiB of GTT free, and GTT in use peaked at 61,055 MiB during its runs, sampled every second. Host memory available fell by as much as GTT rose, so nothing spilled into ordinary process memory. The load took 16.8 s.
- **No run** ran out of context or timed out. One gpt-oss-20b run passed its test after hitting the 30-turn cap, and counts as passed.
- **Compaction,** one session per model, with Claude Code's context set to 24,576 tokens, 8,192 below the engine's:

| Model | Compacted on turn | Summaries, all non-empty | Summaries that kept the planted code | The turn after compaction, asked for the code without reading a file |
| --- | --- | --- | --- | --- |
| Qwen3.6-35B-A3B | 2 | 3, of 2,329–4,471 characters | 3 of 3 | The correct code |
| Qwen3-30B-A3B-Instruct-2507 | 2, after turn 1 hit its 5-turn cap | 2, of 1,877–2,283 characters | 2 of 2 | The correct code |
| Qwen3-Coder-30B-A3B-Instruct | 1 | 2, of 2,463–2,508 characters | 1 of 2 | No answer: told not to read any file, it called Read and Bash, and hit the 3-turn cap |
| gpt-oss-20b | 2 | 3, of 1,908–5,041 characters | 0 of 3 | A code it invented |
| gpt-oss-120b | 1 | 2, of 3,087–3,862 characters | 1 of 2 | The correct code |

- **Claude Code's output budget:** with `CLAUDE_CODE_MAX_CONTEXT_TOKENS=24576` alone, Claude Code answered on turns 1 and 2 that the prompt was too long, without sending a request: Lemonade logged none. It reserves its default output budget inside the context it's given. With `CLAUDE_CODE_MAX_OUTPUT_TOKENS=4096` added, it sent every turn, and the table above comes from that second attempt.
- **Conditions:**
  - 2026-12-01, one session; the common conditions above.
  - Lemonade 2026.48.3, in a privileged pod, on Vulkan, with its llama-server b12233 and `radv_clear_lds=true`.
  - Lemonade's `ctx_size` of 32,768 with `--parallel 2 --kv-unified`: two slots sharing one 32,768-token KV cache, so one request could use all 32,768 tokens, the context per request of the chart's `ctxSize: 32768`.
  - `--cache-ram 0 --no-cache-idle-slots`, as the chart sets, and the prompt cache on. No `-ngl`, `-fa`, `-b`, or `-ub` flag, so llama.cpp's defaults.
  - The models of Lemonade's registry, all unsloth's GGUF files: Qwen3.6-35B-A3B at UD-Q4_K_XL, with its F16 `mmproj` file; Qwen3-Coder-30B-A3B-Instruct at Q4_K_M; Qwen3-30B-A3B-Instruct-2507 at Q4_0, the registry's quantization, not the Q4_K_M of the other findings; gpt-oss-20b at Q4_K_M; and gpt-oss-120b at Q4_K_M, in two files. Each model loaded before its run's clock started.
  - Claude Code 2.1.334, from npm, in a container on the host with host networking, from `node:24-bookworm-slim` (Node 24.23.0), with Debian's Python 3.11.2, pytest 7.2.1, and Git 2.39.5 for the tasks' tests. `HOME` was a new directory for each run, apart from the repository.
  - Claude Code called Lemonade's `/v1/messages` directly, not through the gateway, with `ANTHROPIC_BASE_URL` at Lemonade, `ANTHROPIC_AUTH_TOKEN` set to Lemonade's API key, `ANTHROPIC_MODEL`, `ANTHROPIC_DEFAULT_OPUS_MODEL`, `ANTHROPIC_DEFAULT_SONNET_MODEL`, `ANTHROPIC_DEFAULT_HAIKU_MODEL`, and `CLAUDE_CODE_SUBAGENT_MODEL` all set to the model under test, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`, `CLAUDE_CODE_ATTRIBUTION_HEADER=0`, and `DISABLE_AUTOUPDATER=1`. The task runs didn't set `CLAUDE_CODE_MAX_CONTEXT_TOKENS`.
  - Each run: `claude -p "<task>" --output-format stream-json --verbose --max-turns 30 --allowedTools Read Write Edit Bash`, then the task's test command in the same image with no network, after the original test files were put back.
  - The tasks, each in a new Git repository, each test checked to fail on the starting files and to pass with a reference fix: (1) implement `slugify` to pass 5 given tests; (2) fix a planted off-by-one error in `moving_average`, with 3 tests; (3) add a `--shout` flag to an argparse CLI, with a test, where a hidden test of the flag must pass and the repository's test file must name `--shout`; (4) rename `calc_total` to `compute_invoice_total` across three modules and the tests, where a hidden test must pass and no `calc_total` may remain; (5) write a script that sums the `amount` column of a 40-row CSV file with quoted commas, to the known total of 46,924.
  - The order: for the first four models, 3 blocks, one per repetition, each a random permutation of the 20 pairs of model and task. gpt-oss-120b ran after them, its 15 runs in a random order of their own, then its compaction session, all on one loaded engine. So a session's first call usually found the previous run's identical prompt still in the slot's cache, which the interleaved models' first calls rarely did.
  - A watcher read GTT every second during gpt-oss-120b's runs, to stop them if less than 256 MiB stayed free.
  - For each call, the prompt tokens read, output tokens, and TTFT from Lemonade's log, and the prompt's size from llama-server's slot release.
  - Compaction: `CLAUDE_CODE_MAX_CONTEXT_TOKENS=24576` and `CLAUDE_CODE_MAX_OUTPUT_TOKENS=4096`. Each turn ran `claude -p --max-turns 5 --allowedTools Read`, with `--continue` after the first turn, and read one file of about 4,250 words, the first of which held the planted code. After Claude Code's `compact_boundary` event, one more turn, with `--max-turns 3`, asked for the code from memory.
- **Limits:**
  - One host, one session, and n = 3 per model and task; one compaction session per model.
  - Small synthetic tasks, each in its own Git repository.
  - Claude Code called Lemonade directly, not through the gateway, outside a Coder workspace.
  - `HOME` and the repository were separate directories. In a workspace, a project sits inside the home folder, and that layout wasn't tested.
  - The engines ran without the flags that [design.md](design.md#engine-flags-after-the-release) plans: `-fa on`, and `-b 2048 -ub 2048` for these mixture-of-experts models.
  - gpt-oss-120b ran after the other models, not interleaved with them, so its first calls' times don't compare with theirs.
- **Grade:** one session, with the runs in randomized order.

### Through the gateway on a Strix Halo's GPU, with Claude Code's answers capped, Qwen3.6-35B-A3B passed 15 of 15 tasks at each of four settings and never compacted in 60 runs

- **Device:** the Strix Halo's GPU.
- **Evidence:** the previous finding's five tasks, 3 times each, so 15 runs per setting, run by Claude Code in a Coder workspace, with every call through the gateway with a person's key. Claude Code's context, `CLAUDE_CODE_MAX_CONTEXT_TOKENS`, was the engine's `ctxSize`, as the agents template sets it, and its output cap, `CLAUDE_CODE_MAX_OUTPUT_TOKENS`, an eighth of that. The first setting is the template's and `demo.yaml`'s:

| Engine setting | Claude Code's context and output cap | GTT in use | Tasks passed, of 15 | Runs that compacted | Wall time per run, median (min–max) | TTFT of a session's later calls, median (p90) | Share of a later call's prompt read from the cache, median |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `ctxSize` 32,768, 1 slot | 32,768 and 4,096 | 23,150 MiB | 15 | 0 | 28.4 s (22.1–104.4) | 0.40 s (10.8) | 0.983 |
| `ctxSize` 65,536, 1 slot | 65,536 and 8,192 | 23,815 MiB | 15 | 0 | 30.6 s (21.3–41.2) | 0.41 s (11.2) | 0.982 |
| `ctxSize` 65,536, 2 slots with `--kv-unified` | 65,536 and 8,192 | 25,224 MiB | 15 | 0 | 32.3 s (22.1–99.2) | 0.44 s (11.2) | 0.979 |
| The same, with `preserve_thinking` false | 65,536 and 8,192 | 25,364 MiB | 15 | 0 | 36.5 s (21.8–47.1) | 0.44 s (11.3) | 0.976 |

- **Without the output cap,** on the first engine setting, with Claude Code's context at 32,768, a day earlier: 13 of 15 tasks passed; every run compacted, 12 of the 15 three times, where Claude Code stops with "Autocompact is thrashing: the context refilled to the limit within 3 turns of the previous compact, 3 times in a row"; the median run took 118 s; a session's later calls' TTFT was 1.99 s at the median (p90 10.48 s, n = 132); and 0.878 of a later call's prompt came from the cache. Claude Code's first request was about 12,000 tokens. Claude Code reserves its default output budget inside the context it's given, so at 32,768 tokens without the cap it had little room beyond that first request.
- **A larger context, a second slot, and `preserve_thinking` false added nothing** to the tasks passed or the compactions. The median wall time rose from 28.4 s to 36.5 s across the four settings, in the order they ran.
- **Compaction,** one session per engine setting, without the output cap: 8 turns, each reading one file of about 4,250 words, the first of which held a planted code, then a turn asking for it from memory. The first setting compacted on turn 2 and the fourth on turn 6, and both answered with the code from memory. The second never compacted, but on turn 1 it didn't call its Read tool, asked where the file was, and later said it never read it. The third compacted on turn 6, and its last summary kept the code, but it named another file as the first it read. Each is one session, so these show what can happen, not a rate.
- **Conditions:**
  - 2026-12-02, one session; the uncapped run, 2026-12-01; the common conditions above.
  - Lemonade 2026.48.3 on Vulkan, with its llama-server b12233 and `radv_clear_lds=true`, installed by the chart with the agents playbook's Qwen3.6-35B-A3B entry (unsloth's UD-Q4_K_XL, with its F16 `mmproj` file) and `engineParallel` 1 or 2, so llama-server's `--ctx-size` was `ctxSize` times the slots: 32,768, 65,536, or 131,072.
  - No engine flags in the model's entry, so Lemonade applied its defaults for Qwen3.6's architecture: `--temp 1.0 --top-p 0.95 --top-k 20 --min-p 0.00 --repeat-penalty 1.0` and the chat template's `preserve_thinking` true, which the fourth setting turned off. The chart's `--cache-ram 0 --no-cache-idle-slots`.
  - Claude Code 2.1.334 in the agents workspace image, with Python 3.13 and, added for this run, pytest, so the tasks' tests ran where Claude Code did. The uncapped run's image had no pytest, and its tests ran outside the workspace.
  - Claude Code's other settings as the agents template sets them: `ANTHROPIC_MODEL` and the other model variables all Qwen3.6-35B-A3B, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`, `CLAUDE_CODE_ATTRIBUTION_HEADER=0`, and the gateway's CA.
  - Each run: `claude -p "<task>" --output-format stream-json --verbose --max-turns 30 --allowedTools Read Write Edit Bash` in a new Git repository in the workspace. The 15 runs in a random order, the same order for every setting.
  - GTT read from the host; GTT capped at 62.5 GiB. TTFT and cache reads from Lemonade's log.
- **Limits:**
  - One host, one session, and n = 3 per task and setting; one compaction session per setting.
  - The settings ran in sequence, not interleaved, so the rise in wall time isn't separated from drift.
  - The uncapped run also lacked pytest in the workspace, so its 2 failures aren't the cap's alone: one of them couldn't run its tests. Its compactions are the cap's.
  - The same five small synthetic tasks as the previous finding; no long sessions, and no one else using the engine.
- **Grade:** one session, with the runs in randomized order.

### Published agent sandboxes are small and mostly idle at the median, with a large tail

- **Device:** datacenter servers.
- **Evidence:**
  - Ambar measured a median of 396 MB per container for mini-SWE-agent and 635 MB for a DABStep agent, at the end of each task.
  - The median tool call touched 4–6% of that memory, and half of tasks used less than 10.5% and 38% of a CPU core.
  - On the densest hosts of the sandbox workloads Ambar measured, sandboxes reserved 93% and 96% of the host's memory and used 68% and 57%, and interactive sandboxes waited for their user 66–90% of the time.
  - Moving idle sandboxes' memory to slower tiers and compressing it fit 5.9 times as many agents per server, with task latency up about 6% (Ambar).
  - AgentSysBench reports a median sandbox peak of "about 0.8 GB" (its wording), and one session that peaked at 28 GB "during compilation and unit tests".
- **Conditions:**
  - Ambar: 100 SWE-bench Verified tasks and 100 DABStep tasks, with Qwen3-235B-A22B-Instruct on 8 A100 GPUs, and eight sandbox workloads of one day each.
  - AgentSysBench: controlled runs of 10 applications, with sandboxes and the engine on one NVIDIA GPU server, in Docker; measurement method not stated.
- **Limits:** datacenter setups; neither ran agents on an APU or beside an engine on one chip.
- **Grade:** published: Can et al., "Ambar: Memory Management for Agentic AI Sandboxes at Scale", arXiv 2611.35212; Chang et al., "From LLM Inference to Agentic Workloads" (AgentSysBench), arXiv 2608.15127.

### One out-of-memory kill in a container ends every process in it

- **Device:** the Strix Halo's CPU and memory; no GPU involved.
- **Evidence:**
  - When many agents ran in one pod and the pod reached its memory limit, Kubernetes killed the whole container: every agent in it, and the test harness with them.
  - With cgroup v2, the kubelet sets `memory.oom.group=1` on every container, unless the kubelet's configuration sets `singleProcessOOMKill: true`.
- **Conditions:** K3s v1.37.2+k3s1, 2026-11-30; one run.
- **What it means for a workspace (derived):** a workspace that reaches its memory limit loses every process in it, the agent and its tools together.
- **Grade:** one session, and published (Kubernetes documentation).

### A new sandbox reached the internet and the API server before its NetworkPolicy applied; waiting until it reaches neither cluster DNS nor the internet made a sandbox's start 2.90 s

- **Device:** the Strix Halo's CPU, shared with other users; no GPU involved.
- **Evidence:**
  - Through the code runner, a sandbox's program connected to 1.1.1.1 on port 443 and to the API server, and then failed to connect to the gateway, while the sandbox's namespace denied all traffic, and agent-sandbox's own policy for it denied all traffic too. A pod started earlier in the same namespace was refused all three.
  - With the sandbox ready only once it reaches neither cluster DNS, on TCP port 53, nor 1.1.1.1, the program's connections all failed, and a sandbox was ready a median of 2.90 s after its claim (1.90–2.92 s, n = 20). Without the check, it was ready in 0.90 s (0.90–1.39 s, n = 10). With a check of the API server alone, it was ready in 1.90 s (0.91–2.92 s, n = 10), so the API server was refused about a second before cluster DNS or the internet. The check runs once a second.
  - With one sandbox started ahead in agent-sandbox's warm pool, a call 5 s after the one before took a waiting sandbox and ran a median of 63 ms after its claim (57–64 ms, n = 15). Calls back to back outran the pool's refill: the first ran after 65 ms, and the next 19 after a median of 0.97 s (0.84–2.09 s). Each call's sandbox had a pod name no other call's had, and none of them stayed waiting.
- **Conditions:** kind v0.33.0 with Kubernetes v1.35.8 and kindnetd v20260820, agent-sandbox v1.0.12, Python 3.14 in the sandbox, host kernel 7.0.0-42, 2026-12-02. Times are the code runner's, from creating the claim until it was Ready, for sequential calls with one sandbox at a time.
- **Limits:** one network plugin; others may apply policy before a pod's network is up, or later. One session.
- **Grade:** one session.

### Without Node.js, the docs fetcher kept none of a page's links on kubernetes.io or helm.sh; with Node.js, it kept them, for 165 MiB more in its image

- **Device:** none involved; a host's CPU, fetching over the internet.
- **Evidence:** mcp-server-fetch 2026.11.27 converted three pages to Markdown, once with readabilipy's Python extractor, as the docs fetcher runs, and once with Mozilla's Readability.js under Node.js. "Links" counts the Markdown links in its output, against the links in the page's `<main>` that aren't anchors on the same page.

  | Page | Links in `<main>` | Python extractor: links, characters | Readability.js: links, characters |
  | --- | --- | --- | --- |
  | kubernetes.io, the NetworkPolicy API reference | 51 | 0, 69,251 | 35, 71,775 |
  | helm.sh, Using Helm | 18 | 0, 19,156 | 23, 20,321 |
  | docs.github.com, workflow syntax | 232 | 235, 237,191 | 235, 237,191 |

  docs.github.com answered the server's request for Markdown with Markdown, so neither extractor ran on it. On helm.sh, Readability.js's output held more links than the page's `<main>`, 23 against 18. Node.js 26.14.0's binary is 152,852,192 bytes, and Readability.js's dependencies, jsdom 31.0.1 and @mozilla/readability 0.6.0 among 30 packages, 19,948,564 bytes; the docs fetcher's image without them unpacks to 112,183,808 bytes.
- **Conditions:** Python 3.12 for the extraction, on 2026-12-02; the image as built for amd64.
- **Limits:** three pages, one each; whether a model navigates worse without links isn't measured.
- **Grade:** one session.

## 6. Does a workstation's owner notice?

### Under busy agents and an engine, 66.4% of the owner's frames ran more than 1 ms late, until the owner's session got a higher CPU weight

- **Device:** the Strix Halo's CPU for the owner's probe and the agents, and its GPU for the engine.
- **Mechanism:** the kubelet gives all pods together (`kubepods.slice`) a CPU weight of 1,250, against 100 for the owner's login session (`user.slice`). When the CPU is contended, pods outweigh the owner 12.5 to 1.
  - The kubelet scales that weight with the node's allocatable CPU, 1,024 shares per CPU. Reserving CPU for the system (`systemReserved.cpu`) brings it below the owner's 100 only at 2.5 allocatable CPUs or fewer (derived).
  - Upstream: [kubernetes issue 139790](https://github.com/kubernetes/kubernetes/issues/139790), with its fix open on 2026-12-01.
- **Evidence:**
  - A probe in the owner's session ran a frame loop (sleep 16 ms, then compute for 4 ms) beside 48 busy agents and an engine decoding without pause.
  - Over 5 randomized blocks, 66.4% of frames finished more than 1 ms late, with a median of 2.10 ms late and a 99th percentile of 4.43 ms.
  - With `CPUWeight=10000` on `user.slice`, 3.8% did: 62.4 points fewer [−66.2, −58.6], Holm-corrected p = 1.7 × 10⁻⁵. The median was 0.11 ms late, and the 99th percentile 3.10 ms (0.698 of before [0.634, 0.769]).
  - In an earlier session, the worst frame went from 45.5 ms late to 4.1 ms, and the engine decoded at 44.8 tok/s with the weight against 43.8 tok/s without.
- **Conditions:** 2026-12-01, with the earlier session on 2026-11-30; a Python probe at the default scheduling class and priority, 60 s per run; the same agents as in section 2; on an idle host, the median frame was 0.14 ms late.
- **Limits:**
  - Wake-ups more than 1 ms late rose with the weight in all 5 blocks, from 0.17–0.37% to 0.59–0.70% of samples, for reasons not yet known.
  - The weighted 99th percentile, 3.09–3.12 ms in every block, matches the Linux scheduler's default time slice for 32 CPUs (0.75 ms × 4). That's a hypothesis, not a measurement.
  - A synthetic probe stood in for the owner's applications, and the 1 ms threshold isn't a measure of what a person perceives.
  - The owner's own use of the GPU wasn't tested.
- **Grade:** replicated.

## 7. What do real chat and agent workloads look like?

### People driving coding agents leave the model idle for 71.4% to 97.1% of a session, and agents call it one request at a time

- **Device:** cloud model APIs and a public inference service.
- **Evidence:**
  - FreeInference: the user was idle for 49.1% of session time, tools ran for 22.3%, and the model spent 18.3% decoding and 10.3% reading prompts (means over sessions).
  - TraceLab: 92.3% human thinking, 4.8% tools, and 3.3% model generation.
  - With no person in the loop, the model takes 69.4–98% of the time (Kim et al.; Yuan et al.).
  - GitHub Copilot's coding agent:
    - consecutive model calls came 1.2 s apart at the median within a turn (95th percentile 37 s), and 172 s apart across turns (95th percentile 4,500 s);
    - tool calls took 166 ms at the median and 79 s at the 99th percentile;
    - the median turn had 1.15 model calls in flight at once (90th percentile 1.4), and 93% of tool batches held one call.
  - FreeInference: subagents appeared in 6.8% of sessions, and 79.5% of fan-outs spawned one child.
- **Conditions:**
  - FreeInference: a provider's trace of human-driven coding-agent sessions on a public inference service, 3.5 months, 13 agent harnesses.
  - TraceLab: 43 developers' own Claude Code and Codex logs, 4,265 sessions.
  - Copilot: the first week of June 2026, 13.5 million sessions, US regions only, from the paper's first version, which this page cites throughout; its second version's June–July sample gives similar figures, such as 1.17 model calls in flight per turn.
  - Kim et al.: Llama-3.1-8B on one A100 40 GB and Llama-3.1-70B on 8 A100s, on vLLM 0.6.6, with HotpotQA, WebShop, MATH, and HumanEval agents.
  - Yuan et al.: Claude Code on self-hosted Qwen3.6-27B and Gemma4-31B, on vLLM 0.20.0 with tensor parallelism 2 on 2 H100 NVL GPUs.
- **Limits:** no study reports one team's arrival pattern, or how many requests one person has in flight.
- **Grade:** published:
  - Nixon et al., "From Requests to Sessions" (FreeInference), Zenodo, 2026-11-03;
  - Zhu et al., "TraceLab", arXiv 2606.30560;
  - Liu et al., "Agentic Coding in the Wild", arXiv 2608.00101v1;
  - Kim et al., HPCA 2026;
  - Yuan et al., IISWC 2026.

### Agent calls carry 56,210 to 122,100 prompt tokens at the median, and most of each prompt repeats the previous call's

- **Device:** cloud model APIs and a public inference service.
- **Evidence:**
  - Copilot's median call sent 68K prompt tokens, 63K of them from the provider's cache, and got 247 back. Its median session made 15 calls.
  - On one public day of Copilot's data (2026-06-04, 55,143 sessions), we computed a median of 56,210 prompt tokens (47,205 cached), 175 output tokens, and 11 calls per session.
  - FreeInference's median request had 122.1K input tokens, of which 493 weren't cached, and 222 output tokens.
  - In TraceLab, 95.7% of input tokens were read from the providers' prompt caches.
  - When FreeInference's requests were replayed through a simulated cache, keeping entries 15 minutes left 58.6% more new prefill than a cache that never evicts; 30 minutes left 34% more, 1 hour 21% more, and 1 day about 1% more; 1 hour took 2.1 times the storage of 15 minutes.
  - FreeInference's hit rate by the gap before a request: 97.2% after a tool ran, 84% after the user was idle, and 19% after more than an hour.
  - In Copilot, compaction happened in 7.8% of sessions, which held 44.2% of tokens, and the next call lost a median 66.1% of its hit rate.
- **Limits:** the hit rates are under the providers' cache retention of 5 minutes to 1 hour, so they understate the reuse a session offers.
- **Grade:** published (as above), plus our computation from Copilot's public data (GitHub Copilot Coding Agent Traces, Azure Public Dataset).

### Our per-turn measurements stop at 34,708 prompt tokens, below the published agent medians

- **Device:** the Strix Halo's GPU, against published traces.
- **Evidence:**
  - The longest turn measured with its full conditions recorded is 34,708 tokens (section 3), and the cache-off runs reach 17,606.
  - The published median coding-agent calls, 68K (Copilot) and 122.1K (FreeInference), are 2.0 and 3.5 times longer (derived).
  - The earlier prototype's engine held 32,768 tokens across 4 slots, less than one median agent call.
- **Limits:** a run at 32K, 64K, and 128K tokens, on both models with the cache on and off, is in progress; its preliminary 32K numbers are in section 3.
- **Grade:** derived.

### Published chat is sparse and short, follows the working day, and comes mostly from a few users

- **Device:** cloud services and organizations' own chat services.
- **Evidence:**
  - BurstGPT's ChatGPT conversation service averaged 0.016 requests a second over 231 days, at a provider with over 3,000 users across its conversation and API services. We computed this from BurstGPT's v2.0 release; the paper's 0.019 matches only the release's first, 61-day file.
  - In the release's one file with conversation IDs (110 days, 55,920 conversations), 75.4% of conversations had four requests or fewer, 131 s apart at the median.
  - In the conversation logs, the median prompt was 448 tokens (ChatGPT) and 654 (GPT-4), and the median answer 168 and 319. In the API logs, the median prompt was 229 and 568 tokens, and the median answer 12 and 44.
  - Chat requests ran at 4.1 an hour at 06:00 and 203.1 an hour at 16:00 (our computation, BurstGPT).
  - Copilot's coding-agent activity peaked in the daytime at 4–5 times its overnight baseline (US regions). In one week of Azure's traces (May 2024), conversation peaked at 1.7 times its average and 3.3 times its low, and coding at 2.8 and 34.6 times (DynamoLLM).
  - The busiest 20% of users consumed 69.4% of tokens in one hospital's employee chatbot (InternalGPT), and 61.9% in a health system's (Scout).
  - Adoption: at InternalGPT, 13.6% of about 15,800 employees asked for access, and 52.8% of those used it. GWDG's Chat AI had 400–500 daily active users on workdays, of 9,000 registered by June 2024.
- **Limits:** no public trace comes from a self-hosted team of tens to hundreds of people, and none reports how many requests one person has in flight.
- **Grade:** published (BurstGPT, DynamoLLM, InternalGPT, Scout, and Chat AI, arXiv 2407.00110v2), plus our computation from BurstGPT's public data.

## 8. What does Lemonnetes add, or cost, compared with running Lemonade alone?

### A key per person and an engine per label are what Lemonnetes adds, and they're properties of the design, not measurements

- **Device:** any.
- **What Lemonade alone offers:** one server, reached with no key or with one key that every client shares, and one engine per model that every client shares, with one prompt cache.
- **What Lemonnetes adds:** a key per person, bound to one label; routing by the key's exact label to an engine for that label; refusal of the cache and slot controls a client could send; and revocation of a key's new requests.
- **How they're checked:** by tests, not measurements. Control's routing and revocation run under randomized concurrency tests in the repository's test suite. In the earlier prototype, a conversation with a forged routing header reached only the engine trusted for its label, 20 of 20.
- **Why they're needed, and what they cost, are measured:** the prompt leak between people on a shared engine, a weight copy per label, and a share of the GPU per label (section 3); and Kubernetes' own memory (next finding).
- **Grade:** design.

### The prototype's gateway held 24 MiB of memory at idle, beside 1.4 GiB for Kubernetes itself

- **Device:** Strix Halo hosts; memory and CPU only.
- **Evidence:**
  - The prototype's gateway, with control in its process, held 24 MiB resident at idle. In another run, serving two engines, it idled at 15.5m of CPU and 24.1 MiB over 60 s.
  - The K3s server process held 860 MiB, at 8% of one core averaged since it started. With containerd and its per-pod shims, K3s held 1.4 GiB in total, as the source rounds it.
  - For scale, an idle Lemonade server (v2026.48.3, CPU only, no model loaded) held 26 MiB resident and used 0.05% of the CPU.
  - Monitoring, in a later prototype run on two hosts (2026-11-20, one idle sample of working-set memory): kube-prometheus-stack 93.4.1 with the Perses dashboard chart 0.24.0 held 253 MiB across both hosts, Prometheus 92 MiB of it, and restricted Pod Security admitted every pod.
- **Conditions:** K3s v1.37.2+k3s1 with the prototype installed and its engine idle, 2026-11-19; resident memory per process from `ps`; one sample each. The idle Lemonade sample came from a second Strix Halo.
- **Limits:**
  - One sample each, at idle; resident memory, not proportional set size.
  - The prototype's gateway, not the first release's.
  - Coder's footprint, which the first release adds for hosted agents, isn't measured.
- **Grade:** prototype.

### On a Strix Halo's GPU, the gateway added 0.7 ms at the median to a streamed request's first event, TLS handshake included

- **Device:** the Strix Halo's GPU.
- **Evidence:** 10 pairs of streamed `/v1/messages` requests from the host, each pair sending one request straight to Lemonade's pod and one through the gateway, after one pair to warm up:
  - **Time to `message_start`,** which Lemonade sends when it has read the prompt: 1.664 s straight to Lemonade at the median, and the gateway added 0.7 ms at the median (p10 −6.9 ms, p90 +6.5 ms).
  - **Time to `message_stop`,** the end of the answer: the gateway added 0.5 ms at the median (p10 −8.3 ms, p90 +7.4 ms).
  - **Lemonade's own TTFT,** from its log, differed by −2.5 ms at the median between the two paths, so the engine's work was the same on both.
  - **In Claude Code's task runs,** from the gateway's `request_opened` event to the engine's slot launch took 32.4 ms at the median (p90 36.4 ms, n = 133). That span also covers Lemonade's routing and its reading of a prompt of about 12,000 tokens into tokens, so it bounds the gateway's share from above.
- **Conditions:**
  - 2026-12-01, one session; the common conditions above.
  - Lemonade 2026.48.3 on Vulkan, with its llama-server b12233 and `radv_clear_lds=true`, serving Qwen3.6-35B-A3B at UD-Q4_K_XL with one slot and a context of 32,768 tokens, as the agents playbook installs it.
  - The gateway as the chart ran it that day, one replica, on the same host.
  - Each request was a new `curl` process with a new connection and a new prompt of about 2,000 tokens, and `max_tokens` 64. Straight to Lemonade: plain HTTP to the pod's port 13305, with Lemonade's API key. Through the gateway: HTTPS to its Service, with a person's key, so the gateway's time includes the TLS handshake and the key check.
  - The paths alternated which went first, pair by pair.
- **Limits:**
  - One session and 10 pairs, one request at a time; the spread between pairs, about ±7 ms, is ten times the median difference, so the gateway's cost is below what this run resolves.
  - No concurrent streams and no load on the gateway.
  - The gateway's log records each request's events but no time to first token, so the task runs' 32.4 ms isn't split between the gateway and Lemonade.
- **Grade:** one session.

### On the CPU, a standard proxy carrying Lemonnetes's checks added 3.1 to 3.5 ms to the first token

- **Device:** a Strix Halo's CPU.
- **Evidence:**
  - In the earlier prototype, Envoy 1.40.2 and agentgateway 1.7.0 each ran a 740-line Rust plugin carrying Lemonnetes's label routing, field checks, a two-band scheduler, and revocation.
  - Against calling the engine directly, Envoy added 3.1 ms to the first token at the median and 4.4 ms at the 95th percentile, 1.2 ms of it the plugin's two hooks over TLS. agentgateway added 3.5 ms at the median.
- **Conditions:** 2026-11-20; two llama.cpp server containers (build 12464, `--parallel 2 --kv-unified --cache-ram 0`, 4 threads each) serving Qwen2.5-0.5B-Instruct Q4_K_M; 60 fresh connections per path, with the paths interleaved.
- **Limits:**
  - These are proxies with a plugin, not Lemonnetes's own gateway.
  - CPU only, with a 0.5B model.
- **Grade:** prototype.

## 9. What does serving from several hosts take?

These come from one several-hosts install, on 2026-12-02: a K3s v1.37.2+k3s1 server and three agents, the W7900, 860M, and 890M hosts, joined over 1 GbE, with Lemonade v2026.49.0, zot v2.1.23 on the server, and Qwen3-4B-Instruct-2507 Q4_K_M. The server ran zot, the gateway, and the download Job, and its own GPU served nothing.

### Over 1 GbE, a 2.5 GB model reached three hosts in 66 s at once from the registry, and a host in 24 s from another host

- **Device:** the three hosts' container runtimes and the server's registry; no GPU involved.
- **Evidence:**
  - The model's image, 2,497,301,447 bytes, pulled to the three hosts at once from zot in 66.1, 66.2, and 66.3 s, by the kubelet's count, about 113 MB/s in all (derived).
  - After its copy was removed, one host pulled the same image again in 23.8 s, about 105 MB/s (derived). zot logged no request from that host, so the image came from another host, through K3s's embedded registry.
  - The Vulkan build's image, 104 MB, pulled in 3.8 s.
  - The download Job on the server downloaded, checked, packed, and pushed the model and the Vulkan build in about 45 s.
- **Conditions:** each image layer one uncompressed file; every host's `registries.yaml` naming the registry under `mirrors`, so the embedded registry is tried first.
- **Limits:**
  - One run each, on one LAN.
  - The concurrent pulls shared the server's one link, so each took about three times a single pull.
- **Grade:** one session.

### A ROCm build for gfx1100 is a 13.1 GB image, 11 GB of it ROCm's runtime, and took 125 s to install, 115 s to push, and 129 s to pull

- **Device:** the W7900 host's Radeon Pro W7900 (gfx1100).
- **Evidence:**
  - With the W7900, `lemonade backends install llamacpp:rocm` downloaded 3.0 GB in 125 s, and wrote llama.cpp b12644 (1.7 GB) and TheRock's ROCm 10.2.0 for gfx1100 (11 GB).
  - The build Job packed both as a 13,130,578,893-byte image in 2 layers and pushed it to zot in 115 s. Its first push failed after exactly 60 s, at zot's default timeout, before the chart gave zot an hour.
  - The host's Lemonade pod pulled the image from zot in 129.4 s, about 101 MB/s (derived).
  - On a host with no GPU in the pod, Lemonade refused the same install: "Cannot install llamacpp:rocm on this system: Unsupported GPU". The CPU and Vulkan builds installed there.
- **Conditions:** the build Job held one GPU of the W7900 host, with the host's Lemonade stopped.
- **Limits:**
  - One family; another family's runtime may differ in size.
  - One run each.
- **Grade:** one session.

### On a host with a W7900 and a 780M, the device plugin gave a pod the 780M once in five times

- **Device:** the W7900 host, whose device plugin offers both GPUs as `amd.com/gpu`.
- **Evidence:**
  - Five pods requesting one GPU got the W7900, the W7900, the W7900, the 780M, and the W7900, by Lemonade's system info in each pod.
  - The pod that got the 780M mounted a ROCm build whose runtime is for gfx1100; the chart now stops such a pod before Lemonade starts, naming the family it got. With the host's family set to gfx1103 in values, a pod that got the W7900 stopped the same way.
- **Limits:** five assignments, in one session.
- **Grade:** one session.

### Twelve sessions on three hosts each stayed on their own host, with 97% of each later prompt read from the cache

- **Device:** the W7900 host's W7900 on ROCm, and the 860M and 890M hosts' GPUs on Vulkan, an engine each for keys with no tags.
- **Evidence:**
  - Three sessions sent a first request at once, and each landed on a different host. Each session's next request went to its own host, which had cached all but 1 of its prompt's 429 or 430 tokens: prefill took 13, 39, and 33 ms, against 243, 1,367, and 811 ms the first time, on the W7900, 860M, and 890M.
  - Twelve sessions sent requests at once, for three rounds of a growing conversation. The first round put 4 on each host, filling each engine's 4 slots. All 12 stayed on their first host for all three rounds, and in rounds 2 and 3, 97.2% to 97.6% of each prompt was cached (median 97.6%, n = 24); the rest was the new turn. A round took 9.1 s, then 3.7 and 3.6 s.
  - Decode at 128 tokens, one request each: 137.9 tok/s on the W7900 with ROCm, 28.5 on the 860M and 33.6 on the 890M with Vulkan.
- **Conditions:** a prompt of about 430 tokens; 64 tokens an answer in the twelve-session run; temperature 0; the gateway sends a session elsewhere only when its engine admits no more, 4 running and 32 waiting.
- **Limits:**
  - No load reached the point where a session moves.
  - One run; the three GPUs differ, so their numbers aren't a comparison of hosts in general.
- **Grade:** one session.

## What we haven't measured

- **Other devices:**
  - Discrete GPUs, such as the Radeon Pro W7900: one prototype install, with no speed, memory, or sharing measurement.
  - NPUs: one functional test, with no speed measurement, and no test that an NPU engine per label keeps labels apart.
  - CPU-only hosts: the end-to-end tests run on the CPU, and one trial ran on a shared host's CPU, but nothing is benchmarked.
  - Windows hosts, where Rancher Desktop's K3s gives pods no GPU.
- **The gateway's capacity:** concurrent streams and TLS handshakes, and its added latency under load.
- **Agent workspaces on a Strix Halo:** a workspace's memory, CPU use, and start time, and Coder's own footprint beside the engines.
- **Real agents beside an engine:** every agent load here is synthetic.
- **How many people one host serves:** no public trace gives a team's arrivals or how many requests one person has in flight, and we measured one request at a time per engine. Nor chat's time between tokens while agents re-read their prompts. Public traces with prefix hashes, such as FreeInference's, would allow a replay.
- **Models larger than Qwen3-30B-A3B,** except Qwen3.6-35B-A3B and gpt-oss-120b in the Claude Code tasks, and a GTT cap raised above 62.5 GiB.
- **The cost of an engine per label** against one engine serving several labels' conversations together.
- **The cache-off cost at 64K and 128K tokens:** the run is in progress.
- **A workstation owner's real applications,** such as a browser, a video call, and a build, and their use of the GPU beside the engines; and the host's wall power, noise, and heat.
- **The settings Kubernetes would produce from pod requests,** instead of CPU weights written by hand.
- **Variation between days.**
- **Partial-prompt probes** of the prompt cache's timing.

# What we measured, and how far to trust it

This page lists the findings that lemon8s's design rests on, grouped by the question each one answers. They come from our measurements, from an earlier private prototype of lemon8s, and from published studies of chat and agent workloads. Each finding gives its best evidence, the device and conditions that evidence was measured under, its limits, and a grade for how far to trust it.

lemon8s targets Strix Halo hosts, hosts with discrete GPUs, hosts with NPUs, and CPU-only hosts. Most of our measurements come from one Strix Halo, so each finding names the device it was measured on, and [What we haven't measured](#what-we-havent-measured) lists the devices with few or no numbers.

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
8. [What does lemon8s add, or cost, compared with running Lemonade alone?](#8-what-does-lemon8s-add-or-cost-compared-with-running-lemonade-alone)

Then [What we haven't measured](#what-we-havent-measured).

## How to read this page

**Grades**, from strongest to weakest:

- **Replicated:** randomized blocks of fresh engine starts, with 95% intervals.
- **One session:** one lab session, one engine start per condition, and the conditions in a fixed order, with no measured run-to-run noise. Differences of a few percent between such numbers aren't resolved, and the same condition's time to first token differed by 7–10% between two sessions on the same day.
- **Prototype:** an earlier private prototype of lemon8s, 2026-11-18 to 2026-11-20, mostly from single runs.
- **Published:** someone else's numbers, under their conditions, named by source.
- **Derived:** our arithmetic from measured numbers or a model's configuration, not a measurement.
- **Design:** a property of how lemon8s is built, checked by tests, not measured.

**Devices.** Each finding names one of these, or the published study's hardware:

- **The Strix Halo's GPU:** a Ryzen AI Max+ 395 with a Radeon 8060S integrated GPU (gfx1151) and 128 GB of unified memory, 125 GiB of it visible to Linux. Most findings come from it.
- **The Strix Halo's CPU:** the same chip's 16 cores and 32 threads, with no GPU in use.
- **The Strix Halo's NPU:** the same chip's XDNA 2 NPU, in one functional test.
- **The W7900 host:** a Ryzen 7 8700G with 60 GB of memory and a Radeon Pro W7900 (gfx1100, 48 GB of VRAM), in one prototype install.

**Common conditions.** Unless a finding says otherwise:

- Ubuntu 24.04.5 with kernel 7.0.0-43-generic, Mesa RADV 25.2.8, and K3s v1.37.2+k3s1;
- llama.cpp on Vulkan, at b12109 (the build Lemonade v2026.47.1 pins) or b12233 (the build Lemonade v2026.48.3 pins);
- Qwen3-4B-Instruct-2507 or Qwen3-30B-A3B-Instruct-2507, both quantized to Q4_K_M (GGUF files of 2,382 MiB and 17,697 MiB);
- runs on 2026-11-30, or on 2026-12-01 where marked.

**Statistics.** A number is a median, with its 10th to 90th percentile range or its min–max range in parentheses where given, and with n, the number of requests, runs, or blocks it summarizes. A range in square brackets after a ratio is a 95% interval. "(derived)" marks our arithmetic, with its inputs named.

**Words.** As in [design.md](design.md): a **host** is a computer running lemon8s, a **label** is the set of data tags a conversation carries, and an **engine** is one model loaded for one label, running as its own process. A **workstation** is a host that someone also uses day to day, and that person is its **owner**; a **server** is a host nobody uses day to day. Also:

- **GTT** (graphics translation table) memory is system memory that an integrated GPU maps for its own use.
- **Prefill** is the engine reading the prompt, and **decode** is the engine writing the answer, one token at a time.
- **TTFT**, the time to first token, is here the engine's own prompt-processing time unless a finding says otherwise.
- The **KV cache** is the attention state an engine keeps for every token it has read.
- A **slot** is one of an engine's parallel request lanes, each with its own KV cache.

## 1. Can one host serve a team's models?

### On a Strix Halo, the GPU's memory is system memory, capped at 62.5 GiB, and Lemonade's default context fills it

- **Device:** the Strix Halo's GPU.
- **Mechanism:** the GPU has no memory of its own beyond a 512 MiB carve-out. It works in GTT memory, capped by default at 62.5 GiB (64,000 MiB) of the 125 GiB that Linux sees. Lemonade's default context setting, `ctx_size: -1`, sizes each engine's context to whatever GTT is free.
- **Evidence:** at the default setting, Qwen3-4B got a 262,144-token context and took 40,155 MiB of GTT. A second engine on the same model, in a second pod, got the 136,154 tokens that remained and took 22,197 MiB, which brought the GTT in use to 62,390 MiB, at the cap.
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
  - Between starts, decode varied by a coefficient of variation of 0.05–0.54% in every row. At 16K tokens, the first token varied 1.22–2.56%, because the chip's sustained power limit lowered socket power from 100 W to 85–89 W partway through some runs, even with no other load.
  - Vulkan and ROCm here are different llama.cpp builds as well as different back ends.
- **Grade:** replicated.

### Loading a model through Lemonade took 1,573 to 6,589 ms on a Strix Halo, and unloading took 2,103 to 2,203 ms

- **Device:** the Strix Halo's GPU, and one load on the W7900 host.
- **Evidence:**
  - Through Lemonade v2026.47.1 at its default context, with the model file already in the page cache, Qwen3-0.6B (0.36 GB) loaded in 1,573 ms and Qwen3-4B (2.33 GB) in 6,589 ms (n = 10 each). The 4B's load includes allocating the KV cache for its 262,144-token context.
  - At a fixed 8,192-token context, Qwen3-4B loaded in 2.841 s and 3.443 s (two model names, n = 5 each).
  - Unloading took 2,103 ms (0.6B) and 2,203 ms (4B).
  - A fresh llama-server start, from launch to ready, took 4.3 s for Qwen3-4B on Vulkan and ROCm, and for Qwen3-30B-A3B on ROCm, and 6.4 s for Qwen3-30B-A3B on Vulkan (medians over the fresh starts in the table above).
  - On the W7900 host, in the earlier prototype, an engine serving Qwen3-30B-A3B Q4_0 (17.4 GB) became ready 36.1 s after the chart was deployed, and answered its first request 0.3 s later (one run, during an offline install).
- **Conditions:** on the Strix Halo, llama.cpp b12109, with the 8,192-token loads in a pod that couldn't keep Mesa's shader cache, so shaders compiled on every load. On the W7900, 2026-11-19, Lemonade 2026.47.1 at the prototype's defaults (a 32,768-token context shared by 4 slots); the back end wasn't recorded.
- **Limits:**
  - No model larger than 2.33 GB was loaded through Lemonade on the Strix Halo.
  - Loads after dropping the page cache took 1,666 and 6,922 ms, but the cache wasn't confirmed empty.
  - The W7900 figure is one run, with no speed or memory measured.
- **Grade:** one session for the Strix Halo's loads and unloads; replicated for the start times; prototype for the W7900.

### Two engine flags changed speed; the others measured didn't help

- **Device:** the Strix Halo's GPU.
- **Evidence**, with idle decode and prefill against the same build's defaults:
  - Turning flash attention off cut idle decode 30% on Qwen3-4B (48.9 against 70.1 tok/s) and 19% on Qwen3-30B-A3B (64.5 against 79.4 tok/s).
  - `-b 2048 -ub 2048` raised Qwen3-30B-A3B's prefill 25%, from 1,361 to 1,708 tok/s, and cut its time to first token from 1.47 to 1.17 s, with decode unchanged (79.9 tok/s).
  - The thread, priority, poll, and CPU-mask flags moved idle decode by −1.4% to +1.4%.
  - Speculative decoding with a Qwen3-0.6B Q8_0 draft model, which got 36.3–40.0% of its drafted tokens accepted, made idle decode 30% slower on Qwen3-4B and 47% slower on Qwen3-30B-A3B. It also changed greedy outputs, which matched the run without a draft on 0–4 of 10 prompts.
- **Conditions:** llama-server b12233, `-ngl 99 -c 8192 -np 1`, a 1,995-token prompt, 256 output tokens, greedy sampling, no prompt cache; one engine start per setting, n = 10 requests each.
- **Limits:**
  - One engine start per setting, in one session.
  - One draft model, at its default draft length, and no other speculative modes.
  - Flash attention's default on this build ran at the same speed as `-fa on`.
- **Grade:** one session.

## 2. What happens when agents and people share one host?

### Busy agents slow the engine even when they move no memory, and more when they do

- **Device:** the Strix Halo's GPU for the engine, and its CPU for the agents.
- **Mechanism:** the engine decodes on the GPU, but it shares its CPU threads, the memory bus, and the chip's power budget with every other process on the host. On a Strix Halo, the GPU also shares the CPU's memory.
- **Evidence:** beside 48 busy agents, the engine's decode fell to these fractions of its rate alone:
  - agents busy in their caches, using 31.6 CPU cores and 0.4 GB/s of memory traffic: 0.740 [0.706, 0.776], with the time to first token 2.28 times as long [2.08, 2.51];
  - agents streaming memory at 113.6 GB/s: 0.506 [0.498, 0.515], with a first token 1.38 times as long [1.27, 1.51];
  - agents repeatedly allocating and filling 64 MiB, at 88.9 GB/s: 0.667 [0.654, 0.679], with a first token 2.01 times as long [1.92, 2.11].
- **Conditions:**
  - 2026-12-01; llama-server b12109 with Qwen3-4B, `-ngl 99 -c 8192 -np 1`, a 1,995-token prompt, 256 output tokens, greedy sampling, and no prompt cache.
  - The engine alone decoded at 69.7 tok/s, with a first token in 0.983 s.
  - The 48 synthetic agents each ran in a microVM with 1 vCPU and 1 GiB, in a second pod.
  - Both pods ran with no CPU requests (Kubernetes' BestEffort class), which gave the engine the lowest CPU weight, 1.
  - 5 randomized blocks of fresh engine starts, 10 requests each. Each fraction is the geometric mean of the per-block ratios, with a 95% interval; with a Holm correction across the 14 effects the run set out to test, every p-value was 0.00097 or lower.
- **Limits:**
  - These are stress loads: 48 fully busy vCPUs. Published agent sandboxes use less, with half of tasks under 10.5% and 38% of a core (Ambar, section 5).
  - An engine pod with CPU requests gets a different weight; that setup isn't tested yet.
  - The chip's sustained power limit took effect from the second block on, so the loaded conditions ran at 86–96 W. The conditions within a block share a power state, so the ratios compare like with like.
  - In an earlier session through Lemonade v2026.47.1, the allocate-and-fill load gave 44.0 tok/s (n = 66) against 67.2 tok/s with no agents (n = 10, 7 hours earlier). No busy request overlapped the idle ones' range.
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
  - the same, plus a memory-bandwidth cap of 18.25 GB/s on the agents: decode 1.276 times as fast [1.252, 1.301], 59.3 tok/s, which is 85.1% of the engine alone (derived), with the first token in 0.561 of the time [0.540, 0.583]; the agents completed 69 loops a second;
  - the bandwidth cap alone: decode 1.096 times as fast [1.077, 1.116], 50.8 tok/s; the agents completed 128 loops a second.
- **Conditions:** as the finding above; every Holm-corrected p-value was 0.00081 or lower.
- **Limits:**
  - The weight and the CPU cap were always applied together, so their separate shares aren't known.
  - Both were written by hand into the pods' cgroups, not set through a pod spec.
  - The CPU cap also cuts the agents' power draw, so not all of the gain comes from the weight.
- **Grade:** replicated.

### On a Strix Halo, power is a third shared resource: busy CPU cores lower the GPU's clock, and capping their frequency gave the fastest decode measured under load

- **Device:** the Strix Halo's GPU for the engine, and its CPU for the agents.
- **Mechanism:** the chip's power manager holds the whole package at its power limit by moving power between the CPU and the GPU.
- **Evidence:**
  - With the engine on one of the CPU's two 8-core chiplets and the busy agents on the other, behind an 18.25 GB/s bandwidth cap, the socket drew 100.0 W and the agents' cores 25.3 W.
  - The GPU's clock limit fell to 2,317 MHz, from 2,900 MHz with the engine alone. Decode was 62.9 tok/s and the first token took 1.18 s.
  - Capping the agents' cores at 3,000 MHz cut their power to 16.5 W and raised the GPU's clock limit to 2,858 MHz. Decode rose to 64.9 tok/s, 92.6% of the engine alone at 70.1 tok/s, and the first token took 1.05 s.
  - The agents' work didn't change: 132 loops a second, against 130.
- **Conditions:** llama-server b12233 with Qwen3-4B and the request settings above; n = 10 per condition; GPU clocks and power read from the GPU driver's metrics every 0.25 s.
- **Limits:**
  - One session.
  - The agents' loop was already held back by its bandwidth cap, so a lower clock didn't slow it. CPU-bound agent work, such as builds and tests, wasn't tested under the frequency cap.
  - In another session, the `performance` power profile instead of the frequency cap gave 65.8 tok/s and a first token in 0.97 s, with no power logged. The two weren't combined.
  - Kubernetes has no control for CPU frequency (section 4).
- **Grade:** one session.

## 3. What does keeping labels apart cost?

On main, each label gets its own engines, and the prompt cache is shared only within a label. The first two findings show why labels need separate engines, and what the alternative, turning the cache off, would cost within a label.

### A shared engine tells one person whether another person sent a given prompt

- **Device:** the Strix Halo's GPU, on Vulkan and ROCm.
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
  - No answer carried another request's content: 0 of 192.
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
  - Handing the mapped model file to the GPU driver as a host pointer failed with `EPERM` for every file-backed or shareable mapping, and none of the file's 398 tensors met llama.cpp's 4 KiB alignment.
  - Passing a GPU buffer between processes as a dma-buf did share one 3,072 MiB buffer: the second process added 0.02 MiB of GTT and read the buffer at 234.5 GB/s, against 232.4 GB/s for its own buffer (n = 5). But llama.cpp has no way to load weights from a dma-buf.
- **Conditions:** llama.cpp b12109 and Lemonade v2026.47.1; libdrm 2.4.125; one measurement per load.
- **Limits:** the dma-buf test used a synthetic buffer and a read kernel, not llama.cpp.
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

### On a Strix Halo, the GPU leaks its on-chip scratch memory between processes unless every writing process clears it, and clearing it showed no measurable decode cost

- **Device:** the Strix Halo's GPU, on Vulkan.
- **Mechanism:** a GPU program has a small on-chip scratch memory for each workgroup, the local data share (LDS). Under Mesa's defaults it isn't cleared when a program ends, so the next process's program can read what the last one left. This is the LeftoverLocals pattern (CVE-2023-4969).
- **Evidence:**
  - A listening process read a writing process's data in 225 of 446 tries (a median of 384 KiB per try).
  - With Mesa's `radv_clear_lds=true` set in the writer, it read none in 430 tries; set only in the listener, it still read data in 203 of 436 tries.
  - In llama-server b12233, decode with the setting, divided by decode without it within the same block, was 0.9964–1.0045 on Qwen3-4B idle, 0.9945–1.0010 on Qwen3-4B beside the 48 busy agents of section 2, 0.9989–1.0018 on Qwen3-30B-A3B idle, and 1.0024–1.0233 on Qwen3-30B-A3B beside the agents.
- **Conditions:** Mesa RADV 25.2.8; a public proof of concept for CVE-2023-4969, 15 s per case. The cost runs: 2026-12-01, 3–4 randomized blocks of fresh starts per condition, `-ngl 99 -c 8192 -np 1`.
- **Limits:**
  - The setting protects only the processes that set it, so every GPU program on the host would need it, a workstation owner's applications included.
  - The first token came sooner with the setting in all 14 block pairs, but the setting also started first in every block, so start order can't be ruled out.
  - The kernel's own isolation mode, which clears the GPU between processes, isn't tested.
  - Other GPUs and back ends weren't tested.
- **Grade:** one session for the leak; one session with randomized blocks for the cost.

### Within a label, conversations that outnumber an engine's slots evict each other's cache unless the host-memory cache can hold them

- **Device:** a Strix Halo's GPU.
- **Mechanism:** each slot keeps one conversation's KV cache. llama-server can also keep evicted prompts in host memory, up to the size set by `--cache-ram`, in MiB.
- **Evidence:**
  - With one slot and no host-memory cache, two conversations taking turns at 34,519–34,708 tokens took 57.133 s per turn, against 0.751 s for one conversation alone. At 16,900–17,090 tokens, they took 17.422 s against 0.490 s.
  - With `--cache-ram 8192`, the 17K pair reused the cache (1.123 s per turn) and the 34.5K pair didn't (58.166 s per turn).
  - Two 17K conversations need 4,806 MiB of KV cache and two 34.5K conversations 9,762 MiB, so only the first pair fits in 8,192 MiB (derived from 144 KiB per token).
- **Conditions:** 2026-11-24; through Lemonade, with `--parallel 1 --ctx-size 36864`, Qwen3-4B, temperature 0, and 15–16 output tokens; the time is the client's, per request; medians of turns 2 to 6 (n = 10 for two conversations, 5 for one).
- **Limits:**
  - Which Strix Halo, and the exact Lemonade and llama.cpp versions, weren't recorded.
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
  - On Chutes, 99% of reuse came within 15 minutes.
  - Anthropic and OpenAI document their prompt caches as shared only within an organization or a workspace. An audit published at ICML 2025 found caches shared across users at seven API providers at the time.
- **Limits:** these are cloud services, not a team. That a cache shared within a label keeps most of this reuse is our inference, not a measurement.
- **Grade:** published: "KVCache Cache in the Wild" (Alibaba's traces, two weeks); "A Year in LLM Serving" (Chutes); the providers' documentation, read 2026-12-01; Gu et al., "Auditing Prompt Caching in Language Model APIs", ICML 2025.

## 4. What does Kubernetes see, and miss, of a host's GPU and NPU?

### On a Strix Halo, Kubernetes doesn't see the GPU's memory

- **Device:** the Strix Halo's GPU, on Vulkan and ROCm.
- **Mechanism:** a pod's memory limit and the kubelet's eviction signal both count memory charged to Linux cgroups, and GTT memory isn't charged to any cgroup.
- **Evidence:**
  - Loading Qwen3-4B at 262,144 tokens added 40,155 MiB of GTT and took 40,482 MiB from the host's available memory.
  - Meanwhile, the pod's `memory.current` rose 158 MiB, and the kubelet's `memory.available`, which its eviction threshold reads, fell 86 MiB.
  - On ROCm's default path, the pod's cgroup saw 651 of 3,781 MiB, and a 2 GiB memory limit didn't stop the engine loading.
- **Which number to read:** the driver's node-wide `mem_info_gtt_used` gives the true total. The engine's own `drm-total-gtt` read 584 MiB while the memory showed under `drm-resident-gtt` (40,157 MiB), and adding up `drm-resident-gtt` across processes counts a shared buffer twice.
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
  - The generic plugin's v0.2.0 image had 36 high-severity CVEs in a Trivy scan, so it can't be used as shipped.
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
  - On kernel 7.0.14, a ROCm engine on this path corrupted kernel memory and panicked the host. The kernel bug behind it is fixed in Linux 7.2, and not in 7.0's stable releases.
- **Conditions:** llama.cpp b12644 on TheRock 10.2.0, Qwen3-4B with `-ngl 99 -c 8192`, a 1,987-token prompt and 256 output tokens; privileged pods with `/dev/kfd`, the render node, and `/dev/udmabuf`; the kernel's `shmem_enabled` at `never`.
- **Limits:**
  - The bug needs 2 MiB pages behind the buffer. From the source and a probe, ROCm gets those only when `shmem_enabled` is `within_size` or `always`.
  - Lemonade 2026.48.3 ships ROCm b12223 on TheRock 10.1.0, which predates this path.
  - A pod without privileged mode wasn't tested.
- **Grade:** one session.

## 5. What does hosting an agent cost?

### Coder hosted Claude Code in a restricted container with no lemon8s code, and the shared prompt cache cut a repeated call's first token from 10.150 s to 0.041 s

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
  - Claude Code called Lemonade directly, since lemon8s's gateway didn't serve Anthropic's Messages API yet.
  - Each check ran once.
- **Limits:**
  - The workspace's own memory, CPU use, and start time weren't measured.
  - Nor were the gateway in the path, per-person keys, a model large enough for real tasks, a GPU, a long session, or a person typing in Coder's browser terminal.
  - On a shared host, the times are observations, not benchmarks.
- **Grade:** one session.

### Published agent sandboxes are small and mostly idle at the median, with a large tail

- **Device:** datacenter servers.
- **Evidence:**
  - Ambar measured a median of 396 MB per container for mini-SWE-agent and 635 MB for a DABStep agent, at the end of each task.
  - The median tool call touched 4–6% of that memory, and half of tasks used less than 10.5% and 38% of a CPU core.
  - In Ambar's busiest fleet hosts, sandboxes reserved 93% and 96% of the host's memory and used 68% and 57%.
  - AgentSysBench reports a median sandbox peak of "about 0.8 GB" (its wording), and one session that peaked at 28 GB "during compilation and unit tests".
- **Conditions:** Ambar: 100 SWE-bench Verified tasks and 100 DABStep tasks, with Qwen3-235B-A22B-Instruct on 8 A100 GPUs. AgentSysBench: controlled runs of 10 applications, measurement method not stated.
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

## 6. Does a workstation's owner notice?

### Under busy agents and an engine, 66.4% of the owner's frames ran more than 1 ms late, until the owner's session got a higher CPU weight

- **Device:** the Strix Halo's CPU for the owner's probe and the agents, and its GPU for the engine.
- **Mechanism:** the kubelet gives all pods together (`kubepods.slice`) a CPU weight of 1,250, against 100 for the owner's login session (`user.slice`). When the CPU is contended, pods outweigh the owner 12.5 to 1.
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
- **Conditions:**
  - FreeInference: a provider's trace of human-driven coding-agent sessions on a public inference service, 3.5 months, 13 agent harnesses.
  - TraceLab: 43 developers' own Claude Code and Codex logs, 4,265 sessions.
  - Copilot: the first week of June 2026, 13.5 million sessions, US regions only.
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
  - When FreeInference's requests were replayed through a simulated cache, keeping entries 15 minutes left 58.6% more new prefill than a cache that never evicts; 30 minutes left 34% more, and 1 hour 21% more.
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
  - The median prompt was 448 tokens (ChatGPT) and 654 (GPT-4), and the median answer 168 and 319.
  - Chat requests ran at 4.1 an hour at 06:00 and 203.1 an hour at 16:00 (our computation, BurstGPT).
  - The busiest 20% of users consumed 69.4% of tokens in one hospital's employee chatbot (InternalGPT), and 61.9% in a health system's (Scout).
- **Limits:** no public trace comes from a self-hosted team of tens to hundreds of people, and none reports how many requests one person has in flight.
- **Grade:** published (BurstGPT, InternalGPT, and Scout), plus our computation from BurstGPT's public data.

## 8. What does lemon8s add, or cost, compared with running Lemonade alone?

### A key per person and an engine per label are what lemon8s adds, and they're properties of the design, not measurements

- **Device:** any.
- **What Lemonade alone offers:** one server, reached with no key or with one key that every client shares, and one engine per model that every client shares, with one prompt cache.
- **What lemon8s adds:** a key per person, bound to one label; routing by the key's exact label to an engine for that label; refusal of the cache and slot controls a client could send; and revocation of a key's new requests.
- **How they're checked:** by tests, not measurements. Control's routing and revocation run under randomized concurrency tests in the repository's test suite. In the earlier prototype, a conversation with a forged routing header reached only the engine trusted for its label, 20 of 20.
- **Why they're needed, and what they cost, are measured:** the prompt leak between people on a shared engine, a weight copy per label, and a share of the GPU per label (section 3); and Kubernetes' own memory (next finding).
- **Grade:** design.

### The prototype's gateway held 24 MiB of memory at idle, beside 1.4 GiB for Kubernetes itself

- **Device:** Strix Halo hosts; memory and CPU only.
- **Evidence:**
  - The prototype's gateway, with control in its process, held 24 MiB resident at idle. In another run, serving two engines, it idled at 15.5m of CPU and 24.1 MiB over 60 s.
  - The K3s server process held 860 MiB, at 8% of one core averaged since it started. With containerd and its per-pod shims, K3s held 1.4 GiB in total, as the source rounds it.
  - For scale, an idle Lemonade server (v2026.48.3, CPU only, no model loaded) held 26 MiB resident and used 0.05% of the CPU.
- **Conditions:** K3s v1.37.2+k3s1 with the prototype installed and its engine idle, 2026-11-19; resident memory per process from `ps`; one sample each. The idle Lemonade sample came from a second Strix Halo.
- **Limits:**
  - One sample each, at idle; resident memory, not proportional set size.
  - The prototype's gateway, not the first release's.
  - Coder's footprint, which the first release adds for hosted agents, isn't measured.
- **Grade:** prototype.

### On the GPU path, the gateway's added latency isn't measured yet; on the CPU, a standard proxy carrying lemon8s's checks added 3.1 to 3.5 ms to the first token

- **Device:** a Strix Halo's CPU.
- **Evidence:**
  - In the earlier prototype, Envoy 1.40.2 and agentgateway 1.7.0 each ran a 740-line Rust plugin carrying lemon8s's label routing, field checks, a two-band scheduler, and revocation.
  - Against calling the engine directly, Envoy added 3.1 ms to the first token at the median and 4.4 ms at the 95th percentile, 1.2 ms of it the plugin's two hooks over TLS. agentgateway added 3.5 ms at the median.
- **Conditions:** 2026-11-20; two llama.cpp server containers (build 12464, `--parallel 2 --kv-unified --cache-ram 0`, 4 threads each) serving Qwen2.5-0.5B-Instruct Q4_K_M; 60 fresh connections per path, with the paths interleaved.
- **Limits:**
  - These are proxies with a plugin, not lemon8s's own gateway.
  - CPU only, with a 0.5B model.
  - The gateway's added latency on a GPU engine, with the first release's gateway and real models, isn't measured yet.
- **Grade:** prototype.

## What we haven't measured

- **Other devices:**
  - Discrete GPUs, such as the Radeon Pro W7900: one prototype install, with no speed, memory, or sharing measurement.
  - NPUs: one functional test, with no speed measurement, and no test that an NPU engine per label keeps labels apart.
  - CPU-only hosts: the end-to-end tests run on the CPU, and one trial ran on a shared host's CPU, but nothing is benchmarked.
  - Windows hosts, where Rancher Desktop's K3s gives pods no GPU.
- **The gateway's added latency on the GPU path.**
- **Agent workspaces on a Strix Halo:** a workspace's memory, CPU use, and start time, and Coder's own footprint beside the engines.
- **Real agents beside an engine:** every agent load here is synthetic.
- **How many people one host serves:** no public trace gives a team's arrivals or how many requests one person has in flight, and we measured one request at a time per engine.
- **Models larger than Qwen3-30B-A3B,** and a GTT cap raised above 62.5 GiB.
- **The cost of an engine per label** against one engine serving several labels' conversations together.
- **The cache-off cost at 64K and 128K tokens:** the run is in progress.
- **A workstation owner's real applications,** and their use of the GPU beside the engines.
- **The settings Kubernetes would produce from pod requests,** instead of CPU weights written by hand.
- **Variation between days.**
- **Partial-prompt probes** of the prompt cache's timing.

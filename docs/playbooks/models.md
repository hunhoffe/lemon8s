# Serve models

Lemonade runs offline in Lemonnetes, so it serves only the models you declare, each pinned file by file. This playbook declares them, lists the Lemonade features that work, and sizes the engines that serve them. [Run Lemonade on Kubernetes](lemonade-on-kubernetes.md) covers the rest.

## Declare models

Lemonade runs with its `offline` setting on, and a NetworkPolicy lets its pod reach nothing, so it serves only the models you declare. List them in a values file, each model, other than `vllm` and `flm` ones, with the SHA-256 of every file it loads, or by a name from the chart's [catalog](../../deploy/chart/lemonnetes/catalog.yaml), which pins about a dozen, such as `models: [Qwen3-4B-Instruct-2507, Llama-3.2-3B-Instruct]`. A full entry under a catalog name takes the catalog's place. A download Job, the only pod that reaches the internet, takes turns with Lemonade, through Helm's hooks:

1. Before an upgrade or rollback, a Job stops Lemonade and waits for its pod to go. A first install creates Lemonade stopped instead.
2. The download Job takes Lemonade's devices and volume, runs Lemonade itself to download the models the volume doesn't have yet, with the engine builds their recipes need, and checks that each pinned model's files are exactly the ones pinned, and that each matches its pin.
3. Helm applies the release, and a last Job starts Lemonade, whose pod checks the pins again before Lemonade serves each model under its name.

```yaml
models:
  - name: Qwen3-0.6B
    recipe: llamacpp
    checkpoints:
      main:
        checkpoint: unsloth/Qwen3-0.6B-GGUF:Q4_0
        files:
          Qwen3-0.6B-Q4_0.gguf: "33bcc57074ec7b6eada5a90651ee546ec0c2b271002c22baf9f1b2dd1e8f75cb"
```

```bash
helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values -f models.yaml --timeout 30m
```

- **Time:** Helm waits for the download, up to its `--timeout`, 5 minutes by default, so give a large model a longer one. `l8s logs download -f` shows its progress.
- **Adding a model:** `l8s models list` shows the catalog's models, and which the install declares and serves, and `l8s models add Llama-3.2-3B-Instruct` declares one and upgrades, with a 30-minute timeout. For a model of your own, add it to `models` and upgrade, as above. Models already on the volume aren't downloaded again.
- **Every upgrade or rollback stops Lemonade** while the download Job runs, even one that changes no model, and ends what Lemonade is serving; its engines start again with it.
- **Fields:** `recipe`, `checkpoints`, `labels`, `recipeOptions`, and `source` mean what they mean in Lemonade's [custom models](https://github.com/lemonade-sdk/lemonade/blob/main/docs/guide/configuration/custom-models.md). `recipe` is one of the recipes Lemonade serves on Linux without a container of its own: for chat, `llamacpp`, `llamacpp-hrx`, `vllm`, or `flm`; for embeddings and reranking, `llamacpp`, with Lemonade's `embeddings` or `reranking` label; for speech to text, `whispercpp`; for text to speech, `kokoro`; and for images, `sd-cpp`. A vision model adds an `mmproj` role beside `main`. On the CPU only, set `whispercpp_backend: cpu` or `sd-cpp_backend: cpu` in a `whispercpp` or `sd-cpp` model's `recipeOptions`: otherwise Lemonade picks their Vulkan build.
- **Every model is pinned but `vllm` and `flm` ones:** Lemonade lists a vLLM model's files as one snapshot directory, and FastFlowLM keeps its own downloads, so a `vllm` or `flm` model has no `files`. Approving one approves a name, not fixed files: whenever Lemonade downloads it again, as onto a new volume, it fetches whatever the repository holds then. An `flm` model runs on the NPU, so give the pod the NPU through `devices`, as [Change a setting](lemonade-on-kubernetes.md#change-a-setting) shows for another device; CI doesn't test `flm`. An engine's slots and cache settings, under the gateway's engines, apply to `llamacpp` and `llamacpp-hrx` engines only.
- **Engine builds:** the Job installs each recipe's build with Lemonade's own `lemonade backends install`, for the backend Lemonade picks with the Job's devices, which are Lemonade's: the llama.cpp build `backend` names, or with `auto`, a build already on the volume, otherwise Vulkan's. With the GPU or NPU in the Job's pod, ROCm's runtime for the GPU's architecture, vLLM's build, and FastFlowLM's resolve as they do for Lemonade. Lemonade runs each build as it is; a newer chart's image pins newer builds, and its Job installs them.
- **Pins:** each file is named by its path in the repository. Pin every file a role loads, including each shard of a split GGUF: the Job refuses a role whose files differ from the list. For a `kokoro` model, pin its `index.json` and the two files the index names as `model` and `voices`.
  - A file's pin is the SHA-256 Hugging Face lists as its `lfs.oid`, as in `curl -s "https://huggingface.co/api/models/unsloth/Qwen3-0.6B-GGUF/tree/main?recursive=true"`.
  - A file with no `lfs` entry isn't in LFS, so pin it with `sha256sum` on a downloaded copy.
  - Quote each pin, so that YAML reads it as text.
- **Cost of the check:** files are checked each time the Job runs, at every upgrade, and each time Lemonade's pod starts. Hashing runs at about 1.9 GB/s on a Strix Halo, so a 20 GB model adds about 10 seconds. That's on local NVMe; network storage takes longer.
- **A model deleted through Lemonade's API**, which can't remove its files, keeps Lemonade's pod from starting again until an upgrade registers it again.
- **A file that differs from its pin:** the Job fails at once, and so does the upgrade, which leaves Lemonade stopped. `l8s logs download` shows the file's `FAILED` line, and `helm -n lemonade rollback lemonade` returns to the models before. Hugging Face's copy may have changed since you took the pin, and Lemonade can't download an older revision. A file changed since the download keeps Lemonade's pod from starting instead, and `kubectl -n lemonade logs deploy/lemonade -c download` shows its `FAILED` line. Check the pin, or upgrade again with `--reset-then-reuse-values`: before it imports, the download Job deletes each file that differs from its pin, and the import downloads it again.
- **A changed checkpoint, source, or recipe under the same name** makes the import fail. Lemonade keeps a model's definition. Give the changed model a new name, or remove the old one from `models` and upgrade first.
- **Removing a model** from `models` deletes its files at that upgrade: the download Job deletes each model and engine it registered that values no longer declare, and Lemonade's pod reads the volume without writing it, apart from its own settings and model definitions. Lemonade keeps a file that another model it knows still uses. With no models left, no Job runs, and the files stay until an upgrade declares a model again.
- **Updates:** declared models never update themselves, and Lemonade refuses `lemonade pull`, `lemonade update-models`, and update checks. To move a model to newer files, declare them under a new name, with their pins.

## What Lemonade features work, and how to set them

Through the gateway, apps use a person's key. [Without the gateway](lemonade-on-kubernetes.md#run-it-without-the-gateway), apps reach Lemonade's Service with the `api-key`. With the gateway, only an operator should reach Lemonade's Service, with `kubectl -n lemonade port-forward svc/lemonade-lemonade 13305`, since that key skips the gateway's keys and labels.

| Feature | Through the gateway | On Lemonade's Service |
| --- | --- | --- |
| Chat completions, `/v1/chat/completions` | Yes | Yes |
| Responses, `/v1/responses` | Yes, without stored responses | Yes |
| Anthropic's Messages, `/v1/messages` | Yes | Yes |
| Model list, `/v1/models` | Yes: the models an engine serves for the key's tags | Yes |
| Text completions, `/v1/completions` | No | Yes |
| Embeddings and rerank, `/v1/embeddings` and `/v1/rerank` | Yes, with a `llamacpp` model labeled `embeddings` or `reranking`, on one host or several | Yes, with the same models |
| Ollama's API, `/api/chat` and others | No | Yes, from an app that sends the key |
| MCP, `/mcp` | No: not served through the gateway | Yes |
| Load and unload, `lemonade load` | No: Lemonade loads an engine at its first request | Yes; backend arguments need the `admin-api-key`, which `l8s models load` uses |
| Pull and update, `lemonade pull` | No | No: Lemonade runs offline, so [declare models](#declare-models) instead |
| Delete, `lemonade delete` | No | No: Lemonade's pod can't write the volume, so remove the model from `models` and upgrade |
| Speech to text, text to speech, and images, `/v1/audio/transcriptions`, `/v1/audio/speech`, and `/v1/images/generations` | Yes, with a `whispercpp`, `kokoro`, or `sd-cpp` model, on one host for now, uploads only, and with bounds on each request's work | Yes, with the same models |
| Realtime transcription, image edits, and video | No | Not tried |

To configure Lemonade:

- **`backend`:** the llama.cpp build: `auto`, `vulkan`, `rocm`, `cuda`, or `cpu`.
- **`settings`:** Lemonade's settings, by their names in its `config.json`, such as `ctx_size` or `llamacpp.vulkan_args`, as [Change a setting](lemonade-on-kubernetes.md#change-a-setting) shows.
- **`recipeOptions`:** in a model's entry in `models`, Lemonade's options for that model, such as `ctx_size` or `llamacpp_args`.
- **What the chart sets:** it refuses `settings.offline`, which is always on, and `settings.port`, for which there's `service.port`; Lemonade's pod drops a saved `model_catalogs`, `telemetry`, or `cloud_providers` each time it starts, since they'd reach the network; every model's `auto_update` is off. An engine's `ctx_size` is its `ctxSize` times `engineParallel`, and the chart refuses a model whose `llamacpp_args` or `hrx_args` set llama-server's slots or host-memory prompt cache, as `l8s models load` refuses them in `--llamacpp-args` or `--hrx-args`. For a model an engine serves, `l8s models load` refuses `--llamacpp-args`, `--hrx-args`, `--rocmfpx-args`, and `--save-options` outright, since a load's own arguments replace the engine's; set the model's `recipeOptions.llamacpp_args` or `hrx_args`, and `engineParallel`, in values instead. With engines, `max_loaded_models` defaults to their count.

## Size engines

Each engine, declared as [Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) step 2 shows, is a full copy of its model in the GPU's memory, with KV cache for `engineParallel` requests at once, 4 by default, each of `ctxSize` tokens: the gateway sends an engine that many requests at a time, and its llama-server works on all of them together. `ctxSize` is required on `llamacpp`, `llamacpp-hrx`, `vllm`, and `flm` engines, and refused on `whispercpp`, `kokoro`, and `sd-cpp` ones. On a Strix Halo, which has 62.5 GiB for the GPU, at a `ctxSize` of 8,192:

| Model | With one request's context, measured | KV cache for each further request, at f16 | Memory per engine, 4 requests at once | Engines that fit |
| --- | --- | --- | --- | --- |
| Qwen3-4B-Instruct-2507, Q4_K_M | about 3.9 GiB | about 1.1 GiB | about 7.3 GiB | about 8 |
| Qwen3-30B-A3B-Instruct-2507, Q4_K_M | about 18.3 GiB | about 0.75 GiB | about 20.6 GiB | 3 |

The KV cache is computed from each model's layers and KV heads; set `engineParallel` lower to fit more engines, at the cost of requests waiting at the gateway. An engine past that still loads, but into the host's memory: on a Strix Halo, one decoded at 36.9 tok/s against 67.0 tok/s for an engine inside the GPU's memory, from one request each at different contexts ([findings](../findings.md#past-the-gtt-cap-a-new-engine-still-loads-with-no-warning-and-runs-slower-from-ordinary-memory)). To change a model's files, give it a new name, as [Declare models](#declare-models) says, and point every engine on it at the new name.

An engine's label is its tags within its model's `approvedFor`, which defaults to every tag the model's engines serve. Changing either makes a new Model and new engines, under new names, and no live object changes its label: until the upgrade deletes them, the old engines keep their old Model and label, and the new engines take work once the old Model is gone, since control serves only the older of two Models with the same name. The upgrade also restarts Lemonade, which ends the old engines' processes and their caches, so no engine ever holds data of two labels. The old registration stays on the volume, unused, until `kubectl -n lemonade exec deploy/lemonade -- lemonade delete user.<its name>`.

Each `llamacpp` or `llamacpp-hrx` engine's llama-server runs with `--cache-ram 0 --no-cache-idle-slots`, so it keeps no prompt cache in host memory, where llama.cpp can restore one conversation's content into another ([issue 27148](https://github.com/ggml-org/llama.cpp/issues/27148)); the chart refuses a model whose own `llamacpp_args` or `hrx_args` set `--cache-ram` or `--cache-idle-slots`, quoted or not, and puts its own settings after the model's, where they win. Lemonade's pod also sets `radv_clear_lds=true`, so on Vulkan the GPU's local memory is cleared between processes.

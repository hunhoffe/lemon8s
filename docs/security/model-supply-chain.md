# Model and backend supply chain, and licenses

How lemon8s gets the code and weights it runs, what it checks, what it can't check yet, and the licenses that come with them. Finding IDs continue those in [threat-model.md](threat-model.md). Checked at lemon8s `b3824d4` and Lemonade `main` `7cc0ef2`, with the pinned image `v2026.48.3`.

## What runs, and where it comes from

| Component | Comes from | Fetched | Integrity today |
| --- | --- | --- | --- |
| Chart | This repository | At install | Release attested with `actions/attest`; `gh attestation verify` in the release notes |
| Lemonade image | `ghcr.io/lemonade-sdk/lemonade-server` | At pod start | Pinned by digest in `values.yaml`; Trivy weekly in `scan.yml`; no signature or provenance checked |
| llama.cpp and other backends | GitHub releases (`ggml-org/llama.cpp`, `lemonade-sdk/llama.cpp`, and others) | At runtime, by `lemond`, on first load or on `/v1/install` | Some repositories pinned in Lemonade's `backend_versions.json`; llama.cpp, whisper.cpp, and stable-diffusion.cpp not (F1) |
| Declared models | Hugging Face | In the init container | SHA-256 of every file a role loads, from values, checked at each pod start |
| Other models | Hugging Face, or Lemonade's other registries | At runtime, by any key holder | Hugging Face's own `lfs.oid`, from the same server as the file |
| Rust crates for `control` | crates.io | At build | `Cargo.lock`, `cargo deny` (advisories, sources, licenses), `cargo about` |
| CI tools | GitHub, Docker Hub, ghcr.io | In CI | Actions pinned by commit, images by digest, binaries by SHA-256 |

The CI and chart side is in good shape. The gaps are at runtime, inside the pod.

## Models

### What the SHA-256 pins prove

A pin proves the file in the pod is the file the operator looked at when they took the pin. It doesn't prove who made the file, what it was trained on, or that it's safe: the playbook takes pins from Hugging Face's `lfs.oid`, which comes from the same server as the download. That's trust on first use, which is the right first step and catches every later change.

### F7. Provenance beyond the hash

What's missing, in order of cost:

1. **Record the revision.** Hugging Face names each state of a repository by a commit hash. Lemonade's registry code already resolves a requested revision (`model_registry.cpp`, `requested_revision`), but a checkpoint string can't name one, which is why the playbook says Lemonade can't download an older revision. *Do:* ask Lemonade to accept `repo@revision:variant` in a checkpoint; then put the revision in `values.yaml` and the `Model` CRD next to the pins. Pins and revision together make a model reproducible: a changed file is caught, and the right one can still be fetched.
2. **Record where it came from.** For a GGUF, the publisher is usually a quantizer (unsloth, bartowski, ggml-org, lmstudio-community), not the lab that trained it. Add `baseModel` (the upstream repository and revision) to the `Model` CRD, so an operator approving a model for a tag sees both.
3. **Verify signatures where publishers sign.** The OpenSSF Model Signing specification, with Sigstore's `model-transparency` tool, signs a whole model directory and records the signature in a transparency log. Few GGUF publishers sign today, so make it optional: a `Model` may name an expected signer identity, and the init container verifies when it does.
4. **An ML bill of materials.** CycloneDX 1.6's ML-BOM and SPDX 3.0's AI profile describe a model's origin, license, and datasets. Generating one per `Model` from the fields above gives operators and auditors one document per deployment.

### Formats

| Format | Code execution on load | Where Lemonade uses it | Stance |
| --- | --- | --- | --- |
| GGUF | None: tensors and metadata. The chat template is Jinja, run by llama.cpp's own small engine, not Python | llama.cpp, whisper.cpp (ggml `.bin`), stable-diffusion.cpp | Allowed; the only format the chart accepts today |
| safetensors | None: a JSON header and raw tensors | stable-diffusion.cpp, vLLM, TheNoise | Allowed |
| ONNX | None by itself; custom operators are native code shipped by the runtime, not the model | ryzenai, onnxruntime, kokoro, moonshine | Allowed |
| PyTorch pickle (`.pt`, `.pth`, `.ckpt`, `.bin` from transformers) | Yes, in Python; stable-diffusion.cpp parses pickle in C++ without executing it | `sd-cpp` upscalers (RealESRGAN `.pth`) | Opt-in only, after a scan with modelscan or fickling |
| Remote code (`trust_remote_code`) | Yes: Python from the model repository | Never set in Lemonade's source | Never |

Two risks remain even for safe formats:

- **Parser bugs.** llama.cpp has fixed out-of-bounds reads and writes in its GGUF parser before. A malicious GGUF from an untrusted publisher can still be an exploit. Mitigations are F1 (a pinned, current llama.cpp), F11 (the backend shouldn't hold the keys), and approving publishers, not only files.
- **Behavior in the weights or template.** A GGUF's embedded chat template can add a hidden system prompt, or mishandle tool calls, and weights can be fine-tuned with a backdoor. Hashes don't catch either. Review a new publisher's template (`gguf-dump`, or Lemonade's model info), and prefer weights from the lab or a well-known quantizer.

### F8 in the CRD

The chart limits declared models to `llamacpp`. The planned `Model` CRD should keep an equivalent rule in CEL, so an operator can't approve a pickle file by accident:

- `recipe` in an allowlist the operator can extend at install.
- Every key of `files` ends in `.gguf`, `.safetensors`, `.onnx`, `.onnx_data`, `.json`, `.txt`, `.model`, or `.bin` for the `whispercpp` recipe only.
- An explicit `allowUnsafeFormats: true` on the `Model` for anything else, shown in `kubectl get l8smodel`.

## Backends

### F1 in detail

`lemond` downloads backend archives from GitHub releases at runtime and extracts them onto the volume. For assets of repositories listed under `checksums.github` in `backend_versions.json`, it checks a SHA-256. For others, `require_pinned_hash` returns an empty hash and the download isn't checked, unless the source is the ModelScope mirror, where a missing pin is an error. At `7cc0ef2`, `checksums.github` lists `lemonade-sdk/thenoise`, `lemonade-sdk/ryzenai-server`, `ROCm/ggml-staging-automation`, `ROCm/hrx-system`, `gufo-org/gufo`, and four `pwilkin/*` repositories, and not the llama.cpp, whisper.cpp, or stable-diffusion.cpp repositories.

What to do, from cheapest:

1. **In lemon8s:** pin the llama.cpp build in `values.yaml` (`backends.llamacpp.vulkan: {release: b12633, asset: ..., sha256: ...}`), install it in the init container, and check it at each pod start, as models are checked. Mount the backend directory read-only in the serving container, so `/v1/install` from a key holder fails instead of replacing it.
2. **Upstream:** ask Lemonade to treat a missing pin as an error for every source, as it already does for ModelScope and direct URLs, and to generate pins for every backend in its release process. GitHub publishes a SHA-256 digest for every release asset, so the pins can be generated.
3. **Container backends:** Lemonade's `nathanw` and `halobox` builds are container images pinned by digest. They're community forks published by an individual; they're not usable in lemon8s's pod anyway (no container runtime inside), but if a future engine pod uses them, treat them as a separate publisher to approve.

## The image

The image is Lemonade's, pinned by digest. Its size, its `build-essential` toolchain, and its 198 kernel-header findings are covered by the image triage in this project and the separate image-slimming work; that's not repeated here. Two supply-chain points remain:

- **No signature or provenance is checked.** Lemonade's release workflow could attest the image with `actions/attest-build-provenance`, as lemon8s already does for its chart, and lemon8s's docs could then show `gh attestation verify oci://ghcr.io/lemonade-sdk/lemonade-server@sha256:... --repo lemonade-sdk/lemonade`. An admission policy (Kyverno, or Sigstore's policy-controller) can then require it.
- **A digest bump is the only update path.** Dependabot's `docker` ecosystem watches `deploy/chart/lemon8s`, which keeps the digest current; the weekly Trivy scan catches new CVEs between bumps.

## Licenses

### F10. Nothing tracks model licenses

Lemonade's model registry (`server_models.json`) has no license field, and neither does lemon8s's `models` value or the `Model` CRD. An operator can serve a model whose license forbids their use without anything saying so.

Models in Lemonade's catalog fall into license families with very different terms. The families below are from each model family's usual license; this review couldn't reach Hugging Face to read each repository's `license` field, so confirm per model before relying on it:

| Family | Typical license | What to watch |
| --- | --- | --- |
| Qwen, Phi, Granite, most Mistral and Ministral, GLM, gpt-oss, Kokoro, Whisper | Apache-2.0 or MIT | Nothing beyond notices |
| Llama | Llama Community License | Attribution, an acceptable use policy, a 700-million-user threshold |
| Gemma | Gemma Terms of Use (newer releases may differ) | Use restrictions that flow down to users and derivatives |
| LFM (Liquid) | LFM Open License | A revenue threshold for commercial use |
| Nemotron | NVIDIA Open Model License | Attribution, conditions on guardrails |
| FLUX | Varies by model: some Apache-2.0, some non-commercial | Non-commercial variants can't serve a business |
| Quantized GGUF re-uploads | Should carry the base model's license, and don't always say so | Check the base model, not only the quantizer's card |

*Do:*

1. Add `license` (an SPDX identifier, or `LicenseRef-<name>` for model licenses SPDX doesn't list) to the `models` value and the `Model` CRD, required.
2. Add an install-time allowlist of licenses, as `crates/deny.toml` does for crates, so a `Model` with a license outside it is refused with a clear message.
3. In CI, for every model in `tests/e2e/models.yaml` and the playbook's examples, compare the declared license with Hugging Face's `cardData.license` and the GGUF's `general.license` metadata key, and fail on a mismatch.
4. Show the license in `kubectl get l8smodel` as a print column.

### Backend licenses

Lemonade's backend descriptors carry a license each, which `lemonade backends info` shows. Most are MIT or Apache-2.0. Three aren't open source, and are free to use, including commercially, per their descriptors:

| Backend | License per Lemonade's descriptor |
| --- | --- |
| FastFlowLM (NPU) | MIT for the CLI, FastFlowLM NPU Binary License for the kernels |
| Ryzen AI (NPU) | MIT for the server, AMD EULA for the Ryzen AI libraries |
| halogen | halogen EULA, proprietary |

lemon8s doesn't ship any of them, but once it schedules NPUs it will install FastFlowLM or Ryzen AI. Read those terms for redistribution before lemon8s builds an image that bundles them; installing them at runtime on the operator's hardware, as Lemonade does, is the simpler path.

### Image licenses

The Lemonade image is Ubuntu 24.04 plus Lemonade's Apache-2.0 binaries. Ubuntu's packages include GPL and LGPL components (glibc, the GCC toolchain from `build-essential`, readline). lemon8s points at Lemonade's image and doesn't redistribute it, so lemon8s has no obligations from it. If lemon8s ever publishes its own image, it needs a notices file and a way to get the sources of GPL packages (Ubuntu's source archive serves for unmodified packages), and `cargo about`'s output for the Rust binaries, which CI already generates.

### lemon8s's own code

Apache-2.0, with Rust dependencies held to an allowlist (Apache-2.0, MIT, BSD-3-Clause, ISC, Zlib, Unicode-3.0, plus CDLA-Permissive-2.0 for Mozilla's root certificates) by `cargo deny`. All are compatible with Apache-2.0 distribution. Python test dependencies aren't distributed. Nothing to fix.

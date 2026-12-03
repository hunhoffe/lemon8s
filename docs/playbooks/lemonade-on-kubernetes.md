# Run Lemonade on Kubernetes

Lemonnetes runs Lemonade's server on Kubernetes, on one host. Install it with the README's [Try it](../../README.md#try-it) steps.

## How it compares with Lemonade on its own

Both run the same Lemonade server. Lemonnetes runs it in a locked-down pod, keeps its files on a Kubernetes volume, serves it through a gateway that gives each person a key of their own, and keeps it offline: a Job downloads the models you declare and their engine builds, and only that Job reaches the internet.

Lemonade on its own, installed from its Linux package:

```mermaid
flowchart TB
  apps["Apps on the host"] -->|"localhost:13305, no key unless you set one"| lemond["lemond, a systemd service run as the lemonade user"]
  lemond --- files[("Models, backends, and config in /var/lib/lemonade and /var/cache/lemonade")]
  lemond --- gpu["GPU"]
```

Lemonnetes today, on K3s:

```mermaid
flowchart TB
  apps["Apps on any computer"] -->|"HTTPS on the host's port 13308, a key for each person"| gateway["Gateway pod: checks the key, and sends each request to an engine for its tags"]
  gateway --> pod["Pod with Lemonade's own image: non-root, read-only root filesystem, no capabilities"]
  policy["NetworkPolicy: nothing but the gateway reaches the pod, and the pod reaches nothing"] -.- pod
  volume[("Volume lemonade-models: models, backends, and config")] --- pod
  job["Download Job: the declared models and their engine builds, from the internet"] -->|"while Lemonade is stopped"| volume
  secret["Secret: Lemonade's key, for the gateway, and a separate admin key"] --- pod
  plugin["AMD's GPU device plugin"] -->|"amd.com/gpu"| pod
  pod --- gpu["GPU"]
```

## Run it on Windows

On Windows, Lemonnetes runs on the CPU in [Rancher Desktop](https://rancherdesktop.io), which runs K3s in WSL2 and comes with kubectl, Helm, and `nerdctl`. The GPU, which WSL2 offers only as `/dev/dxg`, doesn't work there yet, and WSL2 doesn't offer the NPU.

1. Install [Rancher Desktop](https://docs.rancherdesktop.io/getting-started/installation/), which needs Windows 11 or Windows Server 2025, with WSL installed first. When it first starts, keep Kubernetes enabled and choose containerd as the container engine. Install `jq` too, such as with `winget install jqlang.jq`.
2. Until the first release publishes the image, build the gateway's image and the CLI for Windows, `l8s.exe`, from this repository, in Git Bash, which comes with Git for Windows. `nerdctl` builds the image where Rancher Desktop's Kubernetes finds it:

   ```bash
   git clone https://github.com/lemonade-sdk/lemonnetes && cd lemonnetes
   nerdctl --namespace k8s.io build -t l8s-gateway:dev crates
   nerdctl build --target cli-windows --output type=local,dest=. crates
   ```

3. Install Lemonnetes with no devices and Lemonade's CPU backend, as the README's step 3 says:

   ```bash
   kubectl create namespace lemonade
   kubectl label namespace lemonade pod-security.kubernetes.io/enforce=restricted
   helm install lemonade deploy/chart/lemonnetes --namespace lemonade --set "models={Qwen3-4B-Instruct-2507}" --set gateway.image=l8s-gateway:dev \
     --timeout 30m --set devices=null --set backend=cpu
   kubectl -n lemonade rollout status deploy/lemonade --timeout=15m
   kubectl -n lemonade rollout status deploy/lemonade-gateway
   ```

4. Reach the gateway at `localhost` through a port-forward, and give `ana` a key, as the README's step 4 says:

   ```bash
   kubectl -n lemonade port-forward svc/lemonade 13308 >/dev/null &
   kubectl -n lemonade apply -f - <<'USER'
   apiVersion: l8s.io/v1alpha1
   kind: User
   metadata: {name: ana}
   spec: {clearance: []}
   USER
   install -m 600 /dev/null operator.json && kubectl config view --raw -o json | jq --arg me "$(whoami)" '.users[].user += {"as": $me, "as-groups": ["l8s:operators"]}' > operator.json
   export OPENAI_API_KEY=$(KUBECONFIG=operator.json ./l8s.exe -n lemonade session create --user ana)
   ```

5. Connect an app. The first request loads the model, so it takes longer:

   ```bash
   kubectl -n lemonade get secret lemonade-gateway-tls -o jsonpath='{.data.ca\.crt}' | base64 -d > l8s-ca.pem
   export OPENAI_BASE_URL=https://localhost:13308/v1
   curl --cacert l8s-ca.pem "$OPENAI_BASE_URL/chat/completions" -H "Authorization: Bearer $OPENAI_API_KEY" -H "Content-Type: application/json" \
     -d '{"model": "Qwen3-4B-Instruct-2507", "messages": [{"role": "user", "content": "Hello"}]}'
   ```

The port-forward ends when the gateway's pod restarts, so start it again then.

## Run it on other distributions

The chart supports Kubernetes 1.35 to 1.37, and should run on any distribution with a default storage class. To use a GPU, it needs the GPU vendor's device plugin, and to keep other pods out, a network plugin that enforces NetworkPolicy; with Cilium, set its `policyCIDRMatchMode` to `nodes`, so the gateway's NetworkPolicy can let it reach the API server. Every pull request tests it on the CPU, on Linux in K3s, kind, k0s, minikube, RKE2, and upstream Kubernetes set up by kubeadm with Cilium, and on Windows in Rancher Desktop. [Give each person a key](#give-each-person-a-key) says how each distribution loads the gateway's image and provides a LoadBalancer.

## Change a setting

[values.yaml](../../deploy/chart/lemonnetes/values.yaml) lists the settings. Change one with an upgrade, which keeps your other settings and takes the chart's new defaults; a port-forward follows one pod, so start it again after:

```bash
helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set backend=rocm
```

On ROCm, an engine leaves its GPU local memory for the next process on the GPU to read, which Vulkan engines, with the chart's `radv_clear_lds=true`, don't: [security.md](../security.md#threats) states the risk.

Other settings work the same way:

- **Run on the CPU only:** `--set "devices.amd\.com/gpu=0" --set backend=cpu`. To give the pod the GPU again: `--set "devices.amd\.com/gpu=1" --set backend=auto`.
- **Another device instead of the GPU:** a device you add joins the default `amd.com/gpu` entry rather than replacing it, so set that entry to 0. For a device named `example.com/npu`: `--set "devices.amd\.com/gpu=0" --set "devices.example\.com/npu=1"`, with the dots in each name escaped. A count of 0 leaves a device out, and later upgrades keep it.
- **Another Service port:** `--set service.port=13310`, then use that port in the URL. To change only the port a port-forward uses on the host, forward another local port instead, as Troubleshooting shows.
- **Any of Lemonade's settings,** by its name in Lemonade's `config.json`, such as `--set settings.ctx_size=8192`; for the llama.cpp backend, use `backend`. A setting changed through Lemonade itself takes precedence over the chart's, but only in Lemonade's pod: it doesn't reach the download Job, so set what the Job needs, such as `backend`, in values. Lemonade's pod drops a saved `model_catalogs`, `telemetry`, or `cloud_providers` each time it starts, since they'd reach the network, which it can't.
- **CPU and memory for the pod,** on a host it shares: `--set resources.requests.cpu=2 --set resources.requests.memory=8Gi`.
- **Which node it runs on,** in a cluster with more than one: `nodeSelector`, `tolerations`, and `affinity`, which the download Job's pod takes too. On K3s's default storage, set them at install, because the volume stays on the node where a pod first used it.
- **Keys from a Secret of your own,** with two different, non-empty keys, `api-key` and `admin-api-key`: `--set apiKey.existingSecret=<name>`. GitOps tools such as Argo CD need one, since they render the chart without reading the cluster, and the chart would make new keys at each render.

The volume's size and storage class are set at install, and an upgrade can't change them.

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

- **Time:** Helm waits for the download, up to its `--timeout`, 5 minutes by default, so give a large model a longer one. `kubectl -n lemonade logs -f job/lemonade-download` shows its progress.
- **Adding a model:** add it to `models` and upgrade, as above. Models already on the volume aren't downloaded again.
- **Every upgrade or rollback stops Lemonade** while the download Job runs, even one that changes no model, and ends what Lemonade is serving; its engines start again with it.
- **Fields:** `recipe`, `checkpoints`, `labels`, `recipeOptions`, and `source` mean what they mean in Lemonade's [custom models](https://github.com/lemonade-sdk/lemonade/blob/main/docs/guide/configuration/custom-models.md). `recipe` is one of the recipes Lemonade serves on Linux without a container of its own: for chat, `llamacpp`, `llamacpp-hrx`, `vllm`, or `flm`; for embeddings and reranking, `llamacpp`, with Lemonade's `embeddings` or `reranking` label; for speech to text, `whispercpp`; for text to speech, `kokoro`; and for images, `sd-cpp`. A vision model adds an `mmproj` role beside `main`. On the CPU only, set `whispercpp_backend: cpu` or `sd-cpp_backend: cpu` in a `whispercpp` or `sd-cpp` model's `recipeOptions`: otherwise Lemonade picks their Vulkan build.
- **Every model is pinned but `vllm` and `flm` ones:** Lemonade lists a vLLM model's files as one snapshot directory, and FastFlowLM keeps its own downloads, so a `vllm` or `flm` model has no `files`. Approving one approves a name, not fixed files: whenever Lemonade downloads it again, as onto a new volume, it fetches whatever the repository holds then. An `flm` model runs on the NPU, so give the pod the NPU through `devices`, as [Change a setting](#change-a-setting) shows for another device; CI doesn't test `flm`. An engine's slots and cache settings, under the gateway's engines, apply to `llamacpp` and `llamacpp-hrx` engines only.
- **Engine builds:** the Job installs each recipe's build with Lemonade's own `lemonade backends install`, for the backend Lemonade picks with the Job's devices, which are Lemonade's: the llama.cpp build `backend` names, or with `auto`, a build already on the volume, otherwise Vulkan's. With the GPU or NPU in the Job's pod, ROCm's runtime for the GPU's architecture, vLLM's build, and FastFlowLM's resolve as they do for Lemonade. Lemonade runs each build as it is; a newer chart's image pins newer builds, and its Job installs them.
- **Pins:** each file is named by its path in the repository. Pin every file a role loads, including each shard of a split GGUF: the Job refuses a role whose files differ from the list. A `kokoro` model is its whole repository, so pin every file in it but git's own, such as `.gitattributes`.
  - A file's pin is the SHA-256 Hugging Face lists as its `lfs.oid`, as in `curl -s "https://huggingface.co/api/models/unsloth/Qwen3-0.6B-GGUF/tree/main?recursive=true"`.
  - A file with no `lfs` entry isn't in LFS, so pin it with `sha256sum` on a downloaded copy.
  - Quote each pin, so that YAML reads it as text.
- **Cost of the check:** files are checked each time the Job runs, at every upgrade, and each time Lemonade's pod starts. Hashing runs at about 1.9 GB/s on a Strix Halo, so a 20 GB model adds about 10 seconds. That's on local NVMe; network storage takes longer.
- **A model deleted through Lemonade's API**, which can't remove its files, keeps Lemonade's pod from starting again until an upgrade registers it again.
- **A file that differs from its pin:** the Job fails at once, and so does the upgrade, which leaves Lemonade stopped. `kubectl -n lemonade logs job/lemonade-download` shows the file's `FAILED` line, and `helm -n lemonade rollback lemonade` returns to the models before. Hugging Face's copy may have changed since you took the pin, and Lemonade can't download an older revision. A file changed since the download keeps Lemonade's pod from starting instead, and `kubectl -n lemonade logs deploy/lemonade -c download` shows its `FAILED` line. Check the pin, or upgrade again with `--reset-then-reuse-values`: before it imports, the download Job deletes each file that differs from its pin, and the import downloads it again.
- **A changed checkpoint, source, or recipe under the same name** makes the import fail. Lemonade keeps a model's definition. Give the changed model a new name, or remove the old one from `models` and upgrade first.
- **Removing a model** from `models` deletes its files at that upgrade: the download Job deletes each model and engine it registered that values no longer declare, and Lemonade's pod reads the volume without writing it, apart from its own settings and model definitions. Lemonade keeps a file that another model it knows still uses. With no models left, no Job runs, and the files stay until an upgrade declares a model again.
- **Updates:** declared models never update themselves, and Lemonade refuses `lemonade pull`, `lemonade update-models`, and update checks. To move a model to newer files, declare them under a new name, with their pins.

## What Lemonade features work, and how to set them

Through the gateway, apps use a person's key. [Without the gateway](#run-it-without-the-gateway), apps reach Lemonade's Service with the `api-key`. With the gateway, only an operator should reach Lemonade's Service, with `kubectl -n lemonade port-forward svc/lemonade-lemonade 13305`, since that key skips the gateway's keys and labels.

| Feature | Through the gateway | On Lemonade's Service |
| --- | --- | --- |
| Chat completions, `/v1/chat/completions` | Yes | Yes |
| Responses, `/v1/responses` | Yes, without stored responses | Yes |
| Anthropic's Messages, `/v1/messages` | Yes | Yes |
| Model list, `/v1/models` | Yes: the models an engine serves for the key's tags | Yes |
| Text completions, `/v1/completions` | No | Yes |
| Embeddings and rerank, `/v1/embeddings` and `/v1/rerank` | No | Yes, with a `llamacpp` model labeled `embeddings` or `reranking` |
| Ollama's API, `/api/chat` and others | No | Yes, from an app that sends the key |
| MCP, `/mcp` | No: not served through the gateway | Yes |
| Load and unload, `lemonade load` | No: Lemonade loads an engine at its first request | Yes; backend arguments need the `admin-api-key`, which `kubectl -n lemonade exec deploy/lemonade -- lemonade load` uses |
| Pull and update, `lemonade pull` | No | No: Lemonade runs offline, so [declare models](#declare-models) instead |
| Delete, `lemonade delete` | No | No: Lemonade's pod can't write the volume, so remove the model from `models` and upgrade |
| Audio transcription, speech, realtime, images, and video | No | No: their recipes, such as `whispercpp`, `kokoro`, and `sd-cpp`, aren't among those the chart declares |

To configure Lemonade:

- **`backend`:** the llama.cpp build: `auto`, `vulkan`, `rocm`, `cuda`, or `cpu`.
- **`settings`:** Lemonade's settings, by their names in its `config.json`, such as `ctx_size` or `llamacpp.vulkan_args`, as [Change a setting](#change-a-setting) shows.
- **`recipeOptions`:** in a model's entry in `models`, Lemonade's options for that model, such as `ctx_size` or `llamacpp_args`.
- **What the chart sets:** it refuses `settings.offline`, which is always on, and `settings.port`, for which there's `service.port`; Lemonade's pod drops a saved `model_catalogs`, `telemetry`, or `cloud_providers` each time it starts; every model's `auto_update` is off. An engine's `ctx_size` is its `ctxSize` times `engineParallel`, and the chart refuses a model whose `llamacpp_args` or `hrx_args` set llama-server's slots or host-memory prompt cache. With engines, `max_loaded_models` defaults to their count.

## Give each person a key

The gateway serves HTTPS on port 13308 to apps on any computer that reaches the host. Each person gets a key of their own, with the tags of data their conversations hold, and each request goes only to an engine that serves exactly those tags, so data of different tags never shares an engine. With no `engines` set, the chart makes one for each chat model in `models`, for keys with no tags, with a `ctxSize` of 4,096, as the README's install does.

1. The README's step 2 builds the gateway's image and the `l8s` CLI, and loads the image into K3s; [Run it on Windows](#run-it-on-windows) builds both in Rancher Desktop. Until Lemonnetes's first release publishes the image, build it from this repository.

   Other distributions take an image you built in their own way:

   | Distribution | Load an image you built |
   | --- | --- |
   | K3s | `docker save <image> \| sudo k3s ctr images import -` |
   | RKE2 | `docker save <image> \| sudo /var/lib/rancher/rke2/bin/ctr --address /run/k3s/containerd/containerd.sock -n k8s.io images import -` |
   | kubeadm, with containerd | `docker save <image> \| sudo ctr -n k8s.io images import -` |
   | k0s | `docker save <image> \| sudo k0s ctr images import -` |
   | kind | `kind load docker-image <image>` |
   | minikube | `minikube image load <image>` |

2. Declare the engines in a values file, each serving one of your [declared models](#declare-models) to one set of tags. Once you declare engines, the chart makes no default one:

   ```yaml
   engines:
     - name: qwen-finance
       model: Qwen3-4B-Instruct-2507
       tags: [finance]
       ctxSize: 8192
     - name: qwen-public
       model: Qwen3-4B-Instruct-2507
       tags: []
       ctxSize: 8192
   ```

   Each engine is a full copy of its model in the GPU's memory, with KV cache for `engineParallel` requests at once, 4 by default, each of `ctxSize` tokens: the gateway sends an engine that many requests at a time, and its llama-server works on all of them together. Engines of `whispercpp`, `kokoro`, and `sd-cpp` models take no `ctxSize`. On a Strix Halo, which has 62.5 GiB for the GPU, at a `ctxSize` of 8,192:

   | Model | With one request's context, measured | KV cache for each further request, at f16 | Memory per engine, 4 requests at once | Engines that fit |
   | --- | --- | --- | --- | --- |
   | Qwen3-4B-Instruct-2507, Q4_K_M | about 3.9 GiB | about 1.1 GiB | about 7.3 GiB | about 8 |
   | Qwen3-30B-A3B-Instruct-2507, Q4_K_M | about 18.3 GiB | about 0.75 GiB | about 20.6 GiB | 3 |

   The KV cache is computed from each model's layers and KV heads; set `engineParallel` lower to fit more engines, at the cost of requests waiting at the gateway. An engine past that still loads, but into the host's memory: on a Strix Halo, one decoded at 36.9 tok/s against 67.0 tok/s for an engine inside the GPU's memory, from one request each at different contexts ([findings](../findings.md#past-the-gtt-cap-a-new-engine-still-loads-with-no-warning-and-runs-slower-from-ordinary-memory)). To change a model's files, give it a new name, as [Declare models](#declare-models) says, and point every engine on it at the new name.

   An engine's label is its tags within its model's `approvedFor`, which defaults to every tag the model's engines serve. Changing either makes a new Model and new engines, under new names, and no live object changes its label: until the upgrade deletes them, the old engines keep their old Model and label, and the new engines take work once the old Model is gone, since control serves only the older of two Models with the same name. The upgrade also restarts Lemonade, which ends the old engines' processes and their caches, so no engine ever holds data of two labels. The old registration stays on the volume, unused, until `kubectl -n lemonade exec deploy/lemonade -- lemonade delete user.<its name>`.

   Each `llamacpp` or `llamacpp-hrx` engine's llama-server runs with `--cache-ram 0 --no-cache-idle-slots`, so it keeps no prompt cache in host memory, where llama.cpp can restore one conversation's content into another ([issue 27148](https://github.com/ggml-org/llama.cpp/issues/27148)); the chart refuses a model whose own `llamacpp_args` or `hrx_args` set `--cache-ram` or `--cache-idle-slots`, quoted or not, and puts its own settings after the model's, where they win. Lemonade's pod also sets `radv_clear_lds=true`, so on Vulkan the GPU's local memory is cleared between processes.

3. Upgrade with them. Helm installs the custom resource definitions only on a first install, so an upgrade applies them first:

   ```bash
   kubectl apply --server-side --force-conflicts --field-manager=helm -f deploy/chart/lemonnetes/crds/
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values -f engines.yaml
   kubectl -n lemonade rollout status deploy/lemonade-gateway
   ```

   The chart places Lemonade and its engines on the cluster's only Node, or on `node` when the cluster has more than one. The certificate names the addresses apps reach the gateway at: with neither `tls.ipAddresses` nor `tls.dnsNames` set, the node's InternalIP and ExternalIP, where K3s's ServiceLB serves it.

   One gateway runs per namespace: control reads every engine in it, so a second release there refuses to install.

   So that a node short of memory keeps them, the gateway and Lemonade share a PriorityClass the chart makes, at `priority`, 100,000 by default, which never preempts other pods. The gateway is Guaranteed, with requests equal to its limits. Lemonade requests 512 MiB plus `engineMemoryMiB`, 1,024 by default, for each engine, the host memory its process takes beyond the GPU's, unless `resources` sets a memory request or limit; to make it Guaranteed too, set `resources.requests` and `resources.limits` to the same CPU and memory, and `settings.ctx_size`, as values.yaml says.

   The gateway's Service is a LoadBalancer, which needs one from the cluster, or it stays Pending; otherwise set `service.type` to `NodePort` and give apps the node's address and port. Add the address apps use to `tls.ipAddresses` or `tls.dnsNames`.

   | Distribution | LoadBalancer |
   | --- | --- |
   | K3s, Rancher Desktop | built in (ServiceLB), unless K3s was installed with `--disable=servicelb` |
   | RKE2 | `--enable-servicelb`, or MetalLB |
   | kubeadm | Cilium's LB IPAM, or MetalLB |
   | k0s | MetalLB |
   | kind | cloud-provider-kind |
   | minikube | `minikube tunnel` |

   The certificate comes from cert-manager if it's installed, otherwise from the chart. Either way, when its names or addresses change, apps must trust the new CA or certificate.

   - **The chart's own certificate** is self-signed, with no CA at all, and stays across upgrades and uninstalls in the `lemonade-gateway-tls` Secret. It lasts 825 days, and the chart replaces it only at an install or upgrade from its day 795 on, so run an upgrade between days 795 and 825, before it expires; a rollback reapplies the old certificate. These print when it expires, and the time from which an upgrade replaces it:

     ```bash
     kubectl -n lemonade get secret lemonade-gateway-tls -o jsonpath='{.data.tls\.crt}' | base64 -d | openssl x509 -noout -enddate
     date -d @"$(kubectl -n lemonade get secret lemonade-gateway-tls -o jsonpath='{.metadata.annotations.l8s\.io/renew-after}')"
     ```

     On macOS, `date -r` takes the time in place of `date -d @`.

   - **With cert-manager,** a CA of the install's own signs the certificate, and that CA may vouch only for the gateway's names and addresses. cert-manager renews the certificate, and the gateway reads its files again every 30 seconds, so apps notice only a new CA. This prints when the CA, which apps trust, expires:

     ```bash
     kubectl -n lemonade get secret lemonade-gateway-ca -o jsonpath='{.data.tls\.crt}' | base64 -d | openssl x509 -noout -enddate
     ```

   To keep the choice from changing when cert-manager comes or goes, set `tls.source` to `cert-manager` or `chart`. To use a certificate of your own, set `tls.existingSecret` to a `kubernetes.io/tls` Secret with `ca.crt`. GitOps tools such as Argo CD render the chart without reading the cluster, so with them set `tls.source` to `cert-manager` or `existing`, never the chart's own certificate, which they'd make again at each render, set `apiKey.existingSecret`, and set `node`, the addresses apps use, and `gateway.apiServer` to the API server's addresses and ports from `kubectl get endpointslice -n default kubernetes`.

4. Give each person a User with the tags they're cleared for. Deleting a User closes all their keys.

   ```bash
   kubectl -n lemonade apply -f - <<'USERS'
   apiVersion: l8s.io/v1alpha1
   kind: User
   metadata: {name: ana}
   spec: {clearance: [finance]}
   USERS
   ```

5. Issue keys as a member of the `l8s:operators` group, which alone may create them. A cluster admin outside the group can act as a member with a copy of their kubeconfig, made here with `jq`, which holds their credentials, so only they may read it. A key without `--label` reaches the engines for no tags, such as the chart's default ones:

   ```bash
   install -m 600 /dev/null operator.json && kubectl config view --raw -o json | jq --arg me "$(whoami)" '.users[].user += {"as": $me, "as-groups": ["l8s:operators"]}' > operator.json
   KUBECONFIG=operator.json ./l8s -n lemonade session create --user ana --label finance --expires 30d
   ```

   The key is printed once; Lemonnetes keeps only its SHA-256, as the Session's name. The CLI refuses tags outside the User's clearance and a lifetime past `sessions.maxLifetimeDays`, 30 days by default. `kubectl -n lemonade get sessions` lists the keys issued. To close one, pass its session's name, or the key on standard input so that it stays out of your shell's history: `KUBECONFIG=operator.json ./l8s -n lemonade session close < key.txt`.

6. Give the person their key and the certificate to trust, the `ca.crt` in the gateway's Secret: the CA with cert-manager, otherwise the gateway's own certificate. Have each app trust it for this URL only, never system-wide. Check the key first:

   ```bash
   kubectl -n lemonade get secret lemonade-gateway-tls -o jsonpath='{.data.ca\.crt}' | base64 -d > l8s-ca.pem
   curl --cacert l8s-ca.pem -H "Authorization: Bearer <their key>" https://<the host's address>:13308/v1/models
   ```

   - **Python, with the OpenAI SDK:** leave Python's certificate bundle and `SSL_CERT_FILE` alone, and give the SDK a client of its own that trusts it: `OpenAI(base_url="https://<address>:13308/v1", api_key=key, http_client=httpx.Client(verify="l8s-ca.pem"))`.
   - **Node.js:** `NODE_EXTRA_CA_CERTS=l8s-ca.pem` adds it to Node's own.
   - **Other apps:** most take the URL, the key, and a CA file in their settings.

   They ask for a model by its name in `models`. The gateway serves `/v1/chat/completions`, `/v1/responses`, Anthropic's `/v1/messages`, and `/v1/models`, which lists only the models an engine serves for their key's tags. Every route also takes the key as `x-api-key`, as Anthropic's SDKs send it. Every answer carries an `L8s-Label` header, such as `{"version":1,"confidentiality":["finance"],"integrity":"untrusted"}`, refusals included, once the gateway knows the key's session; answers to a missing or invalid key, and to paths it doesn't serve, carry none. It's version 1 of Lemonnetes's label, which the chart's [label.schema.json](../../deploy/chart/lemonnetes/label.schema.json) describes: `confidentiality` lists the tags of data the answer holds, in ascending order, and an empty list is public data; `integrity` is always `untrusted`, since a model's output can be steered by what went into it. Every answer names the model as they asked for it, streamed or not.

Requests with the same tags share their engine's prompt cache, so a later turn of a conversation reuses the earlier ones instead of processing them again. A llama.cpp engine keeps that cache only in its `engineParallel` slots, one conversation each, since it runs with `--cache-ram 0`, so with more sessions taking turns on it than it has slots, a turn may process its whole conversation again. Anyone with a key for those tags can therefore tell, from how fast an answer starts or from its count of cached tokens, whether someone else with those tags sent a prompt they guess; an engine serves only one label, so the cache never crosses tags. [security.md](../security.md) states what that risks. The gateway refuses fields that steer the engine or its cache, such as `id_slot`, `cache_prompt`, or `ctx_size`, and, on the Responses API, references to stored responses or items. On the Messages API, it passes the rest on for Lemonade to convert: Lemonade builds the engine's request only from the fields and content blocks it converts, and drops the others, such as `cache_control`, `metadata`, a `document`, or an image inside a tool result; the answer's `warnings` list most of what it dropped. The gateway sends each engine `engineParallel` requests at once and holds 32 more for up to 30 seconds; past that, it answers 429 with `Retry-After`. It holds at most 128 MiB of request bodies at once, counting each twice, as read and as sent on, and never parses one into more, and a stream silent for `gateway.idleTimeoutSeconds`, 60 by default, ends as cut off. On `/v1/chat/completions` and `/v1/responses`, Lemonade sends a comment every second while it works, prefill included. On `/v1/messages`, Lemonade sends nothing until prefill ends, so the gateway sends Anthropic's `ping` event every second while Lemonade is silent between events, and ends the stream as cut off after 10 minutes of silence, or `gateway.idleTimeoutSeconds` if that's longer. Before it checks a key, the gateway gives a client 10 seconds to send a request's headers, lets one address hold at most `gateway.connectionsPerSource` of its 512 connections, 64 by default, and closes the connection after refusing a missing or invalid key. Behind a LoadBalancer that rewrites clients' addresses, they all count as one; where your distribution supports it, `--set service.externalTrafficPolicy=Local` keeps them apart.

The gateway refuses new requests at once when any of these happens, but doesn't yet end an answer already streaming, which runs to its end however long that takes: the key is closed or expires; its User is deleted, or their clearance stops covering the key's tags; the engine's label changes; the engine's ModelDeployment, its Model, or its Node is deleted or created again; or one of control's watches fails for more than 80 seconds. An answer that isn't streamed is withheld if any of these happens before it's done. A later release ends streaming answers too.

Without the gateway, a namespace admin installs with `--skip-crds --set gateway.enabled=false`, and the chart then makes nothing cluster-scoped; Helm installs `crds/` only on a first install, never on an upgrade, so upgrading an install made before the gateway needs nothing more. With models, they also set `gateway.apiServer`, as below, which the Jobs that stop and start Lemonade around a download reach. With the gateway, a namespace admin can install without cluster-wide rights, once a cluster admin has applied the custom resource definitions and the chart's cluster-scoped objects. Those include a ClusterRole that lets every namespace admin manage Lemonnetes's objects in their namespace, so each namespace admin is a full Lemonnetes operator there, Users and Sessions included. That grants nothing they don't already have: they can read Lemonade's own key from its Secret. The cluster admin, with the namespace admin's values:

```bash
kubectl apply --server-side -f deploy/chart/lemonnetes/crds/
helm template lemonade deploy/chart/lemonnetes -n lemonade <values> --dry-run=server --show-only templates/cluster.yaml | kubectl apply -f -
kubectl get endpointslice -n default kubernetes -o jsonpath='{.endpoints[*].addresses[*]} {.ports[*].port}'
```

The namespace admin then installs with `--skip-crds --set clusterResources=false`, sets `gateway.apiServer.cidrs` and `gateway.apiServer.ports` to the addresses, each with `/32`, and the ports the last command printed, and sets `node`, from `kubectl get nodes`, and the addresses apps use, in `tls.ipAddresses` or `tls.dnsNames`, since Helm can't read Nodes for them. To remove the cluster-scoped objects after an uninstall, the cluster admin runs the same `helm template` command into `kubectl delete -f -`.

## Give keys shared tools

With tools on, the gateway serves MCP at `/mcp`, and each key sees and calls only the tools approved for every one of its tags. The chart's first tool is the code runner, which runs a Python program or a shell script in a sandbox of its own for each call, with no network, and deletes it after. The second, the docs fetcher, fetches pages from the sites you list, for public keys only. [design.md](../design.md#tools) describes how.

1. A cluster admin installs agent-sandbox v1.0.12 once, from its release's manifest, checked against the SHA-256 CI uses:

   ```bash
   curl -fsSL -o agent-sandbox.yaml https://github.com/kubernetes-sigs/agent-sandbox/releases/download/v1.0.12/sandbox-with-extensions.yaml
   echo "1fe83dff2536a643edf7d001c4585d77155176f6d570204f408159d9ac9d0fe5  agent-sandbox.yaml" | sha256sum -c
   kubectl apply --server-side -f agent-sandbox.yaml
   kubectl -n agent-sandbox-system create configmap agent-sandbox-config --from-literal=allowed-label-domains=l8s.io
   kubectl -n agent-sandbox-system rollout restart deploy/agent-sandbox-controller
   ```

   The ConfigMap lets the code runner label each sandbox's pod with its caller's kind, `l8s.io/caller-kind`; without it, no sandbox starts, and each call fails after a minute with agent-sandbox's reason.

2. Turn tools on, with the tags whose data the code runner may receive; without tags, it serves public keys only. A cluster admin who applies the chart's cluster-scoped objects for a namespace admin, as [above](#give-each-person-a-key), does so again with these values, since the sandboxes' namespace, `lemonade-sandboxes`, is among them:

   ```bash
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set tools.enabled=true --set "tools.codeRunner.approvedFor={finance}"
   kubectl -n lemonade get tools
   ```

   `get tools` shows each Tool's tags and whether it's ready; `kubectl -n lemonade describe tool code-runner` says whom it serves, or why control refuses it. A Tool's tags can't change: to change the code runner's, run `kubectl -n lemonade delete tool code-runner`, then upgrade with the new ones.

3. Connect an app to `https://<the host's IP address>:13308/mcp` with a person's key, trusting `l8s-ca.pem` as for chat. The code runner's tool is `code-runner_run`.
   - **Claude Code:** with `NODE_EXTRA_CA_CERTS=l8s-ca.pem` and the key in `L8S_KEY` in its environment, run the command below. The single quotes keep `${L8S_KEY}` for Claude Code to fill in when it connects, so its configuration holds no key; `claude mcp list` then shows the server as connected, as Claude Code 2.1.316 did. Claude Code leaves credential variables such as `ANTHROPIC_AUTH_TOKEN` empty in an MCP server's headers, as its documentation says: with the same key in both, `${ANTHROPIC_AUTH_TOKEN}` got a 401 and `${L8S_KEY}` connected. So in a Coder workspace, copy the key first: `export L8S_KEY="$ANTHROPIC_AUTH_TOKEN"`.

     ```bash
     claude mcp add-json -s user l8s '{"type":"http","url":"https://<address>:13308/mcp","headers":{"Authorization":"Bearer ${L8S_KEY}"}}'
     ```

   - **Open WebUI,** 0.6.31 or newer: in Settings, Admin, Integrations, under External Tool Servers, add a connection of type MCP (Streamable HTTP), with the URL, and Bearer auth with the key. The connection holds one key for everyone who uses it, so everyone works at its tags: give it to only the people cleared for them, with the connection's access control.

4. To let public keys read documentation, list the sites the docs fetcher may read. With no sites, the default, there's no docs fetcher, and nothing reaches the internet for it. A name, such as `kubernetes.io`, matches that host alone, and `*.kubernetes.io` every name under it. Save this as `docs-fetch.yaml`:

   ```yaml
   tools:
     docsFetch:
       image: l8s-docs-fetch:dev
       hosts: [kubernetes.io, helm.sh, docs.github.com]
   ```

   Build the docs fetcher's image and load it as you did the gateway's, then upgrade. In Rancher Desktop, build it with `nerdctl --namespace k8s.io build -t l8s-docs-fetch:dev deploy/docs-fetch`, as [Run it on Windows](#run-it-on-windows) builds the gateway's.

   ```bash
   docker build -t l8s-docs-fetch:dev deploy/docs-fetch
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values -f docs-fetch.yaml
   ```

   Its tool is `docs-fetch_fetch`, and its description names the listed sites, so a model knows where it may look. It returns a page as Markdown, 5,000 characters at a time. It fetches over HTTPS only, through a proxy that connects only to the listed hosts, and keys with tags neither list nor call it. It honors each site's robots.txt, so a page that a site's robots.txt disallows comes back as an error. On kubernetes.io and helm.sh, the Markdown keeps no links, so a model reaches another page only by a URL it already knows, or through the tool's `raw` argument, which returns the page's HTML. It searches nothing itself, but docs.github.com's own search answers a fetch, in JSON, such as `https://docs.github.com/api/search/v1?query=workflow%20syntax&version=free-pro-team@latest&language=en&client_name=lemonnetes`; kubernetes.io's and helm.sh's search run in the browser, so a fetch of them finds nothing.

To add a tool of your own, run its MCP server, in MCP's streamable HTTP, as a Deployment and Service in the gateway's namespace, with `l8s.io/tool-server: "true"` on its pods, so agentgateway reaches them, and a NetworkPolicy of its own for what else it reaches. Then declare it:

```yaml
apiVersion: l8s.io/v1alpha1
kind: Tool
metadata: {name: notes}
spec:
  server: {service: {name: notes}, port: 8000, path: /mcp}
  capabilities: {internet: false, credential: false, sideEffects: false}
  approvedFor: [finance]
  isolation: perCall
  approval: never
```

Its tools appear as `notes_<tool>`. An optional `descriptions`, by the server's name for each tool, replaces the description the server gives it, and can change in place. A tool with `internet: true` serves public keys only, whatever its tags. Until they're built, control refuses an `approval` other than `never`, and `isolation: perLabel` for a tool without `internet: true`.

## Run it without the gateway

With `--set gateway.enabled=false`, at install or in an upgrade, Lemonade's own Service takes port 13308, apps reach it through a port-forward with Lemonade's `api-key`, and nothing reaches it from other computers, unless you forward the port over SSH there too, as `ssh -N -L 13308:localhost:13308 <you>@<host>` does. Every app shares the one key, and every conversation the engines:

```bash
kubectl -n lemonade port-forward svc/lemonade 13308 >/dev/null &
export OPENAI_BASE_URL=http://localhost:13308/v1
export OPENAI_API_KEY=$(kubectl -n lemonade get secret lemonade-api-key -o jsonpath='{.data.api-key}' | base64 -d)
```

The port-forward follows one pod, so start it again after an upgrade or restart.

## Issue new keys

Without the gateway, apps use the `api-key` in the `lemonade-api-key` Secret; with it, only the gateway does, and people use keys from `l8s session create`. The `admin-api-key` beside it can also change Lemonade's settings, so keep it to yourself; `kubectl -n lemonade exec deploy/lemonade -- lemonade ...` uses it from inside the pod. To replace both keys:

```bash
kubectl -n lemonade delete secret lemonade-api-key
helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values
kubectl -n lemonade rollout restart deploy/lemonade
```

The old keys stop working once the pod restarts. With the gateway, also run `kubectl -n lemonade rollout restart deploy/lemonade-gateway`, which reads the key when it starts; until then, apps get `engine_misconfigured`. With a Secret of your own, replace its keys, then run only the restarts.

## Collect its metrics

Lemonade serves Prometheus metrics at `/metrics`: requests, tokens, time to first token, throughput, and which models are loaded, with llama.cpp's own metrics for each loaded model. Reading them takes the `api-key`, so Prometheus then holds a key that can also call the API. The Prometheus Operator also copies the key into the configuration Secret it generates in Prometheus's namespace, so anyone who can read Secrets there can call the API too. The CPU and memory figures, `lemonade_cpu_usage_percent` and `lemonade_memory_used_gb`, are the host's, not the pod's.

The pod's NetworkPolicy keeps Prometheus out. NetworkPolicies combine, so first admit Prometheus with one of your own. This one admits the Prometheus pods in the `monitoring` namespace; change the selectors to match yours. It opens Lemonade's whole port to them, not only `/metrics`, because a NetworkPolicy can't tell paths apart:

```bash
kubectl -n lemonade apply -f - <<'EOF'
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: lemonade-metrics
spec:
  podSelector:
    matchLabels:
      app.kubernetes.io/name: l8s
      app.kubernetes.io/instance: lemonade
      app.kubernetes.io/component: lemonade
  policyTypes:
    - Ingress
  ingress:
    - from:
        - namespaceSelector:
            matchLabels:
              kubernetes.io/metadata.name: monitoring
          podSelector:
            matchLabels:
              app.kubernetes.io/name: prometheus
      ports:
        - port: 13305
          protocol: TCP
EOF
```

With the Prometheus Operator, as in kube-prometheus-stack, the chart can then create a PodMonitor that sends the key. By default, kube-prometheus-stack picks up only monitors labeled `release=<its release name>`. For a release named kube-prometheus-stack:

```bash
helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set metrics.podMonitor.enabled=true --set metrics.podMonitor.labels.release=kube-prometheus-stack
```

Prometheus's Targets page then lists `podMonitor/lemonade/lemonade/0` as up, and the query `lemonade_server_up` returns 1.

Turn the monitor off with `--set metrics.podMonitor.enabled=false`, in an upgrade, before you remove the Prometheus Operator's CRDs; otherwise every later upgrade and rollback fails. If the CRDs are already gone, apply the PodMonitor CRD again, then upgrade with the monitor off.

Without the Prometheus Operator, admit your scraper with a NetworkPolicy like this one, and scrape `lemonade.lemonade.svc:13308` with the `api-key` as its bearer token; with the gateway, which takes that Service, scrape `lemonade-lemonade.lemonade.svc:13305`.

## Uninstall

`helm -n lemonade uninstall lemonade` removes Lemonnetes and its keys but keeps the models' volume, so a reinstall doesn't download them again. `kubectl -n lemonade delete pvc lemonade-models` removes the volume, and `kubectl -n lemonade delete networkpolicy lemonade-metrics` removes the policy that admits Prometheus, if you made it. Helm doesn't remove its hooks' objects either: the download Job, its ConfigMap and NetworkPolicy, and the ServiceAccount, Role, RoleBinding, and NetworkPolicy of the Jobs that stop and start Lemonade. `kubectl -n lemonade delete job,configmap,networkpolicy,serviceaccount,role,rolebinding -l 'app.kubernetes.io/component in (download,scale)'` removes them. With the gateway, the custom resource definitions, and the Users and keys made from them, stay; `kubectl delete -f deploy/chart/lemonnetes/crds/` removes them all. The certificate apps trust stays too, so they keep working after a reinstall: with cert-manager, the install's CA, which `kubectl -n lemonade delete secret lemonade-gateway-ca` removes; without it, the chart's own certificate, which `kubectl -n lemonade delete secret lemonade-gateway-tls` removes. With tools, the uninstall removes the sandboxes' namespace; agent-sandbox stays, and `kubectl delete -f agent-sandbox.yaml` removes it. K3s has its own [uninstall script](https://docs.k3s.io/installation/uninstall), which also deletes every volume on K3s's default storage, the models' included.

## Troubleshooting

**An app gets an error from the gateway.** Its `error.code` says why; on `/v1/messages`, the error is in Anthropic's shape, and its `error.message` starts with the code. A code that isn't below is Lemonade's own, passed on as it came, such as `model_load_error`:

| Status | Codes | What to do |
| --- | --- | --- |
| 401 | `invalid_api_key` | Send the key as `Authorization: Bearer <key>` or `x-api-key: <key>`. A missing, closed, or expired key, or one whose User was deleted, gets only this; the gateway's log has the reason. Issue a new key |
| 403 | `no_deployment_for_label`, `label_exceeds_clearance` | No engine serves that model for the key's exact tags, or the key's tags now exceed the User's clearance; add an engine, or issue a key with the right tags |
| 403 | `unknown_deployment`, `deployment_serves_other_label`, `deployment_serves_other_model`, `request_cut` | The engine was deleted, replaced, or given other tags before or while the request ran, as an upgrade that changes `engines` does; an answer that isn't streamed is then withheld. Send the request again |
| 400 | `operator_field`, `stored_state`, `unsupported_input`, `missing_model`, `invalid_model`, `invalid_json`, `invalid_body`, `duplicate_field`, `too_many_fields` | Fix the field the message names; a body has each field once, and at most 128 |
| 400 | `field_not_served`, `invalid_form` | On `/v1/embeddings`, `/v1/rerank`, `/v1/audio/transcriptions`, `/v1/audio/speech`, and `/v1/images/generations`, send only the fields the message lists for the route. Send speech to text as a `multipart/form-data` form with the audio uploaded as its `file` |
| 400 | `field_out_of_range` | Ask for one image a request, of a size the message lists, in 1 to 50 steps, or send at most 4,096 characters to speak at once, each field as the number or text it is |
| 400 | `prompt_control` | Take `sd_cpp_extra_args` out of the image's prompt: it would set stable-diffusion.cpp's settings past the gateway's bounds |
| 400 | `system_role` | On `/v1/messages`, put system text in the top-level `system` field, not in a `messages` entry; Claude Code does this itself when it retries |
| 404 | `route_not_served` | The gateway doesn't serve that path; the message lists the paths it does |
| 405 | `method_not_allowed` | Send `/v1/models` as GET, `/mcp` as POST or DELETE, and the other paths as POST |
| 408, 413 | `body_timeout`, `body_too_large` | Send the body within 30 seconds, and under 16 MiB |
| 429 | `engine_busy` | The engine has `engineParallel` requests running and 32 waiting, or one waited 30 seconds; retry after the `Retry-After` seconds |
| 503 | `gateway_busy` | The gateway is reading 128 MiB of request bodies at once; retry shortly |
| 502 | `engine_unreachable`, `engine_timeout`, `engine_answer_truncated` | Lemonade stopped or hung; `kubectl -n lemonade logs deploy/lemonade` shows why. `engine_answer_truncated` also means an answer that isn't streamed passed 8 MiB, such as long speech as `wav`; ask for `mp3`, or less at once |
| 502 | `engine_misconfigured` | Lemonade refused the gateway's key or didn't know the engine: restart the gateway after replacing Lemonade's keys, and check `kubectl -n lemonade logs deploy/lemonade-gateway` |
| 503 | `deployment_not_ready`, `node_not_ready`, `not_ready`, `unavailable` | The engine or the gateway is starting or stopped; `kubectl -n lemonade get modeldeployments` shows each engine's `Ready` and why |
| 200 on `/mcp` | `unknown_tool`, `tool_serves_other_label`, `internet_tool_public_only` | A refused tool call comes back as a JSON-RPC error whose message starts with the code: the Tool doesn't exist or control refuses it, it isn't approved for one of the key's tags, or it reaches the internet and the key has tags. `kubectl -n lemonade get tools` shows each Tool's tags |
| 400 on `/mcp` | `batch_not_served`, `method_not_served`, `invalid_message` | Send one JSON-RPC message per request, of the methods the message lists |
| 404, 503 on `/mcp` | `tools_not_enabled`, `no_tools` | Turn tools on, as [Give keys shared tools](#give-keys-shared-tools) shows; or no Tool is served yet, which `kubectl -n lemonade get tools` shows |
| 429 on `/mcp` | `too_many_tool_calls` | The key has 2 tool calls running; retry after the `Retry-After` seconds |
| 403, 404 on `/mcp` | `session_of_another_key`, `session_not_found` | An MCP session belongs to the key that began it, and the gateway forgets one after 30 minutes unused or a restart; begin a new session |
| 502 on `/mcp` | `tools_unreachable`, `tools_timeout` | agentgateway didn't answer; `kubectl -n lemonade logs deploy/lemonade-agentgateway` shows why |
| 500 | `unknown_request`, `request_not_unstarted`, `request_not_started` | The gateway lost track of the request, which is a bug: retry, then report it with `kubectl -n lemonade logs deploy/lemonade-gateway` |

**Apps fail with an expired certificate.** The chart's own certificate lasts 825 days, and only an install or upgrade from its day 795 on replaces it; a rollback reapplies the old one. Check its dates as step 3 of [Give each person a key](#give-each-person-a-key) shows, upgrade with `helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values`, and give apps the new certificate, as step 6 does.

**The pod stays Pending.** `kubectl -n lemonade describe pod` shows why. `Insufficient amd.com/gpu` means no device plugin offers the GPU: check that it runs, with `kubectl -n kube-system get pods`, and that the node offers it, with `kubectl get node -o jsonpath='{.items[0].status.allocatable}'`.

**An install, upgrade, or rollback fails on a hook, and Lemonade stays stopped.** `kubectl -n lemonade logs job/lemonade-download` says why: a declared model didn't import, its files didn't download or differ from their pins, or an engine build didn't install. A model whose checkpoint, source, or recipe changed under the same name doesn't import, and neither does one whose recipe needs a device the Job doesn't have, such as `flm` without an NPU. The Job tries a failure other than a pin twice more, and Helm waits for it up to its `--timeout`, 5 minutes by default. Fix the values and upgrade again, or return to the revision before with `helm -n lemonade rollback lemonade`, which downloads its models and starts Lemonade; [Declare models](#declare-models) says what to do for each failure. A failed `lemonade-stop` Job's log says why Lemonade didn't stop.

**Lemonade says it's in offline mode.** It serves only declared models, and refuses `lemonade pull`. Declare the model, as [Declare models](#declare-models) shows.

**`helm install --wait` fails with "PVC is not Bound".** Install without `--wait`, `--rollback-on-failure`, or `--atomic`: on storage that binds a volume once a pod first uses it, as K3s's and kind's default storage does, that pod is the download Job, which Helm starts only after it stops waiting, so finish with `helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values`.

**`helm install` stops with "Set deviceGroups".** The pod needs the host groups that may open the GPU's device files. Pass `--set "deviceGroups={$(getent group render | cut -d: -f3)}"`.

**`helm install` or `helm upgrade` stops with "chart requires kubeVersion".** Lemonnetes needs Kubernetes 1.35 or newer, and `kubectl version` shows what the cluster runs. Upgrade the cluster first. For K3s, run its install script again with a newer `INSTALL_K3S_VERSION`, as in the README's step 1, one minor version at a time.

**The download Job fails with "Couldn't resolve host name".** Pods can't resolve names, even if the host can. Check with `kubectl run dns-check --rm -i --restart=Never --image=busybox:1.37 -- nslookup huggingface.co`. On networks where some of the host's DNS servers don't answer, point K3s at one that does (`resolvectl status` shows which one the host uses):

```bash
echo "nameserver <a DNS server that answers>" | sudo tee /etc/rancher/k3s/resolv.conf
echo "resolv-conf: /etc/rancher/k3s/resolv.conf" | sudo tee -a /etc/rancher/k3s/config.yaml
sudo systemctl restart k3s
kubectl -n kube-system rollout restart deploy/coredns
```

**The port-forward fails.** Another program on the host holds port 13308. Forward another local port, such as `kubectl -n lemonade port-forward svc/lemonade 13309:13308`, and use it in the URL.

**Apps get "connection refused" after an upgrade or restart.** The port-forward ended with the old pod. Start it again.

**A small model takes most of the GPU's memory.** Lemonade sizes the context automatically. On a Strix Halo, Qwen3-4B-Instruct-2507 got a 262,144-token context and took about 39 GiB; with `--ctx-size 8192` it took under 4 GiB:

```bash
kubectl -n lemonade exec deploy/lemonade -- lemonade load Qwen3-4B-Instruct-2507 --ctx-size 8192
```

To make that the default for every model, set `settings.ctx_size=8192` in an upgrade.

**The pod restarts when it loads a model.** If `kubectl -n lemonade describe pods` shows `Reason: OOMKilled` under `Last State`, Lemonade picked a context that doesn't fit. It sizes the context from the host's memory, which ignores the pod's memory limit, and the limit of a node that runs in a container, such as minikube's. Set a context small enough to fit, such as `--set settings.ctx_size=8192`, in an upgrade.

**A model runs on the CPU, though the host has a GPU.** With `backend=auto`, Lemonade picks the best llama.cpp build already on the volume, and the download Job installs one only when there's none. So once only the CPU build is there, `auto` keeps using it. Set the backend you want, and give the pod the GPU again if you ran it on the CPU only: `--set backend=vulkan --set "devices.amd\.com/gpu=1"`, in an upgrade.

**After a reboot, a Lemonade pod shows `UnexpectedAdmissionError`.** The kubelet admitted it before AMD's device plugin offered the GPU again. The Deployment replaces it with a pod that runs; `kubectl -n lemonade delete pod --field-selector=status.phase=Failed` removes the failed one.

**The GPU's memory stays taken after `sudo systemctl stop k3s`.** Stopping K3s leaves its pods running, Lemonade's engines included. `sudo /usr/local/bin/k3s-killall.sh` stops them, and keeps the cluster's data.

**`kubectl` says K3s's certificate has expired.** K3s's certificates last a year, and K3s renews them only when it starts within 120 days of their end. `sudo systemctl restart k3s` renews them, so restart K3s at least once in that window each year.

**The host's disk fills up.** On K3s, the volume lives on the host's disk, under `/var/lib/rancher/k3s/storage` by default, and its size isn't enforced. Remove models you don't need from `models` and upgrade, or install K3s with `--default-local-storage-path` pointing at a larger disk.

## Questions

**How safe is it?** Without the gateway, only its host can reach it, every request but Lemonade's liveness check needs the API key, and that key can't change Lemonade's settings, though with the Lemonade release the chart pins, it can still load and delete models, read Lemonade's log, its slots, and the latest request's token counts, and erase slots. Lemonade runs offline, and its pod reaches nothing: only the download Job reaches the internet, and, if you list hosts for it, the docs fetcher's proxy, only to those hosts. The pod runs without root, privileges, or a writable root filesystem. There's no TLS, everyone shares one key, and until llama.cpp's fix for [issue 27148](https://github.com/ggml-org/llama.cpp/issues/27148) ships in a Lemonade release, its cache can carry one conversation's content into another. With the gateway, [security.md](../security.md) states what Lemonnetes protects, and what it doesn't.

**Does it run on Windows?** Yes, on the CPU, in Rancher Desktop, as [Run it on Windows](#run-it-on-windows) shows.

**Does it work with other GPUs, or with NPUs?** The chart requests any device a device plugin offers, through `devices`, but only AMD's GPU device plugin on a Strix Halo has been tested. NPUs are planned.

**Why Kubernetes instead of Lemonade on its own?** Without the gateway, Lemonnetes gives apps on one host, and on other computers through SSH, one Lemonade server with an API key, managed by Kubernetes. For one person on one host, Lemonade on its own does that with fewer steps. With the gateway, it adds HTTPS, a key per person, and an engine per set of data tags, and Kubernetes is the base for what's planned, such as more hosts behind one URL.

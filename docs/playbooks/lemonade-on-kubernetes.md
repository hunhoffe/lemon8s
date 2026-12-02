# Run Lemonade on Kubernetes

lemon8s runs Lemonade's server on Kubernetes, on one host. Install it with the README's [Try it](../../README.md#try-it) steps.

## How it compares with Lemonade on its own

Both run the same Lemonade server. lemon8s runs it in a locked-down pod, keeps its files on a Kubernetes volume, and requires an API key.

Lemonade on its own, installed from its Linux package:

```mermaid
flowchart TB
  apps["Apps on the host"] -->|"localhost:13305, no key unless you set one"| lemond["lemond, a systemd service run as the lemonade user"]
  lemond --- files[("Models, backends, and config in /var/lib/lemonade and /var/cache/lemonade")]
  lemond --- gpu["GPU"]
```

lemon8s today, on K3s:

```mermaid
flowchart TB
  apps["Apps on the host"] -->|"kubectl port-forward svc/lemonade 13308, API key required"| pod["Pod with Lemonade's own image: non-root, read-only root filesystem, no capabilities"]
  policy["NetworkPolicy: nothing but the host reaches the pod"] -.- pod
  volume[("Volume lemonade-models: models, backends, and config")] --- pod
  secret["Secret: an API key for apps and a separate admin key"] --- pod
  plugin["AMD's GPU device plugin"] -->|"amd.com/gpu"| pod
  pod --- gpu["GPU"]
```

## Run it on Windows

On Windows, lemon8s runs on the CPU in [Rancher Desktop](https://rancherdesktop.io), which runs K3s in WSL2 and comes with kubectl and Helm:

1. Install [Rancher Desktop](https://docs.rancherdesktop.io/getting-started/installation/), which needs Windows 11 or Windows Server 2025, with WSL installed first. When it first starts, keep Kubernetes enabled and choose containerd as the container engine.
2. In Git Bash, which comes with Git for Windows, follow the README's steps 2 and 3, but install lemon8s with no devices and Lemonade's CPU backend:

   ```bash
   helm install lemonade deploy/chart/lemon8s --namespace lemonade --set devices=null --set backend=cpu
   ```

The GPU, which WSL2 offers only as `/dev/dxg`, doesn't work there yet, and WSL2 doesn't offer the NPU.

## Change a setting

[values.yaml](../../deploy/chart/lemon8s/values.yaml) lists the settings. Change one with an upgrade, which keeps your other settings and takes the chart's new defaults, then start the port-forward again, because it follows one pod and the pod restarts:

```bash
helm -n lemonade upgrade lemonade deploy/chart/lemon8s --reset-then-reuse-values --set backend=rocm
```

Other settings work the same way:

- **Run on the CPU only:** `--set "devices.amd\.com/gpu=0" --set backend=cpu`. To give the pod the GPU again: `--set "devices.amd\.com/gpu=1" --set backend=auto`.
- **Another device instead of the GPU:** a device you add joins the default `amd.com/gpu` entry rather than replacing it, so set that entry to 0. For a device named `example.com/npu`: `--set "devices.amd\.com/gpu=0" --set "devices.example\.com/npu=1"`, with the dots in each name escaped. A count of 0 leaves a device out, and later upgrades keep it.
- **Another Service port:** `--set service.port=13310`, then forward that port instead of 13308. To change only the port on the host, forward another local port instead, as Troubleshooting shows.
- **Any of Lemonade's settings,** by its name in Lemonade's `config.json`, such as `--set settings.ctx_size=8192`; for the llama.cpp backend, use `backend`. A setting changed through Lemonade itself takes precedence over the chart's.
- **CPU and memory for the pod,** on a host it shares: `--set resources.requests.cpu=2 --set resources.requests.memory=8Gi`.
- **Which node it runs on,** in a cluster with more than one: `nodeSelector`, `tolerations`, and `affinity`. On K3s's default storage, set them at install, because the volume stays on the node where the pod first ran.
- **Keys from a Secret of your own,** with two different, non-empty keys, `api-key` and `admin-api-key`: `--set apiKey.existingSecret=<name>`.

The volume's size and storage class are set at install, and an upgrade can't change them.

## Declare models

List llama.cpp GGUF models in a values file, with the SHA-256 of every file each one loads. Before Lemonade starts, the pod downloads the models it doesn't have yet. It then checks that each role's files are exactly the ones pinned, and that each matches its pin. Lemonade then serves each model under its name:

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
helm -n lemonade upgrade lemonade deploy/chart/lemon8s --reset-then-reuse-values -f models.yaml --wait --timeout 30m
```

- **First install:** the download happens while the pod shows `Init:0/1`, so add `--wait`, and give a large model a `--timeout` longer than Helm's default of 5 minutes.
- **Fields:** `recipe`, `checkpoints`, `labels`, `recipeOptions`, and `source` mean what they mean in Lemonade's [custom models](https://github.com/lemonade-sdk/lemonade/blob/main/docs/guide/configuration/custom-models.md). `recipe` must be `llamacpp`, since only GGUF files are checked. A vision model adds an `mmproj` role beside `main`.
- **Pins:** each file is named by its path in the repository. Pin every file a role loads, including each shard of a split GGUF: the pod refuses a role whose files differ from the list.
  - A file's pin is the SHA-256 Hugging Face lists as its `lfs.oid`, as in `curl -s "https://huggingface.co/api/models/unsloth/Qwen3-0.6B-GGUF/tree/main?recursive=true"`.
  - A file with no `lfs` entry isn't in LFS, so pin it with `sha256sum` on a downloaded copy.
  - Quote each pin, so that YAML reads it as text.
- **Cost of the check:** files are checked each time the pod starts. Hashing runs at about 1.9 GB/s on a Strix Halo, so a 20 GB model adds about 10 seconds. That's on local NVMe; network storage takes longer.
- **The check runs when the pod starts,** not when Lemonade's container restarts inside it, as after an OOM kill. Until the pod is replaced, anyone with the API key can pull a model again, including a declared one. To check the files again, replace the pod: `kubectl -n lemonade rollout restart deploy/lemonade`.
- **A file that differs from its pin:** Lemonade doesn't start, and `kubectl -n lemonade logs deploy/lemonade -c models` shows the file's `FAILED` line. Hugging Face's copy may have changed since you took the pin, and Lemonade can't download an older revision. Check the pin, or download the model again:
  1. Remove it from `models` and upgrade.
  2. Run `kubectl -n lemonade exec deploy/lemonade -- lemonade delete user.<name>`.
  3. Add it back.
- **A changed checkpoint, source, or recipe under the same name** makes the import fail. Lemonade keeps a model's definition. Give the changed model a new name, or delete the old one as above.
- **Removing a model** from `models` leaves it on the volume until `kubectl -n lemonade exec deploy/lemonade -- lemonade delete user.<name>`.
- **Updates:**
  - Declared models never update themselves. Don't update them with `lemonade pull` or `lemonade update-models`, which can move them to newer files that no longer match their pins.
  - Lemonade's `auto_check_model_updates`, on by default, asks Hugging Face at every start whether updates exist, and only reports them. `--set settings.auto_check_model_updates=false` stops it.

## Reach it from another computer

Forward the port over SSH, then use the same URL, key, and model name there:

```bash
ssh -N -L 13308:localhost:13308 <you>@<host>
```

## Issue new keys

Apps use the `api-key` in the `lemonade-api-key` Secret. The `admin-api-key` beside it can also change Lemonade's settings, so keep it to yourself; `kubectl -n lemonade exec deploy/lemonade -- lemonade ...` uses it from inside the pod. To replace both keys:

```bash
kubectl -n lemonade delete secret lemonade-api-key
helm -n lemonade upgrade lemonade deploy/chart/lemon8s --reset-then-reuse-values
kubectl -n lemonade rollout restart deploy/lemonade
```

The old keys stop working once the pod restarts. With a Secret of your own, replace its keys, then run only the last command.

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
      app.kubernetes.io/name: lemon8s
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
helm -n lemonade upgrade lemonade deploy/chart/lemon8s --reset-then-reuse-values --set metrics.podMonitor.enabled=true --set metrics.podMonitor.labels.release=kube-prometheus-stack
```

Prometheus's Targets page then lists `podMonitor/lemonade/lemonade/0` as up, and the query `lemonade_server_up` returns 1.

To see them in Grafana, add the [lemon8s dashboard](grafana-dashboard.md).

Turn the monitor off with `--set metrics.podMonitor.enabled=false`, in an upgrade, before you remove the Prometheus Operator's CRDs; otherwise every later upgrade and rollback fails. If the CRDs are already gone, apply the PodMonitor CRD again, then upgrade with the monitor off.

Without the Prometheus Operator, admit your scraper with a NetworkPolicy like this one, and scrape `lemonade.lemonade.svc:13308` with the `api-key` as its bearer token.

## Restrict its outbound traffic

By default the pod can open connections anywhere: to Hugging Face and GitHub, which it downloads models and llama.cpp builds from, but also to the Kubernetes API, other pods, and your local network. Anyone with the `api-key` can make Lemonade download things, so limit it to the cluster's DNS and HTTPS on public addresses:

```bash
helm -n lemonade upgrade lemonade deploy/chart/lemon8s --reset-then-reuse-values --set networkPolicy.egress.restrict=true
```

This needs a network plugin that enforces egress policy, as K3s's does, and DNS pods labeled `k8s-app=kube-dns`, as K3s, kind, minikube, k0s, RKE2, and kubeadm label CoreDNS. It blocks private addresses, so a proxy or mirror on your network needs a rule of its own in `networkPolicy.egress.extraRules`, as in this values file for a proxy at 192.168.1.10:3128:

```yaml
networkPolicy:
  egress:
    restrict: true
    extraRules:
      - to:
          - ipBlock:
              cidr: 192.168.1.10/32
        ports:
          - port: 3128
            protocol: TCP
```

If `lemonade load` then fails with "Couldn't resolve host name", the cluster's DNS pods have another label, or a node-local DNS cache answers on a private address: admit it the same way, through `extraRules`.

## Uninstall

`helm -n lemonade uninstall lemonade` removes lemon8s and its keys but keeps the models' volume, so a reinstall doesn't download them again. `kubectl -n lemonade delete pvc lemonade-models` removes the volume, and `kubectl -n lemonade delete networkpolicy lemonade-metrics` removes the policy that admits Prometheus, if you made it. K3s has its own [uninstall script](https://docs.k3s.io/installation/uninstall).

## Troubleshooting

**The pod stays Pending.** `kubectl -n lemonade describe pod` shows why. `Insufficient amd.com/gpu` means no device plugin offers the GPU: check that it runs, with `kubectl -n kube-system get pods`, and that the node offers it, with `kubectl get node -o jsonpath='{.items[0].status.allocatable}'`.

**The pod stays in `Init:Error` or `Init:CrashLoopBackOff`.** A declared model didn't import, or its files didn't download or differ from their pins. A model whose checkpoint, source, or recipe changed under the same name doesn't import. `kubectl -n lemonade logs deploy/lemonade -c models` shows which, and [Declare models](#declare-models) says what to do.

**`helm install` stops with "Set deviceGroups".** The pod needs the host groups that may open the GPU's device files. Pass `--set "deviceGroups={$(getent group render | cut -d: -f3)}"`.

**`helm install` or `helm upgrade` stops with "chart requires kubeVersion".** lemon8s needs Kubernetes 1.35 or newer, and `kubectl version` shows what the cluster runs. Upgrade the cluster first. For K3s, run its install script again with a newer `INSTALL_K3S_VERSION`, as in the README's step 1, one minor version at a time.

**`lemonade load` fails with "Couldn't resolve host name".** The pod can't resolve names, even if the host can. Check with `kubectl -n lemonade exec deploy/lemonade -- getent hosts huggingface.co`. On networks where some of the host's DNS servers don't answer, point K3s at one that does (`resolvectl status` shows which one the host uses):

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
kubectl -n lemonade exec deploy/lemonade -- lemonade load Qwen3-4B-Instruct-2507-GGUF --ctx-size 8192
```

To make that the default for every model, set `settings.ctx_size=8192` in an upgrade.

**The pod restarts when it loads a model.** If `kubectl -n lemonade describe pods` shows `Reason: OOMKilled` under `Last State`, Lemonade picked a context that doesn't fit. It sizes the context from the host's memory, which ignores the pod's memory limit, and the limit of a node that runs in a container, such as minikube's. Set a context small enough to fit, such as `--set settings.ctx_size=8192`, in an upgrade.

**A model runs on the CPU, though the host has a GPU.** With `backend=auto`, Lemonade picks the best llama.cpp build already on the volume, and downloads one only when there's none. So once only the CPU build is there, `auto` keeps using it. Set the backend you want, and give the pod the GPU again if you ran it on the CPU only: `--set backend=vulkan --set "devices.amd\.com/gpu=1"`, in an upgrade.

**The host's disk fills up.** On K3s, the volume lives on the host's disk, under `/var/lib/rancher/k3s/storage` by default, and its size isn't enforced. Delete models you don't need with `kubectl -n lemonade exec deploy/lemonade -- lemonade delete <model>`, or install K3s with `--default-local-storage-path` pointing at a larger disk.

## Questions

**How safe is it?** Only its host can reach it, every request but Lemonade's liveness check needs the API key, and that key can't change Lemonade's settings, though with the Lemonade release the chart pins, it can still download, load, and delete models, install backends, and pass its own llama.cpp arguments. The pod runs without root, privileges, or a writable root filesystem. There's no TLS yet, everyone shares one key, and until llama.cpp's fix for [issue 27148](https://github.com/ggml-org/llama.cpp/issues/27148) ships in a Lemonade release, its cache can carry one conversation's content into another.

**Does it run on Windows?** Yes, on the CPU, in Rancher Desktop, as [Run it on Windows](#run-it-on-windows) shows.

**Does it work with other GPUs, or with NPUs?** The chart requests any device a device plugin offers, through `devices`, but only AMD's GPU device plugin on a Strix Halo has been tested. NPUs are planned.

**Why Kubernetes instead of Lemonade on its own?** Today lemon8s gives apps on one host, and on other computers through SSH, one Lemonade server with an API key, managed by Kubernetes. For one person on one host, Lemonade on its own does that with fewer steps. Kubernetes is the base for what's planned: data tags and more hosts behind one URL.

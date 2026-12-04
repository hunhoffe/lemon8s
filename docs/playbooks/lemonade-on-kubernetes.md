# Run Lemonade on Kubernetes

After the README's [Try it](../../README.md#try-it) steps, this playbook covers settings, keys, running without the gateway, metrics, and uninstalling. Other tasks:

- [Serve models](models.md): declare models, the Lemonade features that work, and engine sizes.
- [Run it on several hosts](several-hosts.md).
- [Give keys shared tools](shared-tools.md): the code runner and the docs fetcher.
- [Run it on other distributions and Windows](other-distributions.md).
- [Connect apps to the gateway](connect-apps.md), [Host agents with Coder](agents-with-coder.md), and [Watch the hosts on a dashboard](dashboards.md).
- [Troubleshooting and questions](troubleshooting.md).

## Requirements

- **Linux:** an AMD GPU, `curl`, and Helm; `l8s install` installs K3s and AMD's GPU device plugin. The host's `kernel.yama.ptrace_scope` must be 1 or more, as on Ubuntu by default, so an engine can't read another engine's memory through ptrace: `l8s install` stops at 0, and on a kernel without Yama, Lemonade starts with a warning in its log.
- **Windows:** [Rancher Desktop](https://docs.rancherdesktop.io/getting-started/installation/), which needs Windows 11 or Windows Server 2025, with WSL installed first, and comes with Helm; when it first starts, choose containerd as the container engine. WSL2 offers the GPU only as `/dev/dxg`, which doesn't work in pods yet, and doesn't offer the NPU, so engines run on the CPU.
- **Port 13308:** Lemonnetes uses it, so a Lemonade already running on the host can keep its 13305. The two then share the GPU's memory, with nothing dividing it, so either can take memory the other needs.
- **Other distributions:** see [Run it on other distributions and Windows](other-distributions.md).

## Point kubectl and Helm at the cluster

On Linux, `l8s install` keeps K3s's kubeconfig in l8s's directory; point kubectl and Helm at it, as these playbooks expect. On [Windows](other-distributions.md#windows), they need nothing more.

```bash
export KUBECONFIG=${XDG_CONFIG_HOME:-$HOME/.config}/l8s/kubeconfig
```

## How it compares with Lemonade on its own

Both run the same Lemonade server. Lemonade's Linux package runs it as `lemond`, a systemd service, at `localhost:13305` with no key by default, with its files in `/var/lib/lemonade` and `/var/cache/lemonade`. Lemonnetes, on K3s:

```mermaid
flowchart TB
  apps["Apps on any computer"] -->|"HTTPS on port 13308, a key per person"| gateway["Gateway: checks the key, routes by its tags"]
  gateway --> pod["Lemonade's own image: non-root, read-only root filesystem, no capabilities"]
  policy["NetworkPolicy: only the gateway gets in, nothing gets out"] -.- pod
  volume[("Volume lemonade-models: models, backends, and config")] --- pod
  job["Download Job: declared models and engine builds, from the internet"] -->|"while Lemonade is stopped"| volume
  secret["Secret: Lemonade's key, for the gateway, and an admin key"] --- pod
  plugin["AMD's GPU device plugin"] -->|"amd.com/gpu"| pod
  pod --- gpu["GPU"]
```

## Change a setting

[values.yaml](../../deploy/chart/lemonnetes/values.yaml) lists the settings. An upgrade changes one, keeps your other settings, and takes the chart's new defaults:

```bash
helm -n lemonade upgrade lemonade oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha --reset-then-reuse-values --set backend=rocm
```

On ROCm, an engine leaves its GPU local memory for the next process on the GPU to read; on Vulkan, the chart's `radv_clear_lds=true` clears it ([security.md](../security.md#threats)).

Other settings, in the same kind of upgrade:

- **Devices,** by resource name, with their dots escaped. A count of 0 leaves one out, and later upgrades keep that. CPU only: `--set "devices.amd\.com/gpu=0" --set backend=cpu`; back on the GPU: `--set "devices.amd\.com/gpu=1" --set backend=auto`. An added device joins the default `amd.com/gpu`, so to replace the GPU, set that to 0: `--set "devices.amd\.com/gpu=0" --set "devices.example\.com/npu=1"`.
- **Another Service port:** `--set service.port=13310`, then use it in the URL. For a port-forward's local port, see [The port-forward fails](troubleshooting.md#problems-and-fixes).
- **Lemonade's settings,** by their names in its `config.json`: `--set settings.ctx_size=8192`; the llama.cpp backend is `backend`. A setting changed through Lemonade wins in its pod but not in the download Job, so set what the Job needs, such as `backend`, in values. [What the chart sets](models.md#what-lemonade-features-work-and-how-to-set-them) lists the settings it refuses or drops.
- **The pod's CPU and memory,** on a shared host: `--set resources.requests.cpu=2 --set resources.requests.memory=8Gi`. A memory limit must leave room for models in the host's memory, as on the CPU, and needs `settings.ctx_size`, or Lemonade sizes the context from the host's memory, past the limit.
- **The node,** in a cluster with more than one: `nodeSelector`, `tolerations`, and `affinity`, which the download Job takes too. On K3s's default storage, set them at install: the volume stays on the node where a pod first used it.
- **Keys from your own Secret,** with two different, non-empty keys, `api-key` and `admin-api-key`: `--set apiKey.existingSecret=<name>`. [GitOps tools](other-distributions.md#gitops-tools) need it.

An upgrade can't change the volume's size or storage class, set at install.

## Give each person a key

The gateway serves HTTPS on port 13308 to any computer that reaches the host. Each person's key carries the tags of data their conversations hold, and reaches only engines that serve exactly those tags. With no `engines` set, the chart makes one engine per chat model in `models`, for keys with no tags, at a `ctxSize` of 4,096.

1. The `l8s` CLI issues the keys, as the README's [Try it](../../README.md#try-it) downloads it. The released chart runs the gateway's image from ghcr.io, pinned by its digest, so every distribution pulls it, with nothing to build or load.

2. Declare engines in a values file, each serving one [declared model](models.md#declare-models) to one set of tags, in place of the default ones:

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

   [Size engines](models.md#size-engines) gives each engine's memory, and how `approvedFor` sets its label.

3. Apply the custom resource definitions, which Helm installs only on a first install, and upgrade:

   ```bash
   helm show crds oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha | kubectl apply --server-side --force-conflicts --field-manager=helm -f -
   helm -n lemonade upgrade lemonade oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha --reset-then-reuse-values -f engines.yaml
   l8s status
   ```

   - **Placement:** Lemonade and its engines run on the cluster's only Node, or on `node` when there are more. One gateway runs per namespace, since control reads every engine there; a second release refuses to install.
   - **Priority:** the gateway and Lemonade share the chart's PriorityClass, `priority`, 100,000 by default, which keeps them on a node short of memory and never preempts other pods. The gateway is Guaranteed. Lemonade requests 512 MiB plus `engineMemoryMiB`, 1,024 by default, per engine, unless `resources` sets a memory request or limit. To make it Guaranteed, set `resources.requests` and `resources.limits` to the same CPU and memory, and set `settings.ctx_size`.
   - **Address:** the gateway's Service is a [LoadBalancer](other-distributions.md#a-loadbalancer). The certificate names `tls.ipAddresses` and `tls.dnsNames`, or with neither, the node's InternalIP and ExternalIP, where K3s's ServiceLB serves it.

   The certificate comes from cert-manager if it's installed, otherwise from the chart. `tls.source`, `cert-manager` or `chart`, fixes the choice; `tls.existingSecret` takes your own `kubernetes.io/tls` Secret with `ca.crt`. When its names or addresses change, apps must trust the new CA or certificate.

   - **The chart's own certificate** is self-signed, with no CA, kept across upgrades and uninstalls in the `lemonade-gateway-tls` Secret, and lasts 825 days. Only an install or upgrade from its day 795 on replaces it, so upgrade between days 795 and 825; a rollback reapplies the old one. These print its expiry and when an upgrade starts replacing it (on macOS, `date -r` in place of `date -d @`):

     ```bash
     kubectl -n lemonade get secret lemonade-gateway-tls -o jsonpath='{.data.tls\.crt}' | base64 -d | openssl x509 -noout -enddate
     date -d @"$(kubectl -n lemonade get secret lemonade-gateway-tls -o jsonpath='{.metadata.annotations.l8s\.io/renew-after}')"
     ```

   - **With cert-manager,** the install's own CA signs it. cert-manager renews it, and the gateway rereads it every 30 seconds, so apps notice only a new CA. This prints the CA's expiry:

     ```bash
     kubectl -n lemonade get secret lemonade-gateway-ca -o jsonpath='{.data.tls\.crt}' | base64 -d | openssl x509 -noout -enddate
     ```

4. Give each person a User with the tags they're cleared for: `l8s user add ana --clearance finance`, which also changes an existing User's clearance. `l8s user list` lists Users; `l8s user remove ana` deletes one and closes all their keys.

5. Issue keys with `l8s key create`, which prints the key once; Lemonnetes keeps only its SHA-256. A key without `--label` reaches the engines for no tags, such as the chart's default ones:

   ```bash
   l8s key create --user ana --label finance --expires 30d
   ```

   Only members of the `l8s:operators` group create keys. `l8s key` impersonates that group, as the user `l8s install` ran as, unless `--as` and `--as-group` say otherwise. A cluster admin may impersonate it, and that right issues keys for any User in any namespace. To let someone issue keys without it, add them to the group in your cluster's authentication.

   The CLI refuses tags outside the User's clearance, and a lifetime past `sessions.maxLifetimeDays`, 30 days by default. `l8s key list` lists keys by ID. `l8s key close` takes an ID, or the key on standard input, which keeps it out of your shell's history: `l8s key close < key.txt`.

6. Give the person their key, the gateway's URL, and the certificate to trust: the CA with cert-manager, otherwise the gateway's own. `l8s env` prints them, in sh's syntax or PowerShell's on Windows, as `OPENAI_API_KEY`, from `L8S_KEY`, `OPENAI_BASE_URL`, and `L8S_CA`, the certificate's saved path. Apps trust it for this URL only, never system-wide. Check the key first:

   ```bash
   eval "$(L8S_KEY=<their key> l8s env)"
   curl --cacert "$L8S_CA" -H "Authorization: Bearer $OPENAI_API_KEY" "$OPENAI_BASE_URL/models"
   ```

   - **Python's OpenAI SDK:** leave Python's certificate bundle and `SSL_CERT_FILE` alone; give the SDK its own client: `OpenAI(base_url="https://<address>:13308/v1", api_key=key, http_client=httpx.Client(verify=ca))`, with `ca` the certificate's path.
   - **Node.js:** `NODE_EXTRA_CA_CERTS`, which `l8s env` sets, adds it to Node's own.
   - **Other apps** take the URL, the key, and a CA file in their settings, as [Connect apps](connect-apps.md) shows for Open WebUI, Continue, and n8n.

   Apps name a model as `models` does, on the routes the [features table](models.md#what-lemonade-features-work-and-how-to-set-them) marks Yes; `/v1/models` lists those an engine serves for the key's tags, and `/mcp` serves [shared tools](shared-tools.md). Every route takes the key as `Authorization: Bearer` or `x-api-key`, as Anthropic's SDKs send it. Every answer names the model as asked.

What the gateway does with each request ([design.md](../design.md#the-gateway) has why):

- **The label header:** every answer to a valid key, refusals included, carries `L8s-Label`, such as `{"version":1,"confidentiality":["finance"],"integrity":"untrusted"}`, as [label.schema.json](../../deploy/chart/lemonnetes/label.schema.json) describes. Answers to a missing or invalid key, or an unserved path, carry none.
- **The prompt cache:** shared within the same tags, never across them, a risk [security.md](../security.md) states; [Size engines](models.md#size-engines) says how many conversations it holds.
- **Refused fields:** [fields](../design.md#field-rules-per-route) that steer the engine or its cache, such as `id_slot`, `cache_prompt`, or `ctx_size`, and stored responses or items on the Responses API. On the Messages API, Lemonade drops what it doesn't convert, such as `cache_control`, `metadata`, a `document`, or an image inside a tool result; the answer's `warnings` list most of it.
- **Limits:** [Bounds before and after the key](../design.md#bounds-before-and-after-the-key) lists them; [Errors from the gateway](troubleshooting.md#errors-from-the-gateway), each refusal. `gateway.connectionsPerSource`, 64 by default, caps one address's share of the gateway's 512 connections; behind a LoadBalancer that rewrites clients' addresses, all clients share it, unless `--set service.externalTrafficPolicy=Local` keeps them apart where your distribution supports it. `gateway.idleTimeoutSeconds`, 60 by default, ends a silent stream as cut off. On `/v1/messages`, where Lemonade is silent during prefill, the gateway sends Anthropic's `ping` each second and waits 10 minutes, or `gateway.idleTimeoutSeconds` if longer; other routes get Lemonade's own comment each second. The gateway closes the connection after every answer.
- **Revocation:** the gateway refuses a key's new requests, and withholds answers not yet streamed, at once when the key closes or expires; its User is deleted or loses clearance for its tags; its engine's label changes; or its engine's ModelDeployment, Model, or Node is deleted or recreated. It refuses all within 80 seconds of the API server going silent, once a control watch has failed for 60 seconds. An answer already streaming runs to its end; [live cuts](../proposals/live-cuts.md) would end it.

A namespace admin without cluster-wide rights follows [Install as a namespace admin](other-distributions.md#install-as-a-namespace-admin).

## Run it without the gateway

With `--set gateway.enabled=false`, at install or in an upgrade, Lemonade's own Service takes port 13308. Apps reach it through a port-forward with Lemonade's `api-key`; other computers need an SSH forward too, such as `ssh -N -L 13308:localhost:13308 <you>@<host>`. Every app shares the one key, and every conversation the engines:

```bash
kubectl -n lemonade port-forward svc/lemonade 13308 >/dev/null &
export OPENAI_BASE_URL=http://localhost:13308/v1
export OPENAI_API_KEY=$(kubectl -n lemonade get secret lemonade-api-key -o jsonpath='{.data.api-key}' | base64 -d)
```

The port-forward follows one pod, so start it again after an upgrade or restart.

## Issue new keys

The `lemonade-api-key` Secret holds two keys. The `api-key` serves apps without the gateway, and only the gateway with it. The `admin-api-key` can also change Lemonade's settings, so keep it to yourself; `kubectl -n lemonade exec deploy/lemonade -- lemonade ...` uses it inside the pod. To replace both:

```bash
kubectl -n lemonade delete secret lemonade-api-key
helm -n lemonade upgrade lemonade oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha --reset-then-reuse-values
kubectl -n lemonade rollout restart deploy/lemonade
```

The old keys stop working once the pod restarts. With the gateway, also run `kubectl -n lemonade rollout restart deploy/lemonade-gateway`; until then, apps get `engine_misconfigured`. With your own Secret, replace its keys and run only the restarts. Helm's `sh.helm.release.v1.lemonade.*` Secrets keep the old keys for up to `--history-max` revisions, readable by anyone who reads the namespace's Secrets.

## Collect its metrics

With the gateway, collect Lemonade's metrics through it, with no key, as [Watch the hosts on a dashboard](dashboards.md) does; the rest of this section doesn't apply.

Lemonade serves `/metrics`: requests, tokens, time to first token, throughput, loaded models, and llama.cpp's metrics per loaded model. They take the `api-key`, which also calls the API. The Prometheus Operator copies it into its generated configuration Secret, so anyone who reads Secrets in Prometheus's namespace can call the API. `lemonade_cpu_usage_percent` and `lemonade_memory_used_gb` are the host's, not the pod's.

The pod's NetworkPolicy keeps Prometheus out; admit it with one of your own, which combines with it. This one admits Prometheus pods in `monitoring`; match the selectors to yours. It opens Lemonade's whole port, since a NetworkPolicy can't tell paths apart:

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

With the Prometheus Operator, the chart can then make a PodMonitor that sends the key. kube-prometheus-stack picks up only monitors labeled `release=<its release name>` by default; for a release named kube-prometheus-stack:

```bash
helm -n lemonade upgrade lemonade oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha --reset-then-reuse-values --set metrics.podMonitor.enabled=true --set metrics.podMonitor.labels.release=kube-prometheus-stack
```

Prometheus's Targets page then lists `podMonitor/lemonade/lemonade/0` as up, and `lemonade_server_up` returns 1.

Turn the monitor off, `--set metrics.podMonitor.enabled=false` in an upgrade, before you remove the Prometheus Operator's CRDs, or every later upgrade and rollback fails. If they're already gone, apply the PodMonitor CRD again, then upgrade with the monitor off.

Without the Prometheus Operator, admit your scraper the same way, and scrape `lemonade.lemonade.svc:13308` with the `api-key` as bearer token; with the gateway, which takes that Service, scrape `lemonade-lemonade.lemonade.svc:13305`.

## Uninstall

`helm -n lemonade uninstall lemonade` removes Lemonnetes and its keys. It leaves these:

- **The models' volume,** kept so a reinstall doesn't download them again: `kubectl -n lemonade delete pvc lemonade-models`.
- **The policy that admits Prometheus,** if you made it: `kubectl -n lemonade delete networkpolicy lemonade-metrics`.
- **Helm's hook objects:** the download, stop, start, and, with hosts, ROCm build Jobs, and their ConfigMap, NetworkPolicies, ServiceAccount, Role, and RoleBinding: `kubectl -n lemonade delete job,configmap,networkpolicy,serviceaccount,role,rolebinding -l 'app.kubernetes.io/component in (download,scale)'`.
- **With hosts, zot's volume:** `kubectl -n lemonade delete pvc lemonade-pvc-l8s-registry-0`.
- **With hosts, the registry-status Job,** its ServiceAccount, Role, RoleBinding, and NetworkPolicy: `kubectl -n lemonade delete job,networkpolicy,serviceaccount,role,rolebinding -l app.kubernetes.io/component=registry-status`.
- **With hosts, your `l8s-registry-tls` Secret:** `kubectl -n lemonade delete secret l8s-registry-tls`.
- **With hosts, each host's image copies:** on each host, `sudo k3s crictl rmi` each image `sudo k3s crictl images` lists under the registry's address.
- **With tools, agent-sandbox,** and with it the sandboxes' namespace: `kubectl delete -f agent-sandbox.yaml`.
- **With the gateway, the custom resource definitions,** and the Users and keys made from them: `helm show crds oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha | kubectl delete -f -`.
- **The certificate apps trust,** kept so they keep working after a reinstall: with cert-manager, the install's CA, `kubectl -n lemonade delete secret lemonade-gateway-ca`; without it, the chart's own certificate, `kubectl -n lemonade delete secret lemonade-gateway-tls`.

K3s's [uninstall script](https://docs.k3s.io/installation/uninstall) also deletes every volume on K3s's default storage, the models' included.

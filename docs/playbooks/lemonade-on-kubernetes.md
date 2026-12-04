# Run Lemonade on Kubernetes

Lemonnetes runs Lemonade's server on Kubernetes, on one host or [several](several-hosts.md). Install it with the README's [Try it](../../README.md#try-it) steps; this playbook covers what comes next: settings, keys, running without the gateway, metrics, and uninstalling. Other playbooks cover the other tasks:

- [Serve models](models.md): declare models, what Lemonade features work, and how to size engines.
- [Run it on several hosts](several-hosts.md).
- [Give keys shared tools](shared-tools.md): the code runner and the docs fetcher, over MCP.
- [Run it on other distributions and Windows](other-distributions.md), as a namespace admin, or with GitOps tools.
- [Connect apps to the gateway](connect-apps.md), [Host agents with Coder](agents-with-coder.md), and [Watch the hosts on a dashboard](dashboards.md).
- [Troubleshooting and questions](troubleshooting.md).

On Linux, `l8s install` keeps K3s's kubeconfig in l8s's directory. Point kubectl and Helm at it, as these playbooks' commands expect; on Windows, they need nothing more, as [Windows](other-distributions.md#windows) says:

```bash
export KUBECONFIG=${XDG_CONFIG_HOME:-$HOME/.config}/l8s/kubeconfig
```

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

## Change a setting

[values.yaml](../../deploy/chart/lemonnetes/values.yaml) lists the settings. Change one with an upgrade, which keeps your other settings and takes the chart's new defaults; without the gateway, a port-forward follows one pod, so start it again after:

```bash
helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set backend=rocm
```

On ROCm, an engine leaves its GPU local memory for the next process on the GPU to read, which Vulkan engines, with the chart's `radv_clear_lds=true`, don't: [security.md](../security.md#threats) states the risk.

Other settings work the same way:

- **Run on the CPU only:** `--set "devices.amd\.com/gpu=0" --set backend=cpu`. To give the pod the GPU again: `--set "devices.amd\.com/gpu=1" --set backend=auto`.
- **Another device instead of the GPU:** a device you add joins the default `amd.com/gpu` entry rather than replacing it, so set that entry to 0. For a device named `example.com/npu`: `--set "devices.amd\.com/gpu=0" --set "devices.example\.com/npu=1"`, with the dots in each name escaped. A count of 0 leaves a device out, and later upgrades keep it.
- **Another Service port:** `--set service.port=13310`, then use that port in the URL. To change only the port a port-forward uses on the host, forward another local port instead, as [The port-forward fails](troubleshooting.md#problems-and-fixes) shows.
- **Any of Lemonade's settings,** by its name in Lemonade's `config.json`, such as `--set settings.ctx_size=8192`; for the llama.cpp backend, use `backend`. A setting changed through Lemonade itself takes precedence over the chart's, but only in Lemonade's pod: it doesn't reach the download Job, so set what the Job needs, such as `backend`, in values. Lemonade's pod drops a saved `model_catalogs`, `telemetry`, or `cloud_providers` each time it starts, since they'd reach the network, which it can't.
- **CPU and memory for the pod,** on a host it shares: `--set resources.requests.cpu=2 --set resources.requests.memory=8Gi`. A memory limit must leave room for models that load into the host's memory, as on the CPU, and needs `settings.ctx_size` too: Lemonade otherwise sizes the context from the host's memory, past the limit.
- **Which node it runs on,** in a cluster with more than one: `nodeSelector`, `tolerations`, and `affinity`, which the download Job's pod takes too. On K3s's default storage, set them at install, because the volume stays on the node where a pod first used it.
- **Keys from a Secret of your own,** with two different, non-empty keys, `api-key` and `admin-api-key`: `--set apiKey.existingSecret=<name>`. GitOps tools such as Argo CD need one, since they render the chart without reading the cluster, and the chart would make new keys at each render.

The volume's size and storage class are set at install, and an upgrade can't change them.

## Give each person a key

The gateway serves HTTPS on port 13308 to apps on any computer that reaches the host. Each person gets a key of their own, with the tags of data their conversations hold, and each request goes only to an engine that serves exactly those tags, so data of different tags never shares an engine. With no `engines` set, the chart makes one for each chat model in `models`, for keys with no tags, with a `ctxSize` of 4,096, as the README's install does.

1. The README's [Try it](../../README.md#try-it) step 1 builds the gateway's image and the `l8s` CLI, and its step 2 hands the image to K3s; on Windows, `nerdctl` builds both where Rancher Desktop finds them. Until Lemonnetes's first release publishes the image, build it from this repository. Other distributions load it as [Load an image](other-distributions.md#load-an-image) shows.

2. Declare the engines in a values file, each serving one of your [declared models](models.md#declare-models) to one set of tags. Once you declare engines, the chart makes no default one:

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

   Each engine is a full copy of its model in the GPU's memory, with KV cache for `engineParallel` requests at once, 4 by default, each of `ctxSize` tokens. [Size engines](models.md#size-engines) gives a budget per model, and says how an engine's label follows its model's `approvedFor`.

3. Upgrade with them. Helm installs the custom resource definitions only on a first install, so an upgrade applies them first:

   ```bash
   kubectl apply --server-side --force-conflicts --field-manager=helm -f deploy/chart/lemonnetes/crds/
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values -f engines.yaml
   l8s status
   ```

   The chart places Lemonade and its engines on the cluster's only Node, or on `node` when the cluster has more than one. The certificate names the addresses apps reach the gateway at: with neither `tls.ipAddresses` nor `tls.dnsNames` set, the node's InternalIP and ExternalIP, where K3s's ServiceLB serves it.

   One gateway runs per namespace: control reads every engine in it, so a second release there refuses to install.

   So that a node short of memory keeps them, the gateway and Lemonade share a PriorityClass the chart makes, at `priority`, 100,000 by default, which never preempts other pods. The gateway is Guaranteed, with requests equal to its limits. Lemonade requests 512 MiB plus `engineMemoryMiB`, 1,024 by default, for each engine, the host memory its process takes beyond the GPU's, unless `resources` sets a memory request or limit; to make it Guaranteed too, set `resources.requests` and `resources.limits` to the same CPU and memory, and `settings.ctx_size`, as values.yaml says.

   The gateway's Service is a LoadBalancer, which needs one from the cluster, or it stays Pending, as [A LoadBalancer](other-distributions.md#a-loadbalancer) says per distribution; otherwise set `service.type` to `NodePort` and give apps the node's address and port. Add the address apps use to `tls.ipAddresses` or `tls.dnsNames`.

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

   To keep the choice from changing when cert-manager comes or goes, set `tls.source` to `cert-manager` or `chart`. To use a certificate of your own, set `tls.existingSecret` to a `kubernetes.io/tls` Secret with `ca.crt`. With GitOps tools, set what [GitOps tools](other-distributions.md#gitops-tools) lists.

4. Give each person a User with the tags they're cleared for, with `l8s user add ana --clearance finance`, which also changes an existing User's clearance. `l8s user list` lists them. `l8s user remove ana` deletes a User, which closes all their keys.

5. Issue keys with `l8s key create`, which prints the key once; Lemonnetes keeps only its SHA-256. A key without `--label` reaches the engines for no tags, such as the chart's default ones:

   ```bash
   l8s key create --user ana --label finance --expires 30d
   ```

   Only members of the `l8s:operators` group may create keys. `l8s key` acts as a member, as kubectl's `--as` and `--as-group` do: as the user `l8s install` ran as, in that group, unless `--as` and `--as-group` say otherwise. So issuing keys needs the right to impersonate `l8s:operators`, which a cluster admin has; anyone with that right can issue keys for any User, in any namespace. To let someone issue keys without it, add them to the group in your cluster's authentication.

   The CLI refuses tags outside the User's clearance and a lifetime past `sessions.maxLifetimeDays`, 30 days by default. `l8s key list` lists the keys issued, by ID. To close one, pass its ID, or the key on standard input so that it stays out of your shell's history: `l8s key close < key.txt`.

6. Give the person their key, the gateway's URL, and the certificate to trust: the CA with cert-manager, otherwise the gateway's own certificate. `l8s env` prints them as `OPENAI_API_KEY`, from `L8S_KEY`, `OPENAI_BASE_URL`, and `L8S_CA`, the path where it saves the certificate, in sh's syntax, or on Windows, PowerShell's, as the README's step 3 shows. Have each app trust the certificate for this URL only, never system-wide. Check the key first:

   ```bash
   eval "$(L8S_KEY=<their key> l8s env)"
   curl --cacert "$L8S_CA" -H "Authorization: Bearer $OPENAI_API_KEY" "$OPENAI_BASE_URL/models"
   ```

   - **Python, with the OpenAI SDK:** leave Python's certificate bundle and `SSL_CERT_FILE` alone, and give the SDK a client of its own that trusts it: `OpenAI(base_url="https://<address>:13308/v1", api_key=key, http_client=httpx.Client(verify=ca))`, with `ca` the certificate's path.
   - **Node.js:** `NODE_EXTRA_CA_CERTS`, which `l8s env` sets, adds it to Node's own.
   - **Other apps:** most take the URL, the key, and a CA file in their settings. [Connect apps](connect-apps.md) gives the settings for Open WebUI, Continue, and n8n.

   They ask for a model by its name in `models`. The gateway serves the routes the [features table](models.md#what-lemonade-features-work-and-how-to-set-them) marks Yes, where `/v1/models` lists only the models an engine serves for their key's tags, and its own `/mcp` for [shared tools](shared-tools.md). Every route also takes the key as `x-api-key`, as Anthropic's SDKs send it. Every answer carries an `L8s-Label` header, such as `{"version":1,"confidentiality":["finance"],"integrity":"untrusted"}`, refusals included, once the gateway knows the key's session; answers to a missing or invalid key, and to paths it doesn't serve, carry none. It's version 1 of Lemonnetes's label, which the chart's [label.schema.json](../../deploy/chart/lemonnetes/label.schema.json) describes: `confidentiality` lists the tags of data the answer holds, in ascending order, and an empty list is public data; `integrity` is always `untrusted`, since a model's output can be steered by what went into it. Every answer names the model as they asked for it, streamed or not.

- **The prompt cache:** Requests with the same tags share their engine's prompt cache, so a later turn of a conversation reuses the earlier ones instead of processing them again. A llama.cpp engine keeps that cache only in its `engineParallel` slots, one conversation each, since it runs with `--cache-ram 0`, so with more sessions taking turns on it than it has slots, a turn may process its whole conversation again. Anyone with a key for those tags can therefore tell, from how fast an answer starts or from its count of cached tokens, whether someone else with those tags sent a prompt they guess; an engine serves only one label, so the cache never crosses tags. [security.md](../security.md) states what that risks.
- **Fields it refuses:** The gateway refuses fields that steer the engine or its cache, such as `id_slot`, `cache_prompt`, or `ctx_size`, and, on the Responses API, references to stored responses or items. On the Messages API, it passes the rest on for Lemonade to convert: Lemonade builds the engine's request only from the fields and content blocks it converts, and drops the others, such as `cache_control`, `metadata`, a `document`, or an image inside a tool result; the answer's `warnings` list most of what it dropped.
- **Queues and limits:** The gateway sends each engine `engineParallel` requests at once and holds 32 more for up to 30 seconds; past that, it answers 429 with `Retry-After`. It holds at most 128 MiB of request bodies at once, counting each twice, as read and as sent on, and never parses one into more, and a stream silent for `gateway.idleTimeoutSeconds`, 60 by default, ends as cut off.
- **Streams that wait:** On `/v1/chat/completions` and `/v1/responses`, Lemonade sends a comment every second while it works, prefill included. On `/v1/messages`, Lemonade sends nothing until prefill ends, so the gateway sends Anthropic's `ping` event every second while Lemonade is silent between events, and ends the stream as cut off after 10 minutes of silence, or `gateway.idleTimeoutSeconds` if that's longer.
- **Before the key:** Before it checks a key, the gateway gives a client 10 seconds to send a request's headers, lets one address hold at most `gateway.connectionsPerSource` of its 512 connections, 64 by default, and closes the connection after every answer it gives before checking a key. Behind a LoadBalancer that rewrites clients' addresses, they all count as one; where your distribution supports it, `--set service.externalTrafficPolicy=Local` keeps them apart.

The gateway refuses new requests at once when any of these happens, but doesn't yet end an answer already streaming, which runs to its end however long that takes: the key is closed or expires; its User is deleted, or their clearance stops covering the key's tags; the engine's label changes; the engine's ModelDeployment, its Model, or its Node is deleted or created again; or one of control's watches has failed for 60 seconds, so within 80 seconds of the API server going silent. An answer that isn't streamed is withheld if any of these happens before it's done. A later release ends streaming answers too.

A namespace admin without cluster-wide rights installs as [Install as a namespace admin](other-distributions.md#install-as-a-namespace-admin) says.

## Run it without the gateway

With `--set gateway.enabled=false`, at install or in an upgrade, Lemonade's own Service takes port 13308, apps reach it through a port-forward with Lemonade's `api-key`, and nothing reaches it from other computers, unless you forward the port over SSH there too, as `ssh -N -L 13308:localhost:13308 <you>@<host>` does. Every app shares the one key, and every conversation the engines:

```bash
kubectl -n lemonade port-forward svc/lemonade 13308 >/dev/null &
export OPENAI_BASE_URL=http://localhost:13308/v1
export OPENAI_API_KEY=$(kubectl -n lemonade get secret lemonade-api-key -o jsonpath='{.data.api-key}' | base64 -d)
```

The port-forward follows one pod, so start it again after an upgrade or restart.

## Issue new keys

Without the gateway, apps use the `api-key` in the `lemonade-api-key` Secret; with it, only the gateway does, and people use keys from `l8s key create`. The `admin-api-key` beside it can also change Lemonade's settings, so keep it to yourself; `kubectl -n lemonade exec deploy/lemonade -- lemonade ...` uses it from inside the pod. To replace both keys:

```bash
kubectl -n lemonade delete secret lemonade-api-key
helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values
kubectl -n lemonade rollout restart deploy/lemonade
```

The old keys stop working once the pod restarts. With the gateway, also run `kubectl -n lemonade rollout restart deploy/lemonade-gateway`, which reads the key when it starts; until then, apps get `engine_misconfigured`. With a Secret of your own, replace its keys, then run only the restarts. Helm's earlier revisions of the release, in the `sh.helm.release.v1.lemonade.*` Secrets, keep the old keys for up to `--history-max` revisions, readable by anyone who can read the namespace's Secrets.

## Collect its metrics

With the gateway, collect Lemonade's metrics through it, as [Watch the hosts on a dashboard](dashboards.md) does: the gateway reads them with the `api-key` and serves them to Prometheus with no key, so Prometheus never holds one, and the rest of this section isn't needed.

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

`helm -n lemonade uninstall lemonade` removes Lemonnetes and its keys but keeps the models' volume, so a reinstall doesn't download them again. It leaves these, each removed by the command beside it:

- **The models' volume:** `kubectl -n lemonade delete pvc lemonade-models`.
- **The policy that admits Prometheus,** if you made it: `kubectl -n lemonade delete networkpolicy lemonade-metrics`.
- **The objects of Helm's hooks:** the download Job, its ConfigMap and NetworkPolicy, and the ServiceAccount, Role, RoleBinding, and NetworkPolicy of the Jobs that stop and start Lemonade, and with hosts, the ROCm build Jobs: `kubectl -n lemonade delete job,configmap,networkpolicy,serviceaccount,role,rolebinding -l 'app.kubernetes.io/component in (download,scale)'`.
- **With hosts, zot's volume:** `kubectl -n lemonade delete pvc lemonade-pvc-l8s-registry-0`.
- **With hosts, the registry-status Job** and its ServiceAccount, Role, RoleBinding, and NetworkPolicy: `kubectl -n lemonade delete job,networkpolicy,serviceaccount,role,rolebinding -l app.kubernetes.io/component=registry-status`.
- **With hosts, the Secret `l8s-registry-tls` you made:** `kubectl -n lemonade delete secret l8s-registry-tls`.
- **With hosts, each host's copies of the images:** on each host, `sudo k3s crictl rmi` each image that `sudo k3s crictl images` lists under the registry's address.
- **With tools, agent-sandbox;** the uninstall removes the sandboxes' namespace: `kubectl delete -f agent-sandbox.yaml`.
- **With the gateway, the custom resource definitions,** and the Users and keys made from them: `kubectl delete -f deploy/chart/lemonnetes/crds/`.
- **The certificate apps trust,** so they keep working after a reinstall: with cert-manager, the install's CA, `kubectl -n lemonade delete secret lemonade-gateway-ca`; without it, the chart's own certificate, `kubectl -n lemonade delete secret lemonade-gateway-tls`.

K3s has its own [uninstall script](https://docs.k3s.io/installation/uninstall), which also deletes every volume on K3s's default storage, the models' included.

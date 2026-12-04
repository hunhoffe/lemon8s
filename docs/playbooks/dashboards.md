# Watch the hosts on a dashboard

A dashboard shows each host's GPU, CPU, memory, temperatures, and power; which nodes, engines, and pods are ready, and why not; what the gateway sends its engines: tokens per second, requests running and waiting, requests by tags and outcome, and time to first token, for agents and for chat; and what Lemonade reports of its engines: the models loaded, each engine's speed and first token, its prompt cache hits, and its busy slots. [Prometheus](https://prometheus.io) collects the numbers and [Perses](https://perses.dev) draws them, each installed from its own chart, with the values in [deploy/monitoring](../../deploy/monitoring). It needs the gateway, which the chart runs by default, as [Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) describes.

## Install Prometheus and Perses

- **What it installs:** kube-prometheus-stack installs the Prometheus Operator, one Prometheus, node-exporter on every node, which reads the host's CPU, memory, AMD GPUs, and sensors, kube-state-metrics, which reads the nodes, and the pods, Jobs, Models, and ModelDeployments in the `lemonade`, `lemonade-sandboxes`, and `monitoring` namespaces, and each node's kubelet, whose cAdvisor reports the CPU and memory of each pod in `lemonade`, `lemonade-sandboxes`, `monitoring`, `coder`, `agents`, and Open WebUI's namespaces.
- **What reaches what:** [kube-prometheus-stack's values](../../deploy/monitoring/kube-prometheus-stack.yaml) leave out everything else the chart can run, such as Alertmanager and Grafana, and let only Perses reach Prometheus, and only Prometheus reach node-exporter, kube-state-metrics, and the Prometheus Operator. Prometheus reaches each kubelet on port 10250 of its node, with its own service account token; its NetworkPolicy leaves its egress open, as it needs for the nodes' addresses, which differ by cluster. kube-state-metrics' NetworkPolicy leaves its egress open too, for the API server, whose address also differs by cluster.
- **Perses:** Perses gets [values](../../deploy/monitoring/perses.yaml) that make it read-only, with Prometheus as its data source and the dashboard from Lemonnetes's chart.
- **Another namespace:** If Lemonnetes runs in another namespace, or its tools' sandboxes in one other than `lemonade-sandboxes`, change kube-state-metrics' `namespaces`, the namespaces cAdvisor's relabeling keeps and blanks pod names in, and the sandboxes' namespace in kube-state-metrics' relabeling, all in that file, to match. kube-state-metrics reads its config only when it starts, so after an upgrade that changes the config, run `kubectl -n monitoring rollout restart deploy/kube-prometheus-stack-kube-state-metrics`.
- **Pod Security:** node-exporter reads the host's `/proc` and `/sys`, which the baseline and restricted Pod Security levels forbid, so on a cluster that enforces either by default, first run `kubectl create namespace monitoring` and `kubectl label namespace monitoring pod-security.kubernetes.io/enforce=privileged`.

From a clone of the repository at the release's tag, as the agents playbook's [Run the demo](agents-with-coder.md#run-the-demo) makes, install both charts, each checked by its SHA-256:

```bash
curl -fsSL -o kube-prometheus-stack-94.4.0.tgz https://github.com/prometheus-community/helm-charts/releases/download/kube-prometheus-stack-94.4.0/kube-prometheus-stack-94.4.0.tgz
curl -fsSL -o perses-0.24.1.tgz https://github.com/perses/helm-charts/releases/download/perses-0.24.1/perses-0.24.1.tgz
echo "f8f4ee31db0aa4501dee9464fcf945aadd3ce2f7b8b2cedbf07cfa36eff5f764  kube-prometheus-stack-94.4.0.tgz" | sha256sum -c -
echo "f27e211a620a29e587be7b246a565abe22cb7a24812538be7dd6577453db858b  perses-0.24.1.tgz" | sha256sum -c -
helm install kube-prometheus-stack kube-prometheus-stack-94.4.0.tgz --namespace monitoring --create-namespace -f deploy/monitoring/kube-prometheus-stack.yaml
helm install perses perses-0.24.1.tgz --namespace monitoring -f deploy/monitoring/perses.yaml
```

```powershell
curl.exe -fsSL -o kube-prometheus-stack-94.4.0.tgz https://github.com/prometheus-community/helm-charts/releases/download/kube-prometheus-stack-94.4.0/kube-prometheus-stack-94.4.0.tgz
curl.exe -fsSL -o perses-0.24.1.tgz https://github.com/perses/helm-charts/releases/download/perses-0.24.1/perses-0.24.1.tgz
if ((Get-FileHash kube-prometheus-stack-94.4.0.tgz).Hash -ne "f8f4ee31db0aa4501dee9464fcf945aadd3ce2f7b8b2cedbf07cfa36eff5f764") { throw "kube-prometheus-stack-94.4.0.tgz doesn't match its SHA-256" }
if ((Get-FileHash perses-0.24.1.tgz).Hash -ne "f27e211a620a29e587be7b246a565abe22cb7a24812538be7dd6577453db858b") { throw "perses-0.24.1.tgz doesn't match its SHA-256" }
helm install kube-prometheus-stack kube-prometheus-stack-94.4.0.tgz --namespace monitoring --create-namespace -f deploy/monitoring/kube-prometheus-stack.yaml
helm install perses perses-0.24.1.tgz --namespace monitoring -f deploy/monitoring/perses.yaml
```

Then let the namespace's Prometheus read the gateway's metrics, and add the dashboard, with the `release` label kube-prometheus-stack picks monitors by:

```bash
helm -n lemonade upgrade lemonade oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha --reset-then-reuse-values --set metrics.namespace=monitoring --set metrics.gatewayPodMonitor=true --set metrics.dashboard=true --set metrics.podMonitor.labels.release=kube-prometheus-stack
```

Perses loads the dashboard within two minutes. Prometheus keeps 7 days of data, on its pod's own disk, so a restart of its pod starts the graphs over. On a two-node kind cluster, the stack took 195 MiB of memory without kube-state-metrics or cAdvisor, 8 MiB of it per node for node-exporter; on a four-node cluster, kube-state-metrics took 33 MiB more. Of the 7,799 samples the four kubelets' cAdvisor sent at each scrape, relabeling kept 20, two for each pod in those namespaces.

## Open it

```bash
kubectl -n monitoring port-forward svc/perses 8080
```

Open <http://localhost:8080>, then the `lemonnetes` project and its `Lemonnetes` dashboard. NetworkPolicies keep every pod out of Perses, which runs any query it's given, so only someone who may port-forward in `monitoring` reads the graphs, and no one can change them from Perses. From another computer, forward the port over SSH with `ssh -N -L 8080:localhost:8080 <you>@<host>`, then open <http://localhost:8080> there.

## On Windows

The same commands work in Rancher Desktop, installed as the README's [Try it](../../README.md#try-it) shows, in Git Bash or PowerShell, with the PowerShell block above to install the charts. Lemonnetes runs on the CPU there, so the GPU graphs stay empty, and the host graphs show Rancher Desktop's WSL2 virtual machine, not all of Windows. In PowerShell, [Remove it](#remove-it) lists the Prometheus Operator's CRDs with `kubectl get crd -o name | Select-String monitoring.coreos.com`.

## What each graph shows

The View at the top switches the CPU, memory, and share graphs between five scopes, and each graph's description says whether it covers the whole host, Lemonnetes's pods, or what went through the gateway:

| View | What it counts |
| --- | --- |
| Host total | Everything on each host, from node-exporter. |
| Serving (shared) | Lemonade and its engines. One engine serves chat and agents at once, so this isn't split between them; the request mix beside it shows their shares of the streamed requests through the gateway. |
| People's work | Open WebUI, and tool sandboxes a person called. |
| Agents' work | Coder's workspaces, which count as supervised, and tool sandboxes an agent called, supervised or unattended. |
| Lemonnetes system | The gateway with control, the download Job, Coder's server, and the monitoring stack. |

People's work and Agents' work both show Unattributed: sandboxes whose caller's kind is unknown. A sandbox's pod carries its caller's kind in the label `l8s.io/caller-kind`, so the sandboxes' series, and Unattributed, fill in once Lemonnetes's tools are installed; until then they're 0. Each pod counts once: a pod of Lemonnetes's chart whose component no recording rule names counts as Lemonnetes system. The recording rules, in `additionalPrometheusRulesMap` in [kube-prometheus-stack.yaml](../../deploy/monitoring/kube-prometheus-stack.yaml), do the sorting, once for the whole cluster, whatever Lemonnetes releases it holds. The pods' GPU memory isn't split by pod: it's in the GPU graphs, for the whole host.

In the graphs, each host is a line, named for its node, and each engine is a line, named for its ModelDeployment, which `kubectl -n lemonade get modeldeployments` lists. A stat shows how many are ready, of how many, and a table lists only what's wrong, so it holds one row reading None when all is well. A percentile or a share needs requests: through a quiet stretch, its 5-minute lines leave a gap, and its 24-hour line keeps the day's value. Each panel's description, beside its title, says what it shows and what empty means.

| Graph | What it shows |
| --- | --- |
| CPU | CPU cores in use on each host, by the View's scope. |
| Memory | Memory in use on each host, by the View's scope: for pods, their working set. |
| Share of each host | The View's scope as a share of each host's CPU and memory in use. |
| Serving's request mix | The shares of the streamed requests through the gateway in the last hour from agents and from chat. |
| GPU busy | How busy each GPU is, from 0 to 100%. Empty on a host without an AMD GPU. |
| GPU memory used | VRAM, and GTT, the system memory the GPU maps. On an APU, such as a Strix Halo, the models are in GTT. |
| CPU and GPU temperature | The hottest sensor of each host's CPU and AMD GPU, in °C. Empty on a host whose kernel reports no such sensor, as in a virtual machine. |
| Power | Watts each host's sensors report: an AMD GPU's, which on an APU, such as a Strix Halo, is the whole chip's. Empty on a host that reports none. The CPU's RAPL counters aren't shown: the kernel lets only root read them, and node-exporter doesn't run as root. |
| Nodes ready | How many nodes are Ready, of all the cluster's nodes. |
| Engines ready | How many engines control finds ready, of all the ModelDeployments. |
| Model download | The download Job, which fetches every declared Model at each install and upgrade while Lemonade is stopped: its state, succeeded or failed by its own conditions, running, or retrying after a failed pod; the host it ran on; how long ago it started; how long it took; and how many Models are declared. Its progress per model is only in its log, `kubectl -n lemonade logs job/lemonade-download`, until several hosts add a state per model. |
| Models declared | Each Model the download Job fetches, by the name it's served as, with its recipe, and, with several hosts, whether the registry holds its images, `InRegistry` or `NotInRegistry`, from its `Available` condition; on one host that column stays empty. |
| Nodes not ready | Each node that isn't Ready, with its Ready condition's status, `false` or `unknown`, and each cordoned node. kube-state-metrics reports no reason for a node's condition; `kubectl describe node` shows it. One row reading None when all is well. |
| Engines not ready | Each engine control doesn't find ready, with its node and the reason, such as `NodeNotReady` or `EndpointNotReady`, which `kubectl -n lemonade describe modeldeployments` explains. One row reading None when every engine is ready. |
| Pods not ready | Each pod running or pending in `lemonade` and `monitoring` that isn't Ready, with its phase and the reason a container of it is waiting, an init container's first, such as `CrashLoopBackOff` or `ImagePullBackOff`. One row reading None when every such pod is Ready. |
| Restarts | Each pod in `lemonade` and `monitoring` whose containers, init containers included, restarted in the last hour, and how many times. One row reading None when none did. |
| Users and sessions | How many Users, and sessions open or not yet ended, control knows. |
| Tokens per second | Tokens each engine generated, and prompt tokens it read, as its answers report them. A streamed chat completion reports none unless its client asks with `stream_options.include_usage`. |
| Requests in each engine | Requests each engine is running, up to `engineParallel`, and those waiting for a turn. |
| Time to first token | From a request's arrival at the gateway to the first generated output of its streamed answer, such as a token of text or of a tool call, at the median (p50) and the 95th percentile (p95) over 5 minutes, and p95 over 24 hours. Agents are requests that offer tools, as Claude Code's do; chat is the rest. |
| Requests by tags and outcome | Requests per second, by the tags of their key and how they ended: `ok`, `cut` when a stream stopped before its end, `engine_error` when Lemonade answered with an error, or the code of a refusal, as [Troubleshooting](lemonade-on-kubernetes.md#troubleshooting) lists. A request with an unknown key has no tags. |
| Wait for an engine | How long requests waited for a slot of their engine, at p50 and p95 over 5 minutes, and p95 over 24 hours. A request that waits 30 s is refused as `engine_busy` instead, and counts there. |
| Time to answer | From a request's arrival at the gateway to the end of its engine's answer, by route, at p50 and p95 over 5 minutes, and p95 over 24 hours. |
| Control | Whether control's watches of the API server are current: `current`, or `stale, refusing requests`. |
| Request bodies held | Bytes of request bodies the gateway holds, twice each body's length, against its 128 MiB budget. A request that finds no room for 30 s is refused as `gateway_busy`. |
| Models loaded | Models each Lemonade has loaded, named for the Service the gateway reaches it through. |
| Generation speed by engine | Tokens per second each engine generated in its latest answer within a day: its own speed, whatever else it was running. It holds through a restart of Lemonade. |
| First token by engine | Time to first token of each engine's latest answer within a day, from the request's arrival at Lemonade, so without the time it waited in the gateway. |
| Prompt cache hits | Of the prompt tokens each engine read, the share it took from its prompt cache, which skips their prefill, over 5 minutes and over 24 hours. |
| Lemonade reachable | Whether the gateway read every engine Service's Lemonade the last time Prometheus collected Lemonade's metrics through it. |
| Busy slots and deferred requests | For each llama.cpp engine, the slots busy in each decode step, on average, up to `engineParallel`, and the requests it deferred because every slot was busy. |

Prometheus also raises these alerts, which show on its Alerts page; `kubectl -n monitoring port-forward svc/kube-prometheus-stack-prometheus 9090` serves it at <http://localhost:9090/alerts>.

| Alert | Fires when | What it means |
| --- | --- | --- |
| `L8sUsersDropped` | More than half of the Users are deleted within an hour | Deleting a User revokes it, so this is what a delete in the wrong namespace does |
| `L8sCertificateExpiring` | The certificate the gateway serves has been within 30 days of its end for an hour | With cert-manager, which renews it 30 days before its end, the renewal failed; without it, a `helm upgrade` makes a new certificate, which apps must then trust again |
| `L8sControlStale` | Control hasn't been current for 2 minutes | The gateway refuses every request; its log says which watch of the API server fails |
| `L8sInvalidKeys` | More than 1 request a second with an unknown key, for 5 minutes | Keys are 256 random bits, so no guess succeeds, and the OpenAI and Anthropic SDKs don't retry a refused key, so a person's apps stay far below that pace: it points at a scan, or a script retrying a revoked key, and the requests graph's `invalid_api_key` line shows its course |
| `L8sLemonadeUnreachable` | The gateway hasn't reached an engine Service's Lemonade for 5 minutes | Longer than a download's restart of Lemonade, so Lemonade is down |

The stack has no Alertmanager to send these alerts on; point them at one of your own to be told.

- **The gateway's metrics:** The gateway's metrics count requests and tokens by route, tags, outcome, and engine, and time requests by route and engine. They also count the Users and sessions control knows, and the bytes of request bodies it holds. They never name a person, key, session, or request, and hold no prompt or answer.
- **kube-state-metrics:** kube-state-metrics names nodes, Models by the name they're served as, ModelDeployments, and the pods and Jobs of `lemonade` and `monitoring` only, since in other namespaces a pod's name, such as a workspace's, can name a person; it reads no Users or Sessions, whose names do, so their counts come from the gateway.
- **cAdvisor:** cAdvisor's relabeling keeps pod names only in `lemonade`, `monitoring`, and `coder`. In `agents`, where a workspace's pod name can name its owner, in `lemonade-sandboxes`, and in Open WebUI's namespaces, whose names can too, it keeps only each pod's UID, its scope where the namespace tells it, and Open WebUI's namespace as `open-webui`, before Prometheus stores anything; of a sandbox, kube-state-metrics' relabeling keeps only its pod's allowlisted labels, by UID, with no pod, owner, or Job name, and the recording rules join its caller's kind by that UID.
- **Lemonade's metrics:** On the same port, at `/metrics/lemonade`, the gateway relays Lemonade's own metrics, which it reads with Lemonade's `api-key`, so Prometheus holds no key. It keeps only the labels that name a model or an engine's kind, drops the rest, such as `checkpoint`, a model's repository path, which can name a person, and adds `engine_service`, the Service the gateway reaches that Lemonade through.
- **Who reads them:** Only Prometheus's pods, in `metrics.namespace` with the labels in `metrics.prometheusLabels`, reach either, on the gateway's port 13310.

## Use your own Prometheus and Perses

Set `metrics.namespace` to your Prometheus's namespace, and `metrics.prometheusLabels` to its pods' labels, if they aren't `app.kubernetes.io/name: prometheus`. The PodMonitor and the alerts' PrometheusRule need the Prometheus Operator, and carry the labels in `metrics.podMonitor.labels` for its selectors; without it, scrape port 13310 of the gateway's pod at `/metrics`, and at `/metrics/lemonade` as a job of its own. The CPU and memory graphs need the kubelets' cAdvisor with the relabeling, and the recording rules, in [kube-prometheus-stack.yaml](../../deploy/monitoring/kube-prometheus-stack.yaml). The host graphs need node-exporter with `--collector.drm` and `--collector.hwmon`, and read the node's name from the `instance` label, as the relabeling in [kube-prometheus-stack.yaml](../../deploy/monitoring/kube-prometheus-stack.yaml) sets it. The cluster graphs need kube-state-metrics with the `customResourceState` config there, and permission to list and watch `models.l8s.io` and `modeldeployments.l8s.io`.

The dashboard's ConfigMap, `<release>-dashboard`, goes in `metrics.namespace` too, so put your Perses there. Mount the ConfigMap in one of its provisioning folders, as [perses.yaml](../../deploy/monitoring/perses.yaml) does for a release named `lemonade`, or let the Perses chart's sidecar find it by its label, `perses.dev/resource: "true"`.

The PodMonitor that [Collect its metrics](lemonade-on-kubernetes.md#collect-its-metrics) makes, which hands Prometheus Lemonade's `api-key`, isn't needed for the dashboard; turn it off, with its NetworkPolicy, unless something else reads it.

## Remove it

Turn the monitor, its alert, and the dashboard off, and close the gateway's metrics to the namespace, before you remove the Prometheus Operator, whose CRDs they need:

```bash
helm -n lemonade upgrade lemonade oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha --reset-then-reuse-values --set metrics.gatewayPodMonitor=false --set metrics.dashboard=false --set metrics.namespace=
helm -n monitoring uninstall perses kube-prometheus-stack
kubectl delete namespace monitoring
```

Helm leaves the Prometheus Operator's CRDs; `kubectl get crd -o name | grep monitoring.coreos.com` lists them, for `kubectl delete`.

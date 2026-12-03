# Watch the hosts on a dashboard

A dashboard shows each host's GPU, CPU, and memory, and what the gateway sends its engines: tokens per second, requests running and waiting, requests by tags and outcome, and time to first token, for agents and for chat. [Prometheus](https://prometheus.io) collects the numbers and [Perses](https://perses.dev) draws them, each installed from its own chart, with the values in [deploy/monitoring](../../deploy/monitoring). It needs the gateway, which the chart runs by default, as [Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) describes.

## Install Prometheus and Perses

kube-prometheus-stack installs the Prometheus Operator, one Prometheus, and node-exporter on every node, which reads the host's CPU, memory, and AMD GPUs. [Its values](../../deploy/monitoring/kube-prometheus-stack.yaml) leave out everything else the chart can run, such as Alertmanager and Grafana, and let only Perses reach Prometheus, and only Prometheus reach node-exporter and the Prometheus Operator. Perses gets [values](../../deploy/monitoring/perses.yaml) that make it read-only, with Prometheus as its data source and the dashboard from Lemonnetes's chart. node-exporter reads the host's `/proc` and `/sys`, which the baseline and restricted Pod Security levels forbid, so on a cluster that enforces either by default, first run `kubectl create namespace monitoring` and `kubectl label namespace monitoring pod-security.kubernetes.io/enforce=privileged`. From a clone of this repository:

```bash
helm install kube-prometheus-stack kube-prometheus-stack --repo https://prometheus-community.github.io/helm-charts --version 94.4.0 --namespace monitoring --create-namespace -f deploy/monitoring/kube-prometheus-stack.yaml
helm install perses perses --repo https://perses.github.io/helm-charts --version 0.24.1 --namespace monitoring -f deploy/monitoring/perses.yaml
```

Then let the namespace's Prometheus read the gateway's metrics, and add the dashboard, with the `release` label kube-prometheus-stack picks monitors by:

```bash
helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set metrics.namespace=monitoring --set metrics.gatewayPodMonitor=true --set metrics.dashboard=true --set metrics.podMonitor.labels.release=kube-prometheus-stack
```

Perses loads the dashboard within two minutes. Prometheus keeps 7 days of data, on its pod's own disk, so a restart of its pod starts the graphs over. On a two-node kind cluster, the whole stack took 195 MiB of memory, 8 MiB of it per node for node-exporter.

## Open it

```bash
kubectl -n monitoring port-forward svc/perses 8080
```

Open <http://localhost:8080>, then the `lemonnetes` project and its `Lemonnetes` dashboard. NetworkPolicies keep every pod out of Perses, which runs any query it's given, so only someone who may port-forward in `monitoring` reads the graphs, and no one can change them from Perses. From another computer, forward the port over SSH with `ssh -N -L 8080:localhost:8080 <you>@<host>`, then open <http://localhost:8080> there.

## On Windows

The same commands work in Rancher Desktop, installed as the README's [Try it](../../README.md#try-it) shows, in Git Bash or PowerShell. Lemonnetes runs on the CPU there, so the GPU graphs stay empty, and the host graphs show Rancher Desktop's WSL2 virtual machine, not all of Windows. In PowerShell, [Remove it](#remove-it) lists the Prometheus Operator's CRDs with `kubectl get crd -o name | Select-String monitoring.coreos.com`.

## What each graph shows

Each host is a line, named for its node, and each engine is a line, named for its ModelDeployment, which `kubectl -n lemonade get modeldeployments` lists.

| Graph | What it shows |
| --- | --- |
| GPU busy | How busy each GPU is, from 0 to 100%. Empty on a host without an AMD GPU. |
| GPU memory used | VRAM, and GTT, the system memory the GPU maps. On an APU, such as a Strix Halo, the models are in GTT. |
| CPU busy | How busy each host's CPUs are, on average. |
| Memory used | System memory in use on each host, by all its processes. |
| Tokens per second | Tokens each engine generated, and prompt tokens it read, as its answers report them. A streamed chat completion reports none unless its client asks with `stream_options.include_usage`. |
| Requests in each engine | Requests each engine is running, up to `engineParallel`, and those waiting for a turn. |
| Time to first token | From a request's arrival at the gateway to the first generated output of its streamed answer, such as a token of text or of a tool call, at the median (p50) and the 95th percentile (p95). Agents are requests that offer tools, as Claude Code's do; chat is the rest. |
| Requests by tags and outcome | Requests per second, by the tags of their key and how they ended: `ok`, `cut` when a stream stopped before its end, `engine_error` when Lemonade answered with an error, or the code of a refusal, as [Troubleshooting](lemonade-on-kubernetes.md#troubleshooting) lists. A request with an unknown key has no tags. |

Prometheus also raises the alert `L8sUsersDropped` when more than half of the Users are deleted within an hour, as a delete in the wrong namespace would do, since deleting a User revokes it. It shows on Prometheus's Alerts page, which `kubectl -n monitoring port-forward svc/kube-prometheus-stack-prometheus 9090` serves at <http://localhost:9090/alerts>. The stack has no Alertmanager to send it on; point the alert at one of your own to be told.

The gateway's metrics count requests and tokens by route, tags, outcome, and engine. They also count the Users and sessions control knows. They never name a person, key, session, or request, and hold no prompt or answer. Only Prometheus's pods, in `metrics.namespace` with the labels in `metrics.prometheusLabels`, reach them, on the gateway's port 13310.

## Use your own Prometheus and Perses

Set `metrics.namespace` to your Prometheus's namespace, and `metrics.prometheusLabels` to its pods' labels, if they aren't `app.kubernetes.io/name: prometheus`. The PodMonitor and the alert's PrometheusRule need the Prometheus Operator, and carry the labels in `metrics.podMonitor.labels` for its selectors; without it, scrape port 13310 of the gateway's pod at `/metrics`. The host graphs need node-exporter with `--collector.drm`, and read the node's name from the `instance` label, as the relabeling in [kube-prometheus-stack.yaml](../../deploy/monitoring/kube-prometheus-stack.yaml) sets it.

The dashboard's ConfigMap, `<release>-dashboard`, goes in `metrics.namespace` too, so put your Perses there. Mount the ConfigMap in one of its provisioning folders, as [perses.yaml](../../deploy/monitoring/perses.yaml) does for a release named `lemonade`, or let the Perses chart's sidecar find it by its label, `perses.dev/resource: "true"`.

Lemonade serves metrics of its own, such as llama.cpp's for each model, which [Collect its metrics](lemonade-on-kubernetes.md#collect-its-metrics) shows how to collect.

## Remove it

Turn the monitor, its alert, and the dashboard off, and close the gateway's metrics to the namespace, before you remove the Prometheus Operator, whose CRDs they need:

```bash
helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set metrics.gatewayPodMonitor=false --set metrics.dashboard=false --set metrics.namespace=
helm -n monitoring uninstall perses kube-prometheus-stack
kubectl delete namespace monitoring
```

Helm leaves the Prometheus Operator's CRDs; `kubectl get crd -o name | grep monitoring.coreos.com` lists them, for `kubectl delete`.

# Watch lemon8s in Grafana

lemon8s ships a Grafana dashboard for the metrics its PodMonitor collects: whether Lemonade is up, requests and tokens per model, generation and prompt speed, time to first token, which models are loaded and when they swap, the host's GPU and memory as Lemonade sees them, and the pod's own CPU, memory, restarts, and models volume.

![The lemon8s dashboard, with sample data](../assets/grafana-dashboard.jpg)

## Before you start

Prometheus must already collect Lemonade's metrics, as [Collect its metrics](lemonade-on-kubernetes.md#collect-its-metrics) shows; the query `lemonade_server_up` returns 1 once it does. These steps use [kube-prometheus-stack](https://github.com/prometheus-community/helm-charts/tree/main/charts/kube-prometheus-stack), installed as `kube-prometheus-stack` in the `monitoring` namespace, which also runs Grafana and collects the pod metrics the Pod row needs.

## Add the dashboard

kube-prometheus-stack's Grafana loads every ConfigMap labeled `grafana_dashboard: "1"` in its own namespace. `deploy/grafana` makes one from the dashboard, so from your lemon8s checkout:

```bash
kubectl -n monitoring apply -k deploy/grafana
```

The dashboard appears in Grafana as **lemon8s** within a minute. Apply it again after you pull a newer lemon8s, and remove it with `kubectl -n monitoring delete -k deploy/grafana`. If your Grafana's dashboard sidecar watches other namespaces or another label, apply it there or change the label in `deploy/grafana/kustomization.yaml`.

With any other Grafana, import `deploy/grafana/lemon8s.json` under **Dashboards** > **New** > **Import**, and pick your Prometheus as its data source.

## Read it

The selectors at the top pick the Prometheus data source, the namespace lemon8s runs in, its pod, and the models to show.

- **Overview**: whether Prometheus can scrape Lemonade, its version, the loaded models, and the requests, output tokens, and prompt cache hits in the time range. Down usually means the pod is restarting, or a NetworkPolicy or a wrong `api-key` keeps Prometheus out.
- **Traffic**: requests per second and tokens per second, by model.
- **Speed**: llama.cpp's average generation and prompt processing speed, and the requests it is working on or keeping waiting for a free slot. Time to first token and the latest request's speed come from Lemonade for every backend, but only for each model's latest request, so they jump between requests instead of showing percentiles.
- **Models**: when each model was loaded, and every model Lemonade has served since it started, with its recipe, device, and checkpoint. Models swapping in and out often means the ones in use don't fit together in memory.
- **Host, as Lemonade sees it**: GPU, NPU, and CPU use, and system and GPU memory. These are the whole host's, not the pod's. On a Strix Halo the GPU shares system memory, so the two memory lines overlap. A line is missing where Lemonade can't read that device from inside the container.
- **Pod**: the pod's CPU and memory from the kubelet, Lemonade's container restarts from kube-state-metrics, and how full the models volume is. K3s's default local-path storage reports no volume metrics, so that panel stays empty there.

Lemonade counts no failed requests, so the dashboard has no error rate; the Lemonade and restarts panels show when it is down.

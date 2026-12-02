# Connect apps to lemon8s

lemon8s serves Lemonade's OpenAI-compatible API, so any app that lets you set an OpenAI server's URL can use it. Every app needs the same three things:

- **URL:** `http://localhost:13308/v1` through the README's port-forward, or one of the other addresses below.
- **API key:** the `api-key` in the `lemonade-api-key` Secret. Never give an app the `admin-api-key`.
- **Model name:** a model Lemonade has downloaded, such as `Qwen3-4B-Instruct-2507-GGUF`.

These pages give the settings for each app:

- [Open WebUI](open-webui.md), a chat app in the browser.
- [Home Assistant](home-assistant.md), as the conversation agent behind its voice assistant.
- [n8n](n8n.md), for workflows and AI agents.
- [Continue](continue.md), a coding assistant in VS Code and JetBrains.

## Get the key and the model names

On the host, with the port-forward from the README's [step 3](../../README.md#try-it) running:

```bash
export OPENAI_API_KEY=$(kubectl -n lemonade get secret lemonade-api-key -o jsonpath='{.data.api-key}' | base64 -d)
curl -s http://localhost:13308/v1/models -H "Authorization: Bearer $OPENAI_API_KEY" | grep -o '"id":"[^"]*"'
```

`/v1/models` lists only the models Lemonade has downloaded. Download another with `kubectl -n lemonade exec deploy/lemonade -- lemonade pull <model>`, or [declare it](../playbooks/lemonade-on-kubernetes.md#declare-models) in the chart's values. A request for a model that isn't loaded loads it, and with the chart's Lemonade release, a request for one that isn't downloaded downloads it first, so the first answer can take minutes.

The key is shared by every app. To replace it, see [Issue new keys](../playbooks/lemonade-on-kubernetes.md#issue-new-keys), then update each app.

## Reach lemon8s from where the app runs

The chart's NetworkPolicy keeps every other pod out, and the Service isn't exposed outside the cluster. Pick the address that matches where the app runs.

**On the same host.** Keep the port-forward running and use `http://localhost:13308/v1`. An app in a Docker container must use the host's network, with `--network host`, because the port-forward listens only on the host's loopback address, which `host.docker.internal` doesn't reach. The port-forward ends when the pod restarts, such as after an upgrade, so start it again then, or keep it running with a loop:

```bash
while true; do kubectl -n lemonade port-forward svc/lemonade 13308 >/dev/null; sleep 2; done &
```

**On another computer you can SSH from,** such as a laptop: forward the port over SSH as [the playbook shows](../playbooks/lemonade-on-kubernetes.md#reach-it-from-another-computer), then use `http://localhost:13308/v1` there too.

**In the same cluster.** Use `http://lemonade.lemonade.svc:13308/v1`, and admit the app's pods with a NetworkPolicy of your own, as [Collect its metrics](../playbooks/lemonade-on-kubernetes.md#collect-its-metrics) does for Prometheus. This one admits every pod in the `open-webui` namespace; change the namespace to the app's. The port is the pod's, 13305, not the Service's:

```bash
kubectl -n lemonade apply -f - <<'YAML'
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: lemonade-open-webui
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
              kubernetes.io/metadata.name: open-webui
      ports:
        - port: 13305
          protocol: TCP
YAML
```

Kubernetes doesn't copy Secrets between namespaces, so give the app's namespace its own copy of the key:

```bash
kubectl -n open-webui create secret generic lemonade-api-key --from-literal=api-key="$(kubectl -n lemonade get secret lemonade-api-key -o jsonpath='{.data.api-key}' | base64 -d)"
```

**On another device on your network that can't use SSH,** such as Home Assistant OS on its own box: the port-forward can listen on the host's LAN address too. This widens who can reach lemon8s to everything on that network, and there's no TLS yet, so the key crosses the network in plain text. Use it only on a network you trust:

```bash
kubectl -n lemonade port-forward --address 127.0.0.1,<host's LAN IP> svc/lemonade 13308 >/dev/null &
```

The app then uses `http://<host's LAN IP>:13308/v1`. If the host runs a firewall, allow port 13308 from that device only.

## When an app can't connect

- **401 "Invalid or missing API key":** the app sent no key, or a different one. Copy the key again with the command above, with no trailing newline.
- **Connection refused:** the port-forward isn't running, or ended with the old pod. Start it again.
- **The model list is empty:** no model is downloaded yet. Load one, as the README's step 3 does.
- **Timeouts on the first request:** the model is still downloading or loading. Raise the app's timeout, or load the model first with `kubectl -n lemonade exec deploy/lemonade -- lemonade load <model>`.
- **Errors about the context length:** Lemonade's context is smaller than the prompt. Set a larger one with `--set settings.ctx_size=16384` in an [upgrade](../playbooks/lemonade-on-kubernetes.md#change-a-setting), within what the GPU's memory allows.

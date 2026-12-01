# Open WebUI

[Open WebUI](https://docs.openwebui.com) is a chat app in the browser. It lists every model lemon8s has downloaded and lets you pick one per chat. Start with [Connect apps to lemon8s](README.md) for the URL, key, and model names.

## Run it on the same host, in Docker

With the port-forward running:

```bash
docker run -d --name open-webui --network host --restart unless-stopped \
  -v open-webui:/app/backend/data \
  -e OPENAI_API_BASE_URL=http://localhost:13308/v1 \
  -e OPENAI_API_KEY="$(kubectl -n lemonade get secret lemonade-api-key -o jsonpath='{.data.api-key}' | base64 -d)" \
  -e ENABLE_OLLAMA_API=false \
  ghcr.io/open-webui/open-webui:main
```

Open `http://localhost:8080`, and create the first account, which becomes the admin. lemon8s's models appear in the model picker.

Open WebUI reads these variables only when it first starts. To change the URL or key later, use **Admin Panel > Settings > Connections**, or remove the `open-webui` volume to start over.

## Run it in the same cluster

Install [Open WebUI's Helm chart](https://github.com/open-webui/helm-charts) in its own namespace, pointed at the Service. First create the namespace with `kubectl create namespace open-webui`, then admit it and copy the key into it, as [Reach lemon8s from where the app runs](README.md#reach-lemon8s-from-where-the-app-runs) shows for an app in the same cluster. Then, with these values in `open-webui.yaml`:

```yaml
ollama:
  enabled: false
pipelines:
  enabled: false
openaiBaseApiUrl: http://lemonade.lemonade.svc:13308/v1
extraEnvVars:
  - name: OPENAI_API_KEY
    valueFrom:
      secretKeyRef:
        name: lemonade-api-key
        key: api-key
```

```bash
helm install open-webui open-webui --repo https://helm.openwebui.com --namespace open-webui -f open-webui.yaml
kubectl -n open-webui port-forward svc/open-webui 8080:80
```

The chart's value names change between releases, so check them with `helm show values open-webui --repo https://helm.openwebui.com` before you install.

## Set it up by hand instead

In an Open WebUI that's already running, go to **Admin Panel > Settings > Connections**, and under **OpenAI API** add a connection:

| Field | Value |
|-------|-------|
| URL | `http://localhost:13308/v1` |
| Key | the `api-key` |

Save, and **Verify Connection** should succeed.

## Search your documents

Open WebUI can use lemon8s for the embeddings behind its document search as well. In **Admin Panel > Settings > Documents**, set:

| Field | Value |
|-------|-------|
| Embedding Model Engine | OpenAI |
| API Base URL | `http://localhost:13308/v1` |
| API Key | the `api-key` |
| Embedding Model | `nomic-embed-text-v1-GGUF` |

The embedding model loads alongside the chat model, so it takes some of the GPU's memory too. Documents uploaded before the change must be indexed again.

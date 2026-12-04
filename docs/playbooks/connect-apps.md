# Connect apps to the gateway

Every app needs four things, which the steps of the playbook's [Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) produce, and which `l8s env` prints:

- **The URL,** `OPENAI_BASE_URL`, at an address the gateway's certificate names, as step 3 says. The chart's certificate, or cert-manager's, always names `localhost`, where `l8s forward` serves the gateway on your own computer.
- **A key,** `OPENAI_API_KEY`, from `l8s key create`, as step 5 issues it. The app acts as that key's person, at its tags, for everyone who uses the app.
- **A model name** from the install's [`models`](lemonade-on-kubernetes.md#declare-models).
- **The certificate,** at the path in `L8S_CA`, which the app trusts for this URL only, never system-wide.

## Open WebUI

[Open WebUI](https://github.com/open-webui/open-webui) is a chat app for the browser. Checked with Open WebUI 0.13.5, from its Helm chart 18.5.0, running in the cluster beside Lemonnetes, with its image pinned by digest in [deploy/open-webui/values.yaml](../../deploy/open-webui/values.yaml).

Open WebUI's server sends one key to the gateway for all of its users, so everyone who signs in to it acts as that key's person, at its tags. A key per person would need Open WebUI's direct connections, from each person's browser, and those need CORS, which the gateway doesn't serve yet ([More routes](../../ROADMAP.md#more-routes)). Until then, install one Open WebUI for each person, or for people who may share a key, each in a namespace of its own.

Run these with `kubectl` and Helm from a clone of the repository at the release's tag, as the agents playbook's [Run the demo](agents-with-coder.md#run-the-demo) makes, for Open WebUI's values, with the `l8s` CLI from the README's Try it moved into it:

1. Make a namespace for ana's Open WebUI, with the gateway's certificate and a key that goes straight into a Secret. `l8s env` saves the certificate and sets `L8S_CA` to its path:

   ```bash
   export L8S_KEY=$(./l8s key create --user ana --expires 30d)
   eval "$(./l8s env)"
   kubectl create namespace open-webui
   kubectl label namespace open-webui pod-security.kubernetes.io/enforce=restricted
   kubectl -n open-webui create configmap l8s-ca --from-file=ca.crt="$L8S_CA" --dry-run=client -o yaml | kubectl apply -f -
   printf '%s' "$L8S_KEY" | kubectl -n open-webui create secret generic l8s-key --from-file=key=/dev/stdin
   ```

   ```powershell
   $env:L8S_KEY = .\l8s.exe key create --user ana --expires 30d
   .\l8s.exe env | Invoke-Expression
   kubectl create namespace open-webui
   kubectl label namespace open-webui pod-security.kubernetes.io/enforce=restricted
   kubectl -n open-webui create configmap l8s-ca --from-file=ca.crt="$env:L8S_CA" --dry-run=client -o yaml | kubectl apply -f -
   @{apiVersion = "v1"; kind = "Secret"; metadata = @{name = "l8s-key"}; stringData = @{key = $env:L8S_KEY}} | ConvertTo-Json | kubectl -n open-webui create -f -
   ```

2. Install Open WebUI's chart, checked by its SHA-256. The first install downloads its 1.6 GB image:

   ```bash
   curl -fsSL -o open-webui-18.5.0.tgz https://helm.openwebui.com/open-webui-18.5.0.tgz
   echo "20f797d3daa89081aa96a8aea7bdf893029d6ec121e5b0af9d6c33a0e3385d53  open-webui-18.5.0.tgz" | sha256sum -c -
   helm install open-webui open-webui-18.5.0.tgz --namespace open-webui -f deploy/open-webui/values.yaml
   kubectl -n open-webui rollout status statefulset/open-webui --timeout=15m
   ```

   ```powershell
   curl.exe -fsSL -o open-webui-18.5.0.tgz https://helm.openwebui.com/open-webui-18.5.0.tgz
   if ((Get-FileHash open-webui-18.5.0.tgz).Hash -ne "20f797d3daa89081aa96a8aea7bdf893029d6ec121e5b0af9d6c33a0e3385d53") { throw "open-webui-18.5.0.tgz doesn't match its SHA-256" }
   helm install open-webui open-webui-18.5.0.tgz --namespace open-webui -f deploy/open-webui/values.yaml
   kubectl -n open-webui rollout status statefulset/open-webui --timeout=15m
   ```

3. Forward its port, open `http://localhost:8080`, and create the first account, which administers Open WebUI. Its model menu lists the models the key may use. On Windows, run the port-forward without `>/dev/null &`, in a second PowerShell window:

   ```bash
   kubectl -n open-webui port-forward svc/open-webui 8080:80 >/dev/null &
   ```

[values.yaml](../../deploy/open-webui/values.yaml) sets:

- **The URL and the key:** `openaiBaseApiUrl` is the gateway's address inside the cluster, which its certificate names, and the key comes from the `l8s-key` Secret. With `ENABLE_PERSISTENT_CONFIG` off, Open WebUI reads both again whenever it starts; a change in its **Admin Settings** lasts until then.
- **The certificate:** `AIOHTTP_CLIENT_SSL_CERT_FILE` names the CA file, and verification stays on. It's Open WebUI's one setting for every connection of its own that checks certificates: its server's aiohttp connections, to models, sign-in providers, webhooks, and the like, and its MCP client and other tool-server connections. Those then trust that file in place of the public CAs. It governs only which servers they trust; requests through Open WebUI's other HTTP clients, such as the requests library some web loaders use, keep the public CAs. The NetworkPolicy, below, is what limits what Open WebUI can reach.
- **No outside calls:** `OFFLINE_MODE` turns off update checks and model downloads, the image turns off telemetry, and `OLLAMA_BASE_URL` stops Open WebUI from looking for Ollama when it starts. On kind, through startup, sign-in, and a chat, its pod looked up only the gateway's name, and the browser loaded only from Open WebUI. Web search, image generation, sign-in through another provider, and the other features that call outside services stay off until an admin turns them on, and even then the NetworkPolicy blocks them.
- **The network:** a NetworkPolicy lets the pod reach cluster DNS and the gateway, nothing else, and lets nothing reach it. A port-forward still works, since it doesn't pass through NetworkPolicy. It names the gateway's namespace and release, `lemonade`; change them for another install.
- **The pod:** it runs under restricted Pod Security, without root, and keeps its accounts and chats on a 2 GiB volume.

After each answer, Open WebUI asks the model for the chat's title, tags, and follow-up questions, with the same key. Without `AIOHTTP_CLIENT_SSL_CERT_FILE`, the model menu is empty, and `kubectl -n open-webui logs statefulset/open-webui` shows `CERTIFICATE_VERIFY_FAILED`. To serve Open WebUI to others, give it an HTTPS address of its own, such as through its chart's `ingress` values, and add an `ingress` rule to the NetworkPolicy that admits your ingress controller's pods on port 8080. Make the first account before anyone else can reach it: whoever makes it administers Open WebUI and its key.

A key lasts at most `sessions.maxLifetimeDays`, 30 days by default. To replace it, close the old key, issue a new one into the Secret as in step 1, and restart Open WebUI:

```bash
kubectl -n open-webui get secret l8s-key -o jsonpath='{.data.key}' | base64 -d | ./l8s key close
kubectl -n open-webui delete secret l8s-key
export L8S_KEY=$(./l8s key create --user ana --expires 30d)
printf '%s' "$L8S_KEY" | kubectl -n open-webui create secret generic l8s-key --from-file=key=/dev/stdin
kubectl -n open-webui rollout restart statefulset/open-webui
```

```powershell
[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String((kubectl -n open-webui get secret l8s-key -o jsonpath='{.data.key}'))) | .\l8s.exe key close
kubectl -n open-webui delete secret l8s-key
$env:L8S_KEY = .\l8s.exe key create --user ana --expires 30d
@{apiVersion = "v1"; kind = "Secret"; metadata = @{name = "l8s-key"}; stringData = @{key = $env:L8S_KEY}} | ConvertTo-Json | kubectl -n open-webui create -f -
kubectl -n open-webui rollout restart statefulset/open-webui
```

When the gateway's certificate changes, run step 1's `l8s env` and ConfigMap lines again, then restart Open WebUI the same way. To remove Open WebUI, with its volume, accounts, and chats, close its key as above, then run `helm -n open-webui uninstall open-webui` and `kubectl delete namespace open-webui`.

## Continue

[Continue](https://github.com/continuedev/continue) is a coding assistant for VS Code and JetBrains. Checked with Continue 2.1.0 in VS Code 1.105.1, with the gateway at `localhost` through `l8s forward`.

Add the model to Continue's configuration file, `~/.continue/config.yaml`, or `%USERPROFILE%\.continue\config.yaml` on Windows, which Continue opens from its settings. A new file looks like this, with what `l8s env` prints: `OPENAI_BASE_URL` as `apiBase`, `OPENAI_API_KEY` as `apiKey`, and the full path in `L8S_CA` as `caBundlePath`:

```yaml
name: Lemonnetes
version: 1.0.0
schema: v1
models:
  - name: Qwen3-0.6B
    provider: openai
    model: Qwen3-0.6B
    apiBase: https://localhost:13308/v1
    apiKey: <the key>
    roles: [chat, edit, apply]
    requestOptions:
      caBundlePath: /home/ana/.config/l8s/ca-lemonade-lemonade.pem
```

The file holds the key, so only you should read it. `caBundlePath` adds the certificate to the public CAs for this model's requests only; Continue's other models and connections don't trust it. Without it, the chat fails with "Connection error.", since Continue can't verify the gateway's certificate.

Chat works through the gateway's `/v1/chat/completions`, and so do edits and applies, which use chat. Autocomplete doesn't yet: it needs `/v1/completions`, which the gateway doesn't serve ([More routes](../../ROADMAP.md#more-routes)). Codebase indexing needs embeddings, which the gateway serves from an engine of an embedding model; it hasn't been tried with Continue.

## n8n

[n8n](https://github.com/n8n-io/n8n) runs workflows whose AI nodes call an OpenAI-compatible API. Checked with n8n 2.49.9, in its container image, on Linux. These steps need Docker on Linux: on Windows, a container on the host's network can't reach `l8s forward` running on Windows.

1. With the person's key in `L8S_KEY`, start n8n with the certificate mounted read-only and named by `NODE_EXTRA_CA_CERTS`. Through the host's network, n8n reaches the gateway at the host's address or, while `l8s forward` runs, at `localhost`, and serves only this computer, at `http://localhost:5678`. The last two settings stop it from sending usage data to n8n and checking for updates:

   ```bash
   eval "$(./l8s env)"
   docker run -d --name n8n --network host -v n8n_data:/home/node/.n8n -v "$L8S_CA:/l8s-ca.pem:ro" -e NODE_EXTRA_CA_CERTS=/l8s-ca.pem \
     -e N8N_LISTEN_ADDRESS=127.0.0.1 -e N8N_DIAGNOSTICS_ENABLED=false -e N8N_VERSION_NOTIFICATIONS_ENABLED=false \
     docker.n8n.io/n8nio/n8n:2.49.9@sha256:ad0b4e4601b7bdc1bcf21aa19532001536e6db37410854a5bd8558351f08eeea
   ```

2. Open n8n, make its owner account, and add an **OpenAI** credential, with `OPENAI_API_KEY` as its **API Key** and `OPENAI_BASE_URL` as its **Base URL**.
3. Make a workflow of a **When chat message received** trigger and a **Basic LLM Chain**, whose model is an **OpenAI Chat Model** with that credential and `Qwen3-0.6B` from its list. **Open chat** sends it a message.

`NODE_EXTRA_CA_CERTS` adds the certificate to Node's public CAs for every connection n8n makes, not only the gateway's. With the chart's own certificate, that trusts the gateway's certificate alone; with cert-manager, a CA that may vouch only for the gateway's names and addresses. Without it, the chat answers "Error in workflow", and the model node shows "unable to verify the first certificate".

The OpenAI Chat Model calls the gateway's `/v1/responses`, or with its **Use Responses API** off, `/v1/chat/completions`; both work. Its list shows only the models the key's tags may use. A credential holds one person's key, so every workflow that uses it acts as that person, at the key's tags.

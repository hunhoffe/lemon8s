# Give keys shared tools

With tools on, the gateway serves MCP at `/mcp`, and each key sees and calls only the tools approved for every one of its tags ([design.md](../design.md#tools)). The code runner runs each call's Python program or shell script in a new sandbox with no network, deleted after the call. The docs fetcher reads the sites you list, for public keys only.

## Turn tools on

1. A cluster admin installs agent-sandbox v1.0.12 once, from its release manifest, checked by SHA-256, with its controller's image pinned by digest:

   ```bash
   curl -fsSL -O https://github.com/kubernetes-sigs/agent-sandbox/releases/download/v1.0.12/sandbox-with-extensions.yaml
   echo "1fe83dff2536a643edf7d001c4585d77155176f6d570204f408159d9ac9d0fe5  sandbox-with-extensions.yaml" | sha256sum -c
   sed 's#image: registry.k8s.io/agent-sandbox/agent-sandbox-controller:v1.0.12$#&@sha256:b0ee91a42129919179baf5f429979fee3ab1a3dac6855110b4648a6ff4b44103#' sandbox-with-extensions.yaml > agent-sandbox.yaml
   kubectl apply --server-side -f agent-sandbox.yaml
   kubectl -n agent-sandbox-system create configmap agent-sandbox-config --from-literal=allowed-label-domains=l8s.io
   kubectl -n agent-sandbox-system rollout restart deploy/agent-sandbox-controller
   ```

   The ConfigMap lets the code runner label each sandbox's pod `l8s.io/caller-kind`; without it, no sandbox starts, and each call fails after a minute with agent-sandbox's reason.

2. Turn tools on, with the tags whose data the code runner may receive; without tags, it serves public keys only. A cluster admin who applies the cluster-scoped objects for a [namespace admin](other-distributions.md#install-as-a-namespace-admin) applies them again with these values:

   ```bash
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set tools.enabled=true --set "tools.codeRunner.approvedFor={finance}"
   kubectl -n lemonade get tools
   ```

   `get tools` shows each Tool's tags and readiness; `kubectl -n lemonade describe tool code-runner` says whom it serves, or why control refuses it. A Tool's tags can't change: run `kubectl -n lemonade delete tool code-runner`, then upgrade with the new ones.

   On [several hosts](several-hosts.md), the code runner, the docs fetcher, and their sandboxes and proxy run on the server, from images imported there; agentgateway's public image runs on any host.

3. Give the person their key and certificate as [Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) step 6 does, with the key in `L8S_KEY`. The tools are at `l8s env`'s `OPENAI_BASE_URL`, with `/mcp` in place of `/v1`. The code runner's tool is `code-runner_run`.
   - **Claude Code:** run these in the shell that then starts it. The single quotes leave `${L8S_KEY}` for Claude Code to expand, so its configuration holds no key; `claude mcp list` then shows the server connected, as with Claude Code 2.1.316. `${ANTHROPIC_AUTH_TOKEN}` gets a 401, since Claude Code leaves credential variables empty in MCP headers. In a Coder workspace from the agents playbook's [template](../../deploy/coder/template/main.tf), `L8S_KEY` is already set, and the tools are at `$ANTHROPIC_BASE_URL/mcp`.

     ```bash
     export L8S_KEY=<their key>
     eval "$(l8s env)"
     claude mcp add --transport http -s user l8s "${OPENAI_BASE_URL%/v1}/mcp" --header 'Authorization: Bearer ${L8S_KEY}'
     ```

     On Windows, in PowerShell:

     ```powershell
     $env:L8S_KEY = '<their key>'
     .\l8s.exe env | Invoke-Expression
     claude mcp add --transport http -s user l8s "$($env:OPENAI_BASE_URL -replace '/v1$', '')/mcp" --header 'Authorization: Bearer ${L8S_KEY}'
     ```

   - **Open WebUI,** 0.6.31 or newer: in Settings, Admin, Integrations, under External Tool Servers, add a connection of type MCP (Streamable HTTP), with the URL, and Bearer auth with the key. Everyone using the connection works at its key's tags, so limit it to the people cleared for them, with its access control.

4. To let public keys read documentation, list the sites the docs fetcher may read; with none, the default, there's no docs fetcher, and nothing reaches the internet for it. `kubernetes.io` matches that host alone, and `*.kubernetes.io` every name under it. Save this as `docs-fetch.yaml`:

   ```yaml
   tools:
     docsFetch:
       image: l8s-docs-fetch:dev
       hosts: [kubernetes.io, helm.sh, docs.github.com]
   ```

   Build its image, hand it to your cluster, and upgrade. On K3s, as `l8s install` set it up:

   ```bash
   docker build -t l8s-docs-fetch:dev deploy/docs-fetch
   docker save l8s-docs-fetch:dev | sudo k3s ctr images import -
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values -f docs-fetch.yaml
   ```

   On other distributions, load the image as [Load an image](other-distributions.md#load-an-image) shows, in place of the second line. On Windows, in PowerShell, build it where Rancher Desktop's Kubernetes finds it:

   ```powershell
   nerdctl --namespace k8s.io build -t l8s-docs-fetch:dev deploy/docs-fetch
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values -f docs-fetch.yaml
   ```

   Its tool, `docs-fetch_fetch`, names the listed sites in its description, and returns a page as Markdown, over HTTPS, 5,000 characters at a time. A page a site's robots.txt disallows comes back as an error. On kubernetes.io and helm.sh, the Markdown keeps no links, so a model reaches another page only by a URL it knows, or through the `raw` argument, which returns HTML. The tool doesn't search, but docs.github.com's search answers a fetch in JSON, such as `https://docs.github.com/api/search/v1?query=workflow%20syntax&version=free-pro-team@latest&language=en&client_name=lemonnetes`; kubernetes.io's and helm.sh's run only in the browser.

## Add a tool of your own

Run its MCP server, in MCP's streamable HTTP, as a Deployment and Service in the gateway's namespace, with `l8s.io/tool-server: "true"` on its pods, so agentgateway reaches them, and its own NetworkPolicy for what else it reaches. Then declare it:

```yaml
apiVersion: l8s.io/v1alpha1
kind: Tool
metadata: {name: notes}
spec:
  server: {service: {name: notes}, port: 8000, path: /mcp}
  capabilities: {internet: false, credential: false, sideEffects: false}
  approvedFor: [finance]
  isolation: perCall
```

Its tools appear as `notes_<tool>`. An optional `descriptions`, keyed by the server's tool names, replaces their descriptions, and can change in place. A tool with `internet: true` serves public keys only, whatever its tags. Control refuses `isolation: perLabel` unless `internet: true`.

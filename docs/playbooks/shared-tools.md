# Give keys shared tools

With tools on, the gateway serves MCP at `/mcp`, and each key sees and calls only the tools approved for every one of its tags. The chart's first tool is the code runner, which runs a Python program or a shell script in a sandbox of its own for each call, with no network, and deletes it after. The second, the docs fetcher, fetches pages from the sites you list, for public keys only. [design.md](../design.md#tools) describes how.

## Turn tools on

1. A cluster admin installs agent-sandbox v1.0.12 once, from its release's manifest, checked against the SHA-256 CI uses, with its controller's image pinned by digest:

   ```bash
   curl -fsSL -O https://github.com/kubernetes-sigs/agent-sandbox/releases/download/v1.0.12/sandbox-with-extensions.yaml
   echo "1fe83dff2536a643edf7d001c4585d77155176f6d570204f408159d9ac9d0fe5  sandbox-with-extensions.yaml" | sha256sum -c
   sed 's#image: registry.k8s.io/agent-sandbox/agent-sandbox-controller:v1.0.12$#&@sha256:b0ee91a42129919179baf5f429979fee3ab1a3dac6855110b4648a6ff4b44103#' sandbox-with-extensions.yaml > agent-sandbox.yaml
   kubectl apply --server-side -f agent-sandbox.yaml
   kubectl -n agent-sandbox-system create configmap agent-sandbox-config --from-literal=allowed-label-domains=l8s.io
   kubectl -n agent-sandbox-system rollout restart deploy/agent-sandbox-controller
   ```

   The ConfigMap lets the code runner label each sandbox's pod with its caller's kind, `l8s.io/caller-kind`; without it, no sandbox starts, and each call fails after a minute with agent-sandbox's reason.

2. Turn tools on, with the tags whose data the code runner may receive; without tags, it serves public keys only. A cluster admin who applies the chart's cluster-scoped objects for a namespace admin, as [Install as a namespace admin](other-distributions.md#install-as-a-namespace-admin) says, does so again with these values, since the sandboxes' namespace, `lemonade-sandboxes`, is among them:

   ```bash
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set tools.enabled=true --set "tools.codeRunner.approvedFor={finance}"
   kubectl -n lemonade get tools
   ```

   `get tools` shows each Tool's tags and whether it's ready; `kubectl -n lemonade describe tool code-runner` says whom it serves, or why control refuses it. A Tool's tags can't change: to change the code runner's, run `kubectl -n lemonade delete tool code-runner`, then upgrade with the new ones.

   On [several hosts](several-hosts.md), the code runner runs on the server, beside the gateway, since it runs from the gateway's image, which you imported there, and so do its sandboxes. agentgateway's image is public, so its pod pulls it wherever it lands.

3. Give the person their key and the certificate as [Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) step 6 does: with the key in `L8S_KEY`, `l8s env` sets `OPENAI_BASE_URL`, `L8S_CA`, and `NODE_EXTRA_CA_CERTS`. Apps reach the tools at the same address, at `/mcp` in place of `/v1`. The code runner's tool is `code-runner_run`.
   - **Claude Code:** run the commands below in the shell that then starts it. The single quotes keep `${L8S_KEY}` for Claude Code to fill in when it connects, so its configuration holds no key; `claude mcp list` then shows the server as connected, as Claude Code 2.1.316 did. Claude Code leaves credential variables such as `ANTHROPIC_AUTH_TOKEN` empty in an MCP server's headers, as its documentation says: with the same key in both, `${ANTHROPIC_AUTH_TOKEN}` got a 401 and `${L8S_KEY}` connected. In a Coder workspace from the agents playbook's [template](../../deploy/coder/template/main.tf), `L8S_KEY` is already set, and the tools are at `$ANTHROPIC_BASE_URL/mcp`.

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

   - **Open WebUI,** 0.6.31 or newer: in Settings, Admin, Integrations, under External Tool Servers, add a connection of type MCP (Streamable HTTP), with the URL, and Bearer auth with the key. The connection holds one key for everyone who uses it, so everyone works at its tags: give it to only the people cleared for them, with the connection's access control.

4. To let public keys read documentation, list the sites the docs fetcher may read. With no sites, the default, there's no docs fetcher, and nothing reaches the internet for it. A name, such as `kubernetes.io`, matches that host alone, and `*.kubernetes.io` every name under it. Save this as `docs-fetch.yaml`:

   ```yaml
   tools:
     docsFetch:
       image: l8s-docs-fetch:dev
       hosts: [kubernetes.io, helm.sh, docs.github.com]
   ```

   Build the docs fetcher's image, hand it to your cluster, and upgrade. On K3s, as `l8s install` set it up:

   ```bash
   docker build -t l8s-docs-fetch:dev deploy/docs-fetch
   docker save l8s-docs-fetch:dev | sudo k3s ctr images import -
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values -f docs-fetch.yaml
   ```

   On kind, run `kind load docker-image l8s-docs-fetch:dev` in place of the second line, and on other distributions, the command for yours in [Load an image](other-distributions.md#load-an-image). On Windows, in PowerShell, `nerdctl` builds the image where Rancher Desktop's Kubernetes finds it, so nothing needs loading; an image built elsewhere loads with `nerdctl --namespace k8s.io load -i <archive>`:

   ```powershell
   nerdctl --namespace k8s.io build -t l8s-docs-fetch:dev deploy/docs-fetch
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values -f docs-fetch.yaml
   ```

   On [several hosts](several-hosts.md), the docs fetcher and its proxy run on the server, beside the gateway, so import the image there.

   Its tool is `docs-fetch_fetch`, and its description names the listed sites, so a model knows where it may look. It returns a page as Markdown, 5,000 characters at a time. It fetches over HTTPS only, through a proxy that connects only to the listed hosts, and keys with tags neither list nor call it. It honors each site's robots.txt, so a page that a site's robots.txt disallows comes back as an error. On kubernetes.io and helm.sh, the Markdown keeps no links, so a model reaches another page only by a URL it already knows, or through the tool's `raw` argument, which returns the page's HTML. It searches nothing itself, but docs.github.com's own search answers a fetch, in JSON, such as `https://docs.github.com/api/search/v1?query=workflow%20syntax&version=free-pro-team@latest&language=en&client_name=lemonnetes`; kubernetes.io's and helm.sh's search run in the browser, so a fetch of them finds nothing.

## Add a tool of your own

Run its MCP server, in MCP's streamable HTTP, as a Deployment and Service in the gateway's namespace, with `l8s.io/tool-server: "true"` on its pods, so agentgateway reaches them, and a NetworkPolicy of its own for what else it reaches. Then declare it:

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

Its tools appear as `notes_<tool>`. An optional `descriptions`, by the server's name for each tool, replaces the description the server gives it, and can change in place. A tool with `internet: true` serves public keys only, whatever its tags. Until it's built, control refuses `isolation: perLabel` for a tool without `internet: true`.

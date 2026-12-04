<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/brand/wordmark.dark.svg">
    <img alt="Lemonnetes" src="docs/assets/brand/wordmark.light.svg" width="440">
  </picture>
</h1>

<h3 align="center">Refreshingly orchestrated local AI</h3>

Goal: one private AI endpoint for your team, with the easy deployment of Lemonade and the controls and scale of Kubernetes.

> [!WARNING]
> Lemonnetes is an experimental prototype. Expect breaking changes, and don't rely on Lemonnetes.

**Lemonnetes** is said like the end of Kubernetes; **l8s** is its short form, as k8s is for Kubernetes.

Lemonnetes runs [Lemonade](https://github.com/lemonade-sdk/lemonade)'s server on Kubernetes, on one host or several. People and their agents connect any OpenAI-compatible app to its gateway:

- **A key per person,** over HTTPS.
- **An engine per set of data tags,** so conversations with different tags never share one.
- **Agents on the cluster:** each person gets a [Coder](https://coder.com) workspace in the browser, a locked-down pod where Claude Code reaches only the gateway, Coder, and cluster DNS.
- **No cloud:** Lemonade never reaches the internet; a separate Job downloads its models.

Lemonade serves from a GPU (Vulkan, ROCm, or CUDA), an NPU, or the CPU; Lemonnetes aims to run wherever Lemonade does. It's tested with [K3s](https://k3s.io) on a Strix Halo (Ryzen AI Max+ 395), on Lemonade's Vulkan, ROCm, and CPU backends.

After the first release, the [roadmap](ROADMAP.md) plans answers that stop once their key, clearance, or engine no longer allows them; more hosts behind one URL; agents in microVMs; and NPUs.

## Try it

On Linux, with an AMD GPU, the steps need `curl`, `git`, Helm, and Docker, and:

- `kernel.yama.ptrace_scope` of 1 or more (Ubuntu's default), so an engine can't read another's memory through ptrace. `l8s install` stops at 0; without Yama, Lemonade logs a warning.
- Port 13308. A Lemonade already on the host keeps 13305, but the two share the GPU's memory with nothing dividing it.

On Windows, Lemonnetes runs on the CPU in [Rancher Desktop](https://docs.rancherdesktop.io/getting-started/installation/), which needs Windows 11 or Windows Server 2025 with WSL installed, and brings Helm and `nerdctl`. Choose containerd as its container engine. WSL2 offers no NPU, and the GPU only as `/dev/dxg`, which doesn't work in pods yet. For other distributions, see [Run it on other distributions](docs/playbooks/other-distributions.md).

1. Build the `l8s` CLI and the gateway's image, until the first release publishes them. On Linux:

   ```bash
   git clone https://github.com/lemonade-sdk/lemonnetes && cd lemonnetes
   docker build --target cli --output . crates
   docker build -t l8s-gateway:dev crates
   docker save l8s-gateway:dev -o gateway.tar
   ```

   On Windows, in PowerShell, `nerdctl` builds the image where Rancher Desktop's Kubernetes finds it:

   ```powershell
   git clone https://github.com/lemonade-sdk/lemonnetes; cd lemonnetes
   nerdctl build --target cli-windows --output type=local,dest=. crates
   nerdctl --namespace k8s.io build -t l8s-gateway:dev crates
   ```

2. Install Lemonnetes with a model from the chart's [catalog](deploy/chart/lemonnetes/catalog.yaml), which pins each file by SHA-256. On Linux, `l8s install` first installs K3s, without its bundled ingress, and AMD's GPU device plugin; on Windows, it starts Rancher Desktop's Kubernetes. A Job downloads the model and its llama.cpp build; Lemonade then runs offline behind the gateway's HTTPS. sudo only runs K3s's install script, copies its kubeconfig, and hands it the gateway's image; `--dry-run` prints every step instead.

   ```bash
   ./l8s install --chart deploy/chart/lemonnetes --model Qwen3-4B-Instruct-2507 --gateway-image l8s-gateway:dev --image-archive gateway.tar
   ```

   ```powershell
   .\l8s.exe install --chart deploy/chart/lemonnetes --model Qwen3-4B-Instruct-2507 --gateway-image l8s-gateway:dev
   ```

   `l8s logs download -f` shows the download's progress; `l8s status` shows what isn't ready, and why.

3. Give `ana` a key and connect an app; `l8s env` sets the gateway's URL, the key, and the certificate to trust. On Linux, the gateway serves at the host's address. On Windows, first run `.\l8s.exe forward` in a second PowerShell window, in the same folder; it serves the gateway at `localhost` until you close it or press Ctrl+C. The first request loads the model, so it's slower:

   ```bash
   ./l8s user add ana
   export L8S_KEY=$(./l8s key create --user ana)
   eval "$(./l8s env)"
   curl --cacert "$L8S_CA" "$OPENAI_BASE_URL/chat/completions" -H "Authorization: Bearer $OPENAI_API_KEY" -H "Content-Type: application/json" \
     -d '{"model": "Qwen3-4B-Instruct-2507", "messages": [{"role": "user", "content": "Hello"}]}'
   ```

   ```powershell
   .\l8s.exe user add ana
   $env:L8S_KEY = .\l8s.exe key create --user ana
   .\l8s.exe env | Invoke-Expression
   '{"model": "Qwen3-4B-Instruct-2507", "messages": [{"role": "user", "content": "Hello"}]}' |
     curl.exe --cacert $env:L8S_CA "$env:OPENAI_BASE_URL/chat/completions" -H "Authorization: Bearer $env:OPENAI_API_KEY" -H "Content-Type: application/json" -d '@-'
   ```

   The OpenAI SDKs read these variables; other apps take the URL, key, and model name as settings. Trust `L8S_CA` for this URL only, never system-wide; [Give each person a key](docs/playbooks/lemonade-on-kubernetes.md#give-each-person-a-key) shows how per app.

## Learn more

- [Run Lemonade on Kubernetes](docs/playbooks/lemonade-on-kubernetes.md): settings, keys, and uninstalling, with links to the playbooks for [models](docs/playbooks/models.md), [several hosts](docs/playbooks/several-hosts.md), [shared tools](docs/playbooks/shared-tools.md), [other distributions](docs/playbooks/other-distributions.md), and [troubleshooting](docs/playbooks/troubleshooting.md).
- [Host agents with Coder](docs/playbooks/agents-with-coder.md): Claude Code for each person, from [deploy/coder](deploy/coder).
- [Connect apps to the gateway](docs/playbooks/connect-apps.md): Open WebUI, Continue, and n8n.
- [Watch the hosts on a dashboard](docs/playbooks/dashboards.md): each host's GPU, CPU, and memory, and the gateway's traffic, from [deploy/monitoring](deploy/monitoring).
- [Run the demo](docs/playbooks/run-the-demo.md): Open WebUI reading documentation, Claude Code fixing an issue, and the dashboard, on several hosts.
- [How Lemonnetes works, and why](docs/design.md), [Security](docs/security.md), and [Findings](docs/findings.md), the measurements behind the design.

## Contributing

Ask in an issue or on [Lemonade's Discord](https://discord.gg/5xXzkMu8Zk). See [CONTRIBUTING.md](.github/CONTRIBUTING.md), [SECURITY.md](.github/SECURITY.md) for vulnerabilities, and the [Code of Conduct](.github/CODE_OF_CONDUCT.md).

## License

Lemonnetes is licensed under the [Apache License 2.0](LICENSE). [THIRD-PARTY.md](THIRD-PARTY.md) lists the third-party code in each release and the licenses of the docs' models.

<p align="center">
  <img alt="Capt. Lemon, the Lemonnetes captain, waving and steering a ship's wheel" title="Capt. Lemon" src="docs/assets/brand/mascot.svg" width="120">
  <br>
  <sub>Made with ❤️ for the open source community.</sub>
</p>

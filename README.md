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

**Lemonnetes** is said like the end of Kubernetes, and **l8s** is its short form, as k8s is for Kubernetes.

Today Lemonnetes runs [Lemonade](https://github.com/lemonade-sdk/lemonade)'s server on Kubernetes, on one host or several. People and their AI agents connect with any OpenAI-compatible app, through its gateway: each person gets a key of their own over HTTPS, and conversations with different tags of data run on different engines. Lemonade serves models from a GPU, through Vulkan, ROCm, or CUDA, from an NPU, or from the CPU, and Lemonnetes aims to run wherever Lemonade does. So far it's tested with [K3s](https://k3s.io), a lightweight Kubernetes, on a Strix Halo (Ryzen AI Max+ 395), with Lemonade's Vulkan, ROCm, and CPU backends.

Lemonnetes also hosts agents. Each person gets a workspace in their browser, hosted by [Coder](https://coder.com) in a locked-down pod, where an agent such as Claude Code runs. Every model call goes through the gateway to Lemonade on the host's GPU: no cloud model is called, and the workspace reaches only the gateway, Coder, and cluster DNS. Lemonade itself never reaches the internet: a separate job downloads its models.

The [roadmap](ROADMAP.md) plans what comes next: answers that stop as soon as their key, their person's clearance, or their engine no longer allows them; more hosts behind the same URL; agents in microVMs; and NPUs as well as GPUs.

## Try it

On Linux, these steps use K3s with an AMD GPU, and need `curl` and Helm. The host's `kernel.yama.ptrace_scope` must be 1 or more, as on Ubuntu by default, so an engine can't read another engine's memory through ptrace: `l8s install` stops at 0, and on a kernel without Yama, Lemonade starts with a warning in its log. Lemonnetes uses port 13308, so a Lemonade already running on the host can keep its 13305. The two then share the GPU's memory, with nothing dividing it, so either can take memory the other needs.

On Windows, Lemonnetes runs on the CPU in [Rancher Desktop](https://docs.rancherdesktop.io/getting-started/installation/), which needs Windows 11 or Windows Server 2025, with WSL installed first, and comes with Helm; when it first starts, choose containerd as the container engine. WSL2 offers the GPU only as `/dev/dxg`, which doesn't work in pods yet, and doesn't offer the NPU. For other distributions, see [Run it on other distributions](docs/playbooks/lemonade-on-kubernetes.md#run-it-on-other-distributions).

1. Download the `l8s` CLI from the release, and check it against the release's `SHA256SUMS`. On Linux, on amd64:

   ```bash
   curl -fsSLO https://github.com/lemonade-sdk/lemonnetes/releases/download/v0.1.0-alpha/l8s-linux-amd64
   curl -fsSLO https://github.com/lemonade-sdk/lemonnetes/releases/download/v0.1.0-alpha/SHA256SUMS
   sha256sum -c SHA256SUMS --ignore-missing
   mv l8s-linux-amd64 l8s && chmod +x l8s
   ```

   On Windows, in PowerShell, on x64:

   ```powershell
   curl.exe -fsSLO https://github.com/lemonade-sdk/lemonnetes/releases/download/v0.1.0-alpha/l8s-windows-amd64.exe
   curl.exe -fsSLO https://github.com/lemonade-sdk/lemonnetes/releases/download/v0.1.0-alpha/SHA256SUMS
   $sum = (Select-String -Path SHA256SUMS -Pattern ' l8s-windows-amd64\.exe$').Line.Split(' ')[0]
   if ((Get-FileHash l8s-windows-amd64.exe).Hash -ne $sum) { throw 'l8s-windows-amd64.exe differs from SHA256SUMS' }
   Move-Item l8s-windows-amd64.exe l8s.exe
   ```

   The release also has the CLI for arm64 and for macOS. `SHA256SUMS` comes from the same release, so it catches a damaged download; to check that the release's workflow built a file, [verify the release](.github/RELEASING.md#verify-a-release).

2. Install Lemonnetes with a model from the chart's [catalog](deploy/chart/lemonnetes/catalog.yaml), which pins each file by its SHA-256. On Linux, `l8s install` first installs K3s, without its bundled ingress, and AMD's GPU device plugin; on Windows, it starts Rancher Desktop's Kubernetes. Helm installs the released chart from ghcr.io, by its exact version, since every release is an alpha, and the chart pins the gateway's image by its digest. Lemonade runs offline: a Job downloads the model and the llama.cpp build that runs it, and then Lemonade starts. The gateway serves it over HTTPS, with a certificate of its own. With `--dry-run`, `l8s install` prints every step instead; sudo runs only K3s's install script, and copies K3s's kubeconfig for you.

   ```bash
   ./l8s install --chart oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha --model Qwen3-4B-Instruct-2507
   ```

   ```powershell
   .\l8s.exe install --chart oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha --model Qwen3-4B-Instruct-2507
   ```

   `l8s logs download -f` shows the download's progress, and `l8s status` shows what isn't ready, and why.

3. Give a person, here `ana`, a key, and connect an app with the gateway's URL, the key, and the certificate to trust, which `l8s env` sets. On Linux, the gateway serves at the host's address. On Windows, first run `.\l8s.exe forward` in a second PowerShell window, in the same folder: it serves the gateway at `localhost` until you press Ctrl+C or close the window. The first request loads the model, so it takes longer:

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

   The OpenAI SDKs read these variables, and other apps take the same URL, key, and model name in their settings. Have each trust the certificate in `L8S_CA` for this URL only, never system-wide, as the playbook's [Give each person a key](docs/playbooks/lemonade-on-kubernetes.md#give-each-person-a-key) shows per app.

The [Run Lemonade on Kubernetes](docs/playbooks/lemonade-on-kubernetes.md) playbook compares this with Lemonade on its own and covers changing settings, giving each person a key, with tags of data, running without the gateway, issuing new keys, uninstalling, troubleshooting, and common questions.

[Host agents with Coder](docs/playbooks/agents-with-coder.md) runs Claude Code for each person on the cluster, with every model call going through the gateway.

[Watch the hosts on a dashboard](docs/playbooks/dashboards.md) installs Prometheus and Perses to show each host's GPU, CPU, and memory, and the requests and tokens through the gateway.

[Run the demo](docs/playbooks/run-the-demo.md) takes several hosts to the demo: a chat in Open WebUI that reads documentation through the docs fetcher, Claude Code fixing an issue with the help of the code runner, and a dashboard of the hosts and the gateway.

To run Lemonnetes from a clone of this repository instead, with the gateway's image and the CLI built from it, as contributors do, see [CONTRIBUTING.md](.github/CONTRIBUTING.md#run-it-from-a-clone).

## Learn more

- [How Lemonnetes works, and why](docs/design.md): each piece of the first release, the reason for it, and the measurement behind it.
- [Security](docs/security.md): how Lemonnetes keeps people's data apart, and the risks it doesn't close.
- [Findings](docs/findings.md): the measurements behind the design, with their conditions and limits.
- [Roadmap](ROADMAP.md): what's planned after the first release, and what brings each piece in.
- Playbooks: [Run Lemonade on Kubernetes](docs/playbooks/lemonade-on-kubernetes.md); [Host agents with Coder](docs/playbooks/agents-with-coder.md), with its files in [deploy/coder](deploy/coder); [Connect apps to the gateway](docs/playbooks/connect-apps.md); and [Watch the hosts on a dashboard](docs/playbooks/dashboards.md), with its files in [deploy/monitoring](deploy/monitoring).

## Contributing

Questions and ideas are welcome in an issue or on [Lemonade's Discord](https://discord.gg/5xXzkMu8Zk). See [CONTRIBUTING.md](.github/CONTRIBUTING.md), report vulnerabilities as [SECURITY.md](.github/SECURITY.md) describes, and follow the [Code of Conduct](.github/CODE_OF_CONDUCT.md).

## License

Lemonnetes is an open-source project, licensed under the [Apache License 2.0](LICENSE).

[THIRD-PARTY.md](THIRD-PARTY.md) lists the third-party code in what each release publishes, and the licenses of the models the docs use.

<p align="center">
  <img alt="Capt. Lemon, the Lemonnetes captain, waving and steering a ship's wheel" title="Capt. Lemon" src="docs/assets/brand/mascot.svg" width="120">
  <br>
  <sub>Made with ❤️ for the open source community.</sub>
</p>

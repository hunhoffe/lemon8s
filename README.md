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

Today Lemonnetes runs [Lemonade](https://github.com/lemonade-sdk/lemonade)'s server on Kubernetes, on one host. People and their AI agents connect with any OpenAI-compatible app, through its gateway, which you build from this repository until the first release publishes its image: each person gets a key of their own over HTTPS, and conversations with different tags of data run on different engines. Lemonade serves models from a GPU, through Vulkan, ROCm, or CUDA, from an NPU, or from the CPU, and Lemonnetes aims to run wherever Lemonade does. So far it's tested with [K3s](https://k3s.io), a lightweight Kubernetes, on a Strix Halo (Ryzen AI Max+ 395), with Lemonade's Vulkan, ROCm, and CPU backends.

Lemonnetes also hosts agents. Each person gets a workspace in their browser, hosted by [Coder](https://coder.com) in a locked-down pod, where an agent such as Claude Code runs. Every model call goes through the gateway to Lemonade on the host's GPU: no cloud model is called, and the workspace reaches only the gateway, Coder, and cluster DNS. Lemonade itself never reaches the internet: a separate job downloads its models.

After the first release, the [roadmap](ROADMAP.md) plans answers that stop as soon as their key, their person's clearance, or their engine no longer allows them; more hosts behind the same URL; agents in microVMs; and NPUs as well as GPUs.

## Try it

These steps use K3s on Linux with an AMD GPU, and need `curl`, `git`, Helm, Docker, and `jq`. For Windows, see [Run it on Windows](docs/playbooks/lemonade-on-kubernetes.md#run-it-on-windows), and for other distributions, [Run it on other distributions](docs/playbooks/lemonade-on-kubernetes.md#run-it-on-other-distributions). The host's `kernel.yama.ptrace_scope` must be 1 or more, as on Ubuntu by default, so an engine can't read another engine's memory through ptrace; `sysctl kernel.yama.ptrace_scope` shows it. Lemonade's pod refuses to start at 0, and on a kernel without Yama, starts with a warning in its log. Lemonnetes uses port 13308, so a Lemonade already running on the host can keep its 13305. The two then share the GPU's memory, with nothing dividing it, so either can take memory the other needs.

1. Install K3s without its bundled ingress, which Lemonnetes doesn't use, then [Helm](https://helm.sh/docs/intro/install/) and AMD's GPU device plugin:

   ```bash
   curl -sfL https://raw.githubusercontent.com/k3s-io/k3s/v1.37.2+k3s1/install.sh |
     INSTALL_K3S_VERSION=v1.37.2+k3s1 INSTALL_K3S_EXEC="--disable=traefik" sh -
   (umask 077 && mkdir -p ~/.kube && sudo k3s kubectl config view --raw > ~/.kube/k3s.yaml)
   export KUBECONFIG=~/.kube/k3s.yaml
   helm install amd-gpu amd-gpu --repo https://rocm.github.io/k8s-device-plugin --version 0.22.0 \
     --namespace kube-system --set dp.image.tag=1.31.0.9@sha256:26212c665aab415019cfca7a7f1a5c495a306c1e1e03c88f67dfcfda8e81b6e5
   ```

2. Until the first release publishes the image, build the gateway's image and the `l8s` CLI, which issues keys, from this repository, and load the image into K3s:

   ```bash
   git clone https://github.com/lemonade-sdk/lemonnetes && cd lemonnetes
   docker build -t l8s-gateway:dev crates
   docker build --target cli --output . crates
   docker save l8s-gateway:dev | sudo k3s ctr images import -
   ```

3. Install Lemonnetes with a model from the chart's [catalog](deploy/chart/lemonnetes/catalog.yaml), which pins each file by its SHA-256, letting its pod open the GPU through the host's render group, and wait for it. Lemonade runs offline: a Job downloads the model and the llama.cpp build that runs it, Helm waits for it, and then Lemonade starts. The gateway serves it over HTTPS at the host's address, with a certificate of its own.

   ```bash
   kubectl create namespace lemonade
   kubectl label namespace lemonade pod-security.kubernetes.io/enforce=restricted
   helm install lemonade deploy/chart/lemonnetes --namespace lemonade --set "models={Qwen3-4B-Instruct-2507}" --set gateway.image=l8s-gateway:dev \
     --timeout 30m --set "deviceGroups={$(getent group render | cut -d: -f3)}"
   kubectl -n lemonade rollout status deploy/lemonade --timeout=15m
   kubectl -n lemonade rollout status deploy/lemonade-gateway
   ```

   `kubectl -n lemonade logs -f job/lemonade-download` shows the download's progress. If Lemonade doesn't become ready, `kubectl -n lemonade describe pod` says why, and `kubectl -n lemonade logs deploy/lemonade` shows Lemonade's log.

4. Give a person, here `ana`, a key. Only members of the `l8s:operators` group issue keys, so `l8s` runs with a copy of your kubeconfig, made with `jq`, that acts as one; it holds your credentials, so only you may read it:

   ```bash
   kubectl -n lemonade apply -f - <<'USER'
   apiVersion: l8s.io/v1alpha1
   kind: User
   metadata: {name: ana}
   spec: {clearance: []}
   USER
   install -m 600 /dev/null operator.json && kubectl config view --raw -o json | jq --arg me "$(whoami)" '.users[].user += {"as": $me, "as-groups": ["l8s:operators"]}' > operator.json
   export OPENAI_API_KEY=$(KUBECONFIG=operator.json ./l8s -n lemonade session create --user ana)
   ```

5. Connect an app, with the gateway's URL, the key, and the certificate to trust. The first request loads the model, so it takes longer:

   ```bash
   kubectl -n lemonade get secret lemonade-gateway-tls -o jsonpath='{.data.ca\.crt}' | base64 -d > l8s-ca.pem
   export OPENAI_BASE_URL=https://$(kubectl -n lemonade get service lemonade -o jsonpath='{.status.loadBalancer.ingress[0].ip}'):13308/v1
   curl --cacert l8s-ca.pem "$OPENAI_BASE_URL/chat/completions" -H "Authorization: Bearer $OPENAI_API_KEY" -H "Content-Type: application/json" \
     -d '{"model": "Qwen3-4B-Instruct-2507", "messages": [{"role": "user", "content": "Hello"}]}'
   ```

   The OpenAI SDKs read these variables, and other apps take the same URL, key, and model name in their settings. Have each trust `l8s-ca.pem` for this URL only, never system-wide, as the playbook's [Give each person a key](docs/playbooks/lemonade-on-kubernetes.md#give-each-person-a-key) shows per app.

The [Run Lemonade on Kubernetes](docs/playbooks/lemonade-on-kubernetes.md) playbook compares this with Lemonade on its own and covers changing settings, giving each person a key, with tags of data, running without the gateway, issuing new keys, uninstalling, troubleshooting, and common questions.

[Host agents with Coder](docs/playbooks/agents-with-coder.md) runs Claude Code for each person on the cluster, with every model call going through the gateway.

## Learn more

- [How Lemonnetes works, and why](docs/design.md): each piece of the first release, the reason for it, and the measurement behind it.
- [Security](docs/security.md): how Lemonnetes keeps people's data apart, and the risks it doesn't close.
- [Findings](docs/findings.md): the measurements behind the design, with their conditions and limits.
- [Roadmap](ROADMAP.md): what's planned after the first release, and what brings each piece in.
- Playbooks: [Run Lemonade on Kubernetes](docs/playbooks/lemonade-on-kubernetes.md) and [Host agents with Coder](docs/playbooks/agents-with-coder.md), with its files in [deploy/coder](deploy/coder).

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

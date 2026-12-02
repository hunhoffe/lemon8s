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

Today Lemonnetes runs [Lemonade](https://github.com/lemonade-sdk/lemonade)'s server on Kubernetes, on one host. People and their AI agents connect with any OpenAI-compatible app and an API key. With its gateway, each person gets a key of their own over HTTPS, and conversations with different tags of data run on different engines. Lemonade serves models from a GPU, through Vulkan, ROCm, or CUDA, from an NPU, or from the CPU, and Lemonnetes aims to run wherever Lemonade does. So far it's tested with [K3s](https://k3s.io), a lightweight Kubernetes, on a Strix Halo (Ryzen AI Max+ 395), with Lemonade's Vulkan, ROCm, and CPU backends.

Lemonnetes also hosts agents. Each person gets a workspace in their browser, hosted by [Coder](https://coder.com) in a locked-down pod, where an agent such as Claude Code runs. Every model call goes through the gateway to Lemonade on the host's GPU: no cloud model is called, and the workspace reaches only the gateway, Coder, and cluster DNS. Lemonade itself never reaches the internet: a separate job downloads its models.

The [roadmap](ROADMAP.md) plans what comes next: answers that stop as soon as their key, their person's clearance, or their engine no longer allows them; more hosts behind the same URL; agents in microVMs; and NPUs as well as GPUs.

## Try it

The chart supports Kubernetes 1.35 to 1.37, and should run on any distribution with a default storage class. To use a GPU, it needs the GPU vendor's device plugin, and to keep other pods out, a network plugin that enforces NetworkPolicy; with Cilium, set its `policyCIDRMatchMode` to `nodes`, so the gateway's NetworkPolicy can let it reach the API server. Every pull request tests it on the CPU, on Linux in K3s, kind, k0s, minikube, RKE2, and upstream Kubernetes set up by kubeadm with Cilium, and on Windows in Rancher Desktop. These steps use K3s on Linux with an AMD GPU, and need `curl` and Helm; giving each person a key through the gateway, as the playbook shows, also needs `jq`. For Windows, see [Run it on Windows](docs/playbooks/lemonade-on-kubernetes.md#run-it-on-windows). Lemonnetes uses port 13308, so a Lemonade already running on the host can keep its 13305. The two then share the GPU's memory, with nothing dividing it, so either can take memory the other needs.

1. Install K3s without its bundled ingress, which Lemonnetes doesn't use, then [Helm](https://helm.sh/docs/intro/install/) and AMD's GPU device plugin:

   ```bash
   curl -sfL https://raw.githubusercontent.com/k3s-io/k3s/v1.37.2+k3s1/install.sh |
     INSTALL_K3S_VERSION=v1.37.2+k3s1 INSTALL_K3S_EXEC="--disable=traefik" sh -
   (umask 077 && mkdir -p ~/.kube && sudo k3s kubectl config view --raw > ~/.kube/k3s.yaml)
   export KUBECONFIG=~/.kube/k3s.yaml
   helm install amd-gpu amd-gpu --repo https://rocm.github.io/k8s-device-plugin --version 0.22.0 \
     --namespace kube-system --set dp.image.tag=1.31.0.9@sha256:26212c665aab415019cfca7a7f1a5c495a306c1e1e03c88f67dfcfda8e81b6e5
   ```

2. Declare a model, pinned by its SHA-256, then install Lemonnetes, letting its pod open the GPU through the host's render group, and wait for it. Lemonade runs offline: a Job downloads the model and the llama.cpp build that runs it, Helm waits for it, and then Lemonade starts. Every release is an alpha, which Helm installs only by its exact version:

   ```bash
   cat > models.yaml <<'MODELS'
   models:
     - name: Qwen3-4B-Instruct-2507
       recipe: llamacpp
       checkpoints:
         main:
           checkpoint: unsloth/Qwen3-4B-Instruct-2507-GGUF:Q4_K_M
           files:
             Qwen3-4B-Instruct-2507-Q4_K_M.gguf: "3605803b982cb64aead44f6c1b2ae36e3acdb41d8e46c8a94c6533bc4c67e597"
   MODELS
   kubectl create namespace lemonade
   kubectl label namespace lemonade pod-security.kubernetes.io/enforce=restricted
   helm install lemonade oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha --namespace lemonade \
     -f models.yaml --timeout 30m --set "deviceGroups={$(getent group render | cut -d: -f3)}"
   kubectl -n lemonade rollout status deploy/lemonade --timeout=15m
   ```

   To install only a chart you've checked, [verify the release](.github/RELEASING.md#verify-a-release) first, and install the file you verified.

   `kubectl -n lemonade logs -f job/lemonade-download` shows the download's progress. If Lemonade doesn't become ready, `kubectl -n lemonade describe pod` says why, and `kubectl -n lemonade logs deploy/lemonade` shows Lemonade's log.

3. Load a model and connect an app:

   ```bash
   kubectl -n lemonade exec deploy/lemonade -- lemonade load Qwen3-4B-Instruct-2507
   kubectl -n lemonade port-forward svc/lemonade 13308 >/dev/null &
   export OPENAI_BASE_URL=http://localhost:13308/v1
   export OPENAI_API_KEY=$(kubectl -n lemonade get secret lemonade-api-key -o jsonpath='{.data.api-key}' | base64 -d)
   curl "$OPENAI_BASE_URL/chat/completions" -H "Authorization: Bearer $OPENAI_API_KEY" -H "Content-Type: application/json" \
     -d '{"model": "Qwen3-4B-Instruct-2507", "messages": [{"role": "user", "content": "Hello"}]}'
   ```

   The OpenAI SDKs read these variables, and other apps take the same URL, key, and model name in their settings.

The [Run Lemonade on Kubernetes](docs/playbooks/lemonade-on-kubernetes.md) playbook compares this with Lemonade on its own and covers changing settings, reaching it from another computer, giving each person a key through the gateway, issuing new keys, uninstalling, troubleshooting, and common questions.

[Host agents with Coder](docs/playbooks/agents-with-coder.md) runs Claude Code for each person on the cluster, with every model call going through the gateway.

To run Lemonnetes from a checkout of this repository instead, as contributors do, see [CONTRIBUTING.md](.github/CONTRIBUTING.md).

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

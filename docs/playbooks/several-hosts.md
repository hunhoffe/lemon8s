# Run it on several hosts

Several hosts form one K3s cluster behind one gateway. Each host runs a Lemonade of its own, for the engines that name it, and mounts its models and its llama.cpp build read-only from a registry, [zot](https://zotregistry.dev), on the server. The download Job, on the server, downloads each model once, checks it against its pins, packs it as an image, and pushes it to zot. Hosts pull from each other first, through K3s's embedded registry, then from zot, and each host's Lemonade checks every file against its pin again before it starts.

- **Requirements:** K3s v1.36.2 or later, since hosts mount models as image volumes; CI tests v1.37.2. Between the hosts, open TCP ports 6443 (the API server), 10250 (the kubelet), 5001 (the embedded registry), and 30500 (zot), and UDP port 51820 (WireGuard, which encrypts what crosses the LAN, prompts included).
- **Recipes:** Hosts serve `llamacpp` models from Hugging Face, for chat, embeddings, and reranking; the other recipes, `llamacpp-hrx`, `vllm`, `flm`, `whispercpp`, `kokoro`, and `sd-cpp`, serve from one host only, for now, so an install with `hosts` declares none of them.
- **Backends and builds:** Each host runs the `vulkan`, `cpu`, or `rocm` backend, on the server's CPU architecture. The download Job installs Vulkan and CPU builds on the server, without the hosts' GPUs. Each build's image is named for Lemonade's version and any llama.cpp release that `settings.llamacpp.<backend>_bin` names, so that setting takes a release, such as `b6500`, or `builtin`, not `latest` or a path.
- **ROCm builds:** Lemonade installs a ROCm build only where it sees the GPU, and the build holds ROCm's runtime for one GPU family, so each `rocm` host also names its GPU's family, such as `gfx1100` for a Radeon Pro W7900, and a Job builds it on the first host of each family, from the stable channel's TheRock tarball, which the chart sets in `rocm_install_method`. That Job stops only that host's Lemonade, and only when no host of the family runs the build for this Lemonade version yet, so about once per upgrade; it needs about 26 GB of the host's disk while it runs, for TheRock's runtime unpacked and packed, and if the family in values is wrong, it stops and names the one Lemonade sees. A family's image is large, 13.1 GB for `gfx1100`, 11 GB of it TheRock's runtime, so its first pull to each ROCm host takes minutes: 129 s over 1 GbE, against 24 s for a 2.5 GB model from another host.
- **One GPU family per ROCm host:** A ROCm host's GPUs must all be of one family: AMD's device plugin offers every GPU on a host as `amd.com/gpu`, so on a host with a discrete GPU and an integrated one of another family, it may give Lemonade's pod either, and the pod then stops before Lemonade starts, naming the family it got. The device plugin from v1.31.0.12 can offer each GPU under its product's name instead, with `--resource_naming_strategy=product`, so that host's `devices` can name the one GPU to use, such as `amd.com/amd-radeon-pro-w7900`; Lemonnetes hasn't tested that yet. Otherwise, turn the other GPU off in the host's firmware.
- **Windows:** A Windows host can't join with a GPU, since WSL2 gives pods none.

## Set up the hosts

1. On a computer of your own, make the registry's CA and certificate, for the server's name, which every host resolves, or its address. Keep `ca.key` there, off the cluster: only you need it, to sign the next certificate before this one expires in 825 days.

   ```bash
   server=server.example.lan
   case $server in *[!0-9.]*) name=DNS:$server ;; *) name=IP:$server ;; esac
   openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=Lemonnetes registry CA" -keyout ca.key -out ca.crt
   openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj "/CN=$server" -keyout tls.key -out tls.csr
   printf 'subjectAltName=%s,DNS:l8s-registry.lemonade.svc\nextendedKeyUsage=serverAuth\n' "$name" > tls.ext
   openssl x509 -req -in tls.csr -CA ca.crt -CAkey ca.key -days 825 -extfile tls.ext -out tls.crt
   ```

2. On every host, the server first, before installing K3s, copy `ca.crt` there and name the registry for K3s. The `mirrors` entries let each host pull from the others before zot:

   ```bash
   server=server.example.lan
   sudo install -D -m 644 ca.crt /etc/rancher/k3s/l8s-registry-ca.crt
   sudo tee /etc/rancher/k3s/registries.yaml >/dev/null <<EOF
   mirrors:
     "*":
     "$server:30500":
   configs:
     "$server:30500":
       tls:
         ca_file: /etc/rancher/k3s/l8s-registry-ca.crt
   EOF
   ```

3. On the server, in the clone where you built the `l8s` CLI and `gateway.tar` as in the README's [Try it](../../README.md#try-it) step 1, install K3s with its embedded registry and WireGuard, from its install script checked against the SHA-256 `l8s install` pins, with the gateway's image for K3s to import as it starts. `l8s install` installs one host, so these steps do what it does with the server's own flags: keep the gateway's address on the server, as K3s's load balancer otherwise publishes it on every host, copy K3s's kubeconfig for kubectl, Helm, and `l8s`, install AMD's GPU device plugin, which runs on every host, from its chart checked against the SHA-256 `l8s install` pins, and make a join token that expires in 30 minutes:

   ```bash
   sudo install -D -m 600 gateway.tar /var/lib/rancher/k3s/agent/images/l8s-gateway.tar
   curl -fsSL -o k3s-install.sh https://raw.githubusercontent.com/k3s-io/k3s/v1.37.2+k3s1/install.sh
   echo "ed01f89fd977bf20ac1516bbebf8370bf3ddbaa55dac8aba610956a4c78cc00b  k3s-install.sh" | sha256sum -c
   INSTALL_K3S_VERSION=v1.37.2+k3s1 INSTALL_K3S_EXEC="--disable=traefik --embedded-registry --flannel-backend=wireguard-native" sh k3s-install.sh
   (umask 077 && mkdir -p ~/.config/l8s && sudo cat /etc/rancher/k3s/k3s.yaml > ~/.config/l8s/kubeconfig)
   export KUBECONFIG=~/.config/l8s/kubeconfig
   kubectl label node "$(hostname)" svccontroller.k3s.cattle.io/enablelb=true
   curl -fsSLO https://github.com/ROCm/k8s-device-plugin/releases/download/amd-gpu-helm-0.22.0/amd-gpu-0.22.0.tgz
   echo "791ada88f09b5159ad89f2c006b61079d075d020f924cafd5fe3e31712232695  amd-gpu-0.22.0.tgz" | sha256sum -c
   helm upgrade --install amd-gpu amd-gpu-0.22.0.tgz --namespace kube-system \
     --set dp.image.tag=1.31.0.9@sha256:26212c665aab415019cfca7a7f1a5c495a306c1e1e03c88f67dfcfda8e81b6e5
   sudo k3s token create --ttl 30m
   ```

4. On each other host, save the token where only root reads it, and join. K3s reads the file at every start and waits until it exists, so leave it there; once the host has joined, it uses credentials of its own, and the token expires harmlessly:

   ```bash
   server=server.example.lan
   sudo install -m 600 /dev/null /etc/rancher/k3s/join-token
   sudo tee /etc/rancher/k3s/join-token >/dev/null  # paste the token, then press Ctrl-D
   curl -fsSL -o k3s-install.sh https://raw.githubusercontent.com/k3s-io/k3s/v1.37.2+k3s1/install.sh
   echo "ed01f89fd977bf20ac1516bbebf8370bf3ddbaa55dac8aba610956a4c78cc00b  k3s-install.sh" | sha256sum -c
   INSTALL_K3S_VERSION=v1.37.2+k3s1 K3S_URL="https://$server:6443" K3S_TOKEN_FILE=/etc/rancher/k3s/join-token sh k3s-install.sh
   ```

   On the server, `kubectl get nodes` lists the host once it has joined.

5. Write the hosts into values, such as `hosts.yaml`: the server's node, where the gateway, zot, and the download Job run; each host's node, backend (the top-level `backend` by default), devices, and render group, from `getent group render | cut -d: -f3` on that host; and each engine's host. A label served on two hosts takes an engine on each, and the gateway sends each key's requests to the same one while it has room, so its prompt cache holds:

   ```yaml
   node: server
   registry:
     address: server.example.lan:30500
     clients: [192.168.1.0/24]  # the hosts' addresses
   zot:
     enabled: true
     nodeSelector:
       kubernetes.io/hostname: server
   hosts:
     - node: workstation-1
       backend: vulkan
       devices: {amd.com/gpu: 1}
       deviceGroups: [992]
     - node: workstation-2
       backend: rocm
       family: gfx1100
       devices: {amd.com/gpu: 1}
       deviceGroups: [993]
   models: [Qwen3-4B-Instruct-2507]
   engines:
     - {name: qwen-1, model: Qwen3-4B-Instruct-2507, tags: [], ctxSize: 8192, host: workstation-1}
     - {name: qwen-2, model: Qwen3-4B-Instruct-2507, tags: [], ctxSize: 8192, host: workstation-2}
   ```

6. Give zot its key and certificate in a Secret, from the computer that holds them, then delete `tls.key` there, and install the chart with the values:

   ```bash
   kubectl create namespace lemonade
   kubectl label namespace lemonade pod-security.kubernetes.io/enforce=restricted
   kubectl -n lemonade create secret generic l8s-registry-tls --from-file=tls.crt --from-file=tls.key --from-file=ca.crt
   rm tls.key tls.csr
   helm install lemonade deploy/chart/lemonnetes --namespace lemonade -f hosts.yaml --set gateway.image=l8s-gateway:dev --timeout 30m
   ```

   Anyone in `registry.clients` may pull from zot, and only the download and ROCm build Jobs push, with a password the chart makes, or the one in `registry.existingSecret`. `l8s status` shows each host's engines, and people get keys with `l8s user add` and `l8s key create`, and connect apps with `l8s env`, as in the README's [Try it](../../README.md#try-it) step 3; apps reach the gateway at the server's address. Helm installed this release, not `l8s install`, so first set who issues keys, as [Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) step 5 explains: `export L8S_AS=$USER L8S_AS_GROUPS=l8s:operators`.

   After each install and upgrade, `kubectl -n lemonade get l8smodel` shows whether zot holds every image of each served model, in its `Available` condition: `True` with reason `InRegistry`, or `False` with reason `NotInRegistry`, whose message names the images zot lacks. kube-state-metrics' custom-resource configuration can export the condition to a dashboard.

## Upgrade, or move from one host

Install and upgrade several hosts with the Helm CLI. The chart reads the cluster as it renders, for the registry's push password, which it makes once and keeps, and for whether a ROCm host already runs its family's build. A tool that renders without the cluster, as GitOps tools do, would make a new password at every render and build every ROCm family at every sync, stopping its host each time. With such a tool, make the password yourself, in a Secret with `password` and `htpasswd`, as `htpasswd -nbB l8s-push <password>` prints it, name it in `registry.existingSecret` and in place of `l8s-registry-htpasswd` in `zot.externalSecrets`, and leave ROCm hosts out.

An install on one host can't become one on several hosts by an upgrade, since the download Job runs before the registry exists, and the chart refuses it. Uninstall it with `helm -n lemonade uninstall lemonade`, which keeps its models' volume, `lemonade-models`, for the download Job to use again, and the custom resource definitions. Helm doesn't update those on an install, and a Model's `Available` condition needs this chart's, so apply them with `kubectl apply --server-side --force-conflicts --field-manager=helm -f deploy/chart/lemonnetes/crds/`, then install as above.

Each host's Lemonade starts from values every time its pod starts, so a setting changed through a host's Lemonade lasts only until that pod restarts. Set settings in values instead, as [Change a setting](lemonade-on-kubernetes.md#change-a-setting) shows.

## Repair a host's copy of a model

If a host's Lemonade stops with "differs from its pins", the copy on that host is damaged. Scale its Deployment, `lemonade-<node>`, to 0, remove the image on the host with `sudo k3s crictl rmi <image>`, as `kubectl -n lemonade describe pod` names it, and scale it back to 1 once containerd has removed the copy, in a few seconds; the host pulls it again.

# Run it on several hosts

Several hosts form one K3s cluster behind one gateway, each with its own Lemonade, pulling models and a llama.cpp build as images from other hosts or from [zot](https://zotregistry.dev), a registry on the K3s server ([how it works](../design.md#several-hosts)).

- **Requirements:** K3s v1.36.2 or later, for image volumes; CI tests v1.37.2. Between the hosts, open TCP ports 6443 (the API server), 10250 (the kubelet), 5001 (the embedded registry), and 30500 (zot), and UDP port 51820 (WireGuard, which encrypts what crosses the LAN, prompts included).
- **Models and backends:** hosts serve only `llamacpp` models from Hugging Face, for chat, embeddings, and reranking, with the `vulkan`, `cpu`, or `rocm` backend, on the K3s server's CPU architecture. The download Job installs Vulkan and CPU builds on the K3s server. `settings.llamacpp.<backend>_bin` names the build's image, so it takes a llama.cpp release, such as `b6500`, or `builtin`, not `latest` or a path.
- **ROCm builds:** a ROCm build carries ROCm's runtime for one GPU family, so each `rocm` host names its family, such as `gfx1100` for a Radeon Pro W7900. When no host of a family runs the build for this Lemonade version, about once per upgrade, a Job builds it from TheRock's stable channel (`rocm_install_method`) on the family's first host, stopping that host's Lemonade and taking about 26 GB of its disk. If values name the wrong family, it stops and names the right one. The image is 13.1 GB for `gfx1100`, and its first pull to each ROCm host took 129 s over 1 GbE ([findings](../findings.md#9-what-does-serving-from-several-hosts-take)).
- **zot's disk:** zot keeps, for each model repository and build, the images the current release uses and the last two pushed, for a rollback, and deletes the rest within about two hours, so its volume, `zot.pvc.storage` (200 Gi), holds at most three builds per GPU family and three revisions of each model. A rollback past those downloads and builds again.
- **One GPU family per ROCm host:** AMD's device plugin offers every GPU as `amd.com/gpu`, so on a host with two families, Lemonade's pod may get the wrong one; it then stops before Lemonade starts, naming the family. Turn the other GPU off in firmware. The device plugin's `--resource_naming_strategy=product`, from v1.31.0.12, lets `devices` name one GPU, such as `amd.com/gpu-pro-w7900`; Lemonnetes hasn't tested it.
- **Windows:** a Windows host can't join with a GPU: WSL2 gives pods none.

## Set up the hosts

1. On a computer of your own, make the registry's CA and certificate for the K3s server's name, which every host resolves, or its address. Keep `ca.key` there, off the cluster, to sign the next certificate before this one expires in 825 days.

   ```bash
   server=server.example.lan
   case $server in *[!0-9.]*) name=DNS:$server ;; *) name=IP:$server ;; esac
   openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=Lemonnetes registry CA" -keyout ca.key -out ca.crt
   openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj "/CN=$server" -keyout tls.key -out tls.csr
   printf 'subjectAltName=%s,DNS:l8s-registry.lemonade.svc\nextendedKeyUsage=serverAuth\n' "$name" > tls.ext
   openssl x509 -req -in tls.csr -CA ca.crt -CAkey ca.key -days 825 -extfile tls.ext -out tls.crt
   ```

2. On every host, the K3s server first, before installing K3s, copy `ca.crt` and name the registry for K3s. The `mirrors` entries let each host pull from the others before zot:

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

3. On the K3s server, where you downloaded the `l8s` CLI as the README's [Try it](../../README.md#try-it) does, install K3s and AMD's GPU device plugin, for every host, as `l8s install` does, with the K3s server's flags: the embedded registry, WireGuard, and the gateway's address kept on the K3s server, which K3s's load balancer otherwise publishes on every host. Then make a join token that expires in 30 minutes:

   ```bash
   curl -fsSL -o k3s-install.sh https://raw.githubusercontent.com/k3s-io/k3s/v1.37.2+k3s1/install.sh
   echo "ed01f89fd977bf20ac1516bbebf8370bf3ddbaa55dac8aba610956a4c78cc00b  k3s-install.sh" | sha256sum -c
   INSTALL_K3S_VERSION=v1.37.2+k3s1 INSTALL_K3S_EXEC="--disable=traefik --embedded-registry --flannel-backend=wireguard-native --kubelet-arg=pod-max-pids=4096" sh k3s-install.sh
   (umask 077 && mkdir -p ~/.config/l8s && sudo cat /etc/rancher/k3s/k3s.yaml > ~/.config/l8s/kubeconfig)
   export KUBECONFIG=~/.config/l8s/kubeconfig
   kubectl label node "$(hostname)" svccontroller.k3s.cattle.io/enablelb=true
   curl -fsSLO https://github.com/ROCm/k8s-device-plugin/releases/download/amd-gpu-helm-0.22.0/amd-gpu-0.22.0.tgz
   echo "791ada88f09b5159ad89f2c006b61079d075d020f924cafd5fe3e31712232695  amd-gpu-0.22.0.tgz" | sha256sum -c
   helm upgrade --install amd-gpu amd-gpu-0.22.0.tgz --namespace kube-system \
     --set dp.image.tag=1.31.0.9@sha256:26212c665aab415019cfca7a7f1a5c495a306c1e1e03c88f67dfcfda8e81b6e5
   sudo k3s token create --ttl 30m
   ```

4. On each other host, save the token where only root reads it, and join. Leave the file: K3s reads it at every start and waits until it exists, and once the host has joined, the expired token is harmless:

   ```bash
   server=server.example.lan
   sudo install -m 600 /dev/null /etc/rancher/k3s/join-token
   sudo tee /etc/rancher/k3s/join-token >/dev/null  # paste the token, then press Ctrl-D
   curl -fsSL -o k3s-install.sh https://raw.githubusercontent.com/k3s-io/k3s/v1.37.2+k3s1/install.sh
   echo "ed01f89fd977bf20ac1516bbebf8370bf3ddbaa55dac8aba610956a4c78cc00b  k3s-install.sh" | sha256sum -c
   INSTALL_K3S_VERSION=v1.37.2+k3s1 INSTALL_K3S_EXEC="--kubelet-arg=pod-max-pids=4096" K3S_URL="https://$server:6443" K3S_TOKEN_FILE=/etc/rancher/k3s/join-token sh k3s-install.sh
   ```

   On the K3s server, `kubectl get nodes` lists the host once it has joined.

5. Write the hosts into values, such as `hosts.yaml`: the K3s server's node, where the gateway, zot, and the download Job run; each host's node, backend (by default the top-level `backend`), devices, and render group, from `getent group render | cut -d: -f3` there; and each engine's host. A label on two hosts takes an engine on each:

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

6. Copy `tls.crt`, `tls.key`, and `ca.crt` to the K3s server, and delete `tls.key` and `tls.csr` on your computer, keeping `ca.key` there. On the K3s server, give zot its key and certificate in a Secret, delete `tls.key` there too, and install the chart with the values:

   ```bash
   kubectl create namespace lemonade
   kubectl label namespace lemonade pod-security.kubernetes.io/enforce=restricted
   kubectl -n lemonade create secret generic l8s-registry-tls --from-file=tls.crt --from-file=tls.key --from-file=ca.crt
   rm tls.key
   helm install lemonade oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha --namespace lemonade -f hosts.yaml --timeout 30m
   ```

   Anyone in `registry.clients` may pull from zot. Helm, not `l8s install`, installed this release, so set who issues keys ([Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) step 4): `export L8S_AS=$USER L8S_AS_GROUPS=l8s:operators`. Then `l8s status` shows each host's engines, and keys and apps work as in the README's [Try it](../../README.md#try-it), at the K3s server's address.

   After each install and upgrade, `kubectl -n lemonade get l8smodel` shows whether zot holds each served model's images: `Available` is `True` with reason `InRegistry`, or `False` with reason `NotInRegistry` and a message naming the missing ones. kube-state-metrics can export it to a dashboard.

## Upgrade, or move from one host

Install and upgrade several hosts with the Helm CLI, which lets the chart read the cluster for the registry's push password, made once, and for which ROCm families are built. GitOps tools render without the cluster, so they'd make a new password at every render, and rebuild every ROCm family, stopping its host, at every sync. With them, put a password in a Secret with `password` and `htpasswd`, as `htpasswd -nbB l8s-push <password>` prints it; name it in `registry.existingSecret` and in place of `l8s-registry-htpasswd` in `zot.externalSecrets`; and leave ROCm hosts out.

The chart refuses an upgrade that adds hosts to a one-host install, since the download Job runs before the registry exists. Uninstall with `helm -n lemonade uninstall lemonade`, which keeps the custom resource definitions and the models' volume, `lemonade-models`, for reuse. Apply this chart's definitions, which a Model's `Available` condition needs, as [Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) step 2 does, then install as above.

A host's Lemonade starts from values at every pod start, so a setting changed through it lasts only until its pod restarts; set settings in values, as [Change a setting](lemonade-on-kubernetes.md#change-a-setting) shows.

## Repair a host's copy of a model

If a host's Lemonade stops with "differs from its pins", that host's copy is damaged. Scale the Deployment `lemonade-<node>` to 0, run `sudo k3s crictl rmi <image>` on the host, with the image `kubectl -n lemonade describe pod` names, and scale back to 1 a few seconds later, once containerd has removed it; the host pulls it again.

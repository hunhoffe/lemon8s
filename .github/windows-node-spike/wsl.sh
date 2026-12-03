#!/usr/bin/env bash
# The Linux side of the Windows node spike, run as root inside a WSL2 distro by windows-node-spike.yml.
set -euo pipefail

usage="usage: wsl.sh install | server NODE_IP | wait-node SELECTOR SECONDS | dxg-pod | post URL"

case "${1:?$usage}" in
  install)
    curl -fsSL --retry 3 -o /usr/local/bin/k3s "https://github.com/k3s-io/k3s/releases/download/${K3S_VERSION/+/%2B}/k3s"
    echo "$K3S_SHA256  /usr/local/bin/k3s" | sha256sum -c
    chmod 755 /usr/local/bin/k3s
    ;;
  server)
    node_ip=${2:?$usage}
    # WSL mounts / private, and kubelet needs shared propagation for its volume mounts.
    mount --make-rshared /
    # A Windows node's flannel uses VNI 4096 on port 4789, and every node in a cluster must agree.
    export K3S_FLANNEL_VXLAN_VNI=4096 K3S_FLANNEL_VXLAN_PORT=4789
    exec k3s server --token spike --node-ip "$node_ip" --disable traefik,servicelb,metrics-server \
      --write-kubeconfig-mode 0644 >/var/log/k3s.log 2>&1
    ;;
  wait-node)
    selector=${2:?$usage}
    seconds=${3:?$usage}
    deadline=$((SECONDS + seconds))
    until [ -n "$(k3s kubectl get nodes -l "$selector" -o name 2>/dev/null)" ]; do
      if [ "$SECONDS" -ge "$deadline" ]; then
        echo "no node matches $selector after ${seconds}s" >&2
        tail -n 50 /var/log/k3s.log >&2
        exit 1
      fi
      sleep 3
    done
    k3s kubectl get nodes -l "$selector" -o wide
    ;;
  dxg-pod)
    # A privileged pod sees every host device, so /dev/dxg is also mounted by path to show how D wires it.
    dxg_mount=""
    dxg_volume=""
    if [ -c /dev/dxg ]; then
      dxg_mount="- {name: dxg, mountPath: /dev/dxg}"
      dxg_volume="- {name: dxg, hostPath: {path: /dev/dxg, type: CharDevice}}"
    fi
    k3s kubectl apply -f - <<EOF
apiVersion: v1
kind: ConfigMap
metadata:
  name: lemonade-defaults
data:
  defaults.json: '{"llamacpp": {"backend": "cpu"}, "ctx_size": 8192}'
---
apiVersion: v1
kind: Pod
metadata:
  name: lemonade
spec:
  containers:
    - name: lemonade
      image: $LEMONADE_IMAGE
      command: [lemond, --host, 0.0.0.0, --port, "13305", --no-broadcast]
      env:
        - {name: HOME, value: /var/lib/lemonade}
        - {name: LEMONADE_DEFAULTS_PATH, value: /etc/lemonade/defaults.json}
        - {name: LD_LIBRARY_PATH, value: /usr/lib/wsl/lib}
      securityContext:
        privileged: true
      readinessProbe:
        httpGet: {path: /live, port: 13305}
      volumeMounts:
        - {name: home, mountPath: /var/lib/lemonade}
        - {name: defaults, mountPath: /etc/lemonade}
        - {name: wsl-lib, mountPath: /usr/lib/wsl/lib, readOnly: true}
        $dxg_mount
  volumes:
    - {name: home, emptyDir: {}}
    - {name: defaults, configMap: {name: lemonade-defaults}}
    - {name: wsl-lib, hostPath: {path: /usr/lib/wsl/lib, type: Directory}}
    $dxg_volume
EOF
    ;;
  post)
    curl -sS --fail-with-body --max-time 1500 -H 'Content-Type: application/json' --data-binary @- "${2:?$usage}"
    ;;
  *)
    echo "$usage" >&2
    exit 2
    ;;
esac

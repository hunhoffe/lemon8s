#!/usr/bin/env bash
# Load a locally built image into the container runtime of a cluster that cluster.sh started.
set -euo pipefail

flavor=${1:?usage: load-image.sh k3s|kind|k0s|minikube|rke2|kubeadm|k3d IMAGE}
image=${2:?usage: load-image.sh FLAVOR IMAGE}

case "$flavor" in
  k3s) docker save "$image" | sudo k3s ctr images import - ;;
  kind) kind load docker-image "$image" --name l8s ;;
  k0s) docker save "$image" | docker exec -i k0s k0s ctr images import - ;;
  minikube) minikube image load "$image" ;;
  rke2)
    docker save "$image" |
      sudo /var/lib/rancher/rke2/bin/ctr --address /run/k3s/containerd/containerd.sock -n k8s.io images import -
    ;;
  kubeadm) docker save "$image" | sudo ctr -n k8s.io images import - ;;
  k3d) k3d image import "$image" --cluster l8s ;;
  *)
    echo "unknown flavor: $flavor" >&2
    exit 2
    ;;
esac

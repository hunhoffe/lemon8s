#!/usr/bin/env bash
set -uo pipefail

flavor=${1:?usage: cluster-state.sh k3s|kind|k0s|minikube|rke2|kubeadm}

kubectl get nodes,pods,pvc,networkpolicies,events -A
kubectl -n lemonade describe pod,pvc
kubectl -n lemonade logs deploy/lemonade --tail=200
kubectl -n lemonade logs deploy/lemonade --tail=200 --previous
kubectl -n lemonade logs -l 'app.kubernetes.io/component in (download,scale)' --prefix --tail=200
kubectl -n lemonade logs deploy/lemonade-gateway --tail=200
kubectl -n lemonade get modeldeployments,models,tools,users,sessions -o wide
kubectl -n lemonade logs deploy/lemonade-agentgateway --tail=200
kubectl -n lemonade logs deploy/lemonade-code-runner --tail=200
kubectl -n lemonade-sandboxes get sandboxclaims,sandboxes,pods -o wide
cat "$RUNNER_TEMP/port-forward.log"
cat "$RUNNER_TEMP/port-forward-gateway.log"
kubectl -n coder logs deploy/coder --tail=200
kubectl -n agents describe pods
kubectl -n open-webui describe pods
kubectl -n open-webui logs statefulset/open-webui --tail=200
cat .demo/port-forward.log
kubectl -n monitoring describe pods
cat "$RUNNER_TEMP/port-forward-perses.log"
case "$flavor" in
  k3s) sudo journalctl -u k3s --no-pager | tail -n 200 ;;
  kind) kind export logs "$RUNNER_TEMP/kind-logs" --name l8s && tail -n 200 "$RUNNER_TEMP"/kind-logs/*/kubelet.log ;;
  k0s) docker logs --tail 200 k0s ;;
  minikube) minikube logs --length 200 ;;
  rke2) sudo journalctl -u rke2-server --no-pager | tail -n 200 ;;
  kubeadm) sudo journalctl -u kubelet --no-pager | tail -n 200; kubectl -n kube-system logs ds/cilium --tail=200 ;;
esac
exit 0

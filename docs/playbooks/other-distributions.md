# Run it on other distributions and Windows

The chart supports Kubernetes 1.35 to 1.37, on any distribution with a default storage class; CI tests [these](../design.md#distributions-networkpolicy-and-windows) on the CPU. A GPU needs its vendor's device plugin, and keeping other pods out needs a network plugin that enforces NetworkPolicy. With Cilium, set `policyCIDRMatchMode` to `nodes`, so the gateway's NetworkPolicy can let it reach the API server.

## Load an image

Build the gateway's image as the README's [Try it](../../README.md#try-it) step 1 does, then load it:

| Distribution | Load an image you built |
| --- | --- |
| K3s | `docker save <image> \| sudo k3s ctr images import -` |
| RKE2 | `docker save <image> \| sudo /var/lib/rancher/rke2/bin/ctr --address /run/k3s/containerd/containerd.sock -n k8s.io images import -` |
| kubeadm, with containerd | `docker save <image> \| sudo ctr -n k8s.io images import -` |
| k0s | `docker save <image> \| sudo k0s ctr images import -` |
| kind | `kind load docker-image <image>` |
| minikube | `minikube image load <image>` |
| Rancher Desktop, on Windows | none, built with `nerdctl --namespace k8s.io build`; an archive: `nerdctl --namespace k8s.io load -i <archive>` |

## A LoadBalancer

The gateway's Service is a LoadBalancer, which stays Pending unless the cluster provides one. Otherwise, set `service.type` to `NodePort` and give apps the node's address and port. Add the address apps use to `tls.ipAddresses` or `tls.dnsNames`.

| Distribution | LoadBalancer |
| --- | --- |
| K3s, Rancher Desktop | built in (ServiceLB), unless K3s was installed with `--disable=servicelb` |
| RKE2 | `--enable-servicelb`, or MetalLB |
| kubeadm | Cilium's LB IPAM, or MetalLB |
| k0s | MetalLB |
| kind | cloud-provider-kind |
| minikube | `minikube tunnel` |

## Windows

Lemonnetes runs on Windows on the CPU, in Rancher Desktop, as the README's [Try it](../../README.md#try-it) installs it, with kubectl's and Helm's kubeconfig set up. l8s keeps its settings, such as the namespace and release, `lemonade` by default, in `%APPDATA%\l8s\config.json`; flags and `L8S_` variables override them.

## Install as a namespace admin

Without the gateway, a namespace admin installs with `--skip-crds --set gateway.enabled=false`, and the chart makes nothing cluster-scoped; an upgrade of an install made before the gateway needs nothing more, since Helm installs `crds/` only on a first install. With models, they also set `gateway.apiServer`, as below, for the Jobs that stop and start Lemonade.

With the gateway, a cluster admin first applies the custom resource definitions and the chart's cluster-scoped objects: the gateway's read of Nodes, the admission policy on Sessions, the PriorityClass, a ClusterRole that makes every namespace admin a full Lemonnetes operator in their namespace, Users and Sessions included, and, with tools, the sandboxes' namespace, `lemonade-sandboxes`. That grants nothing new: a namespace admin can already read Lemonade's key from its Secret. The cluster admin runs, with the namespace admin's values:

```bash
kubectl apply --server-side -f deploy/chart/lemonnetes/crds/
helm template lemonade deploy/chart/lemonnetes -n lemonade <values> --dry-run=server --show-only templates/cluster.yaml | kubectl apply -f -
kubectl get endpointslice -n default kubernetes -o jsonpath='{.endpoints[*].addresses[*]} {.ports[*].port}'
kubectl -n kube-system get service -l k8s-app=kube-dns -o jsonpath='{.items[0].spec.clusterIP}'
```

The namespace admin then installs with `--skip-crds --set clusterResources=false`, setting what Helm can't read:

- `gateway.apiServer.cidrs` and `gateway.apiServer.ports`: the addresses, each with `/32`, and the ports the third command printed.
- With tools on, `tools.codeRunner.sandbox.dnsServiceIP`: cluster DNS's address, which the last command printed.
- `node`, from `kubectl get nodes`, and the addresses apps use, in `tls.ipAddresses` or `tls.dnsNames`.

To remove the cluster-scoped objects after an uninstall, the cluster admin pipes the same `helm template` command into `kubectl delete -f -`.

## GitOps tools

GitOps tools such as Argo CD render the chart without reading the cluster, so set:

- `tls.source` to `cert-manager` or `existing`, not the chart's own certificate, which they'd make again at each render.
- `apiKey.existingSecret`.
- `node`, the addresses apps use, and `gateway.apiServer`, from `kubectl get endpointslice -n default kubernetes`.
- With tools, `tools.agentgateway.existingSecret`.
- With several hosts, the registry's push password, as [Upgrade, or move from one host](several-hosts.md#upgrade-or-move-from-one-host) says.

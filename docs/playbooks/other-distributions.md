# Run it on other distributions and Windows

The chart supports Kubernetes 1.35 to 1.37, and should run on any distribution with a default storage class. To use a GPU, it needs the GPU vendor's device plugin, and to keep other pods out, a network plugin that enforces NetworkPolicy; with Cilium, set its `policyCIDRMatchMode` to `nodes`, so the gateway's NetworkPolicy can let it reach the API server. Every pull request tests it on the CPU, on Linux in K3s, kind, k0s, minikube, RKE2, and upstream Kubernetes set up by kubeadm with Cilium, and on Windows in Rancher Desktop. The sections below cover what differs: loading the gateway's image, a LoadBalancer, Windows, installing as a namespace admin, and GitOps tools.

## Load an image

The README's [Try it](../../README.md#try-it) step 1 builds the gateway's image and the `l8s` CLI, and its step 2 hands the image to K3s; on Windows, `nerdctl` builds both where Rancher Desktop finds them. Until Lemonnetes's first release publishes the image, build it from this repository.

Other distributions take an image you built in their own way:

| Distribution | Load an image you built |
| --- | --- |
| K3s | `docker save <image> \| sudo k3s ctr images import -` |
| RKE2 | `docker save <image> \| sudo /var/lib/rancher/rke2/bin/ctr --address /run/k3s/containerd/containerd.sock -n k8s.io images import -` |
| kubeadm, with containerd | `docker save <image> \| sudo ctr -n k8s.io images import -` |
| k0s | `docker save <image> \| sudo k0s ctr images import -` |
| kind | `kind load docker-image <image>` |
| minikube | `minikube image load <image>` |

## A LoadBalancer

The gateway's Service is a LoadBalancer, which needs one from the cluster, or it stays Pending; otherwise set `service.type` to `NodePort` and give apps the node's address and port. Add the address apps use to `tls.ipAddresses` or `tls.dnsNames`.

| Distribution | LoadBalancer |
| --- | --- |
| K3s, Rancher Desktop | built in (ServiceLB), unless K3s was installed with `--disable=servicelb` |
| RKE2 | `--enable-servicelb`, or MetalLB |
| kubeadm | Cilium's LB IPAM, or MetalLB |
| k0s | MetalLB |
| kind | cloud-provider-kind |
| minikube | `minikube tunnel` |

## Windows

Lemonnetes runs on Windows on the CPU, in Rancher Desktop, as the README's [Try it](../../README.md#try-it) installs it. On Windows, Rancher Desktop sets up kubectl's and Helm's own kubeconfig, so they need nothing more, and l8s's directory is `%APPDATA%\l8s`. There, `config.json` keeps l8s's settings, such as the namespace and release, `lemonade` by default; flags and `L8S_` variables override them, as `l8s --help` says.

## Install as a namespace admin

Without the gateway, a namespace admin installs with `--skip-crds --set gateway.enabled=false`, and the chart then makes nothing cluster-scoped; Helm installs `crds/` only on a first install, never on an upgrade, so upgrading an install made before the gateway needs nothing more. With models, they also set `gateway.apiServer`, as below, which the Jobs that stop and start Lemonade around a download reach. With the gateway, a namespace admin can install without cluster-wide rights, once a cluster admin has applied the custom resource definitions and the chart's cluster-scoped objects. They are the gateway's read of Nodes, the admission policy on Sessions, the PriorityClass, a ClusterRole that lets every namespace admin manage Lemonnetes's objects in their namespace, and, with tools, the sandboxes' namespace and what's in it. So each namespace admin is a full Lemonnetes operator there, Users and Sessions included. That grants nothing they don't already have: they can read Lemonade's own key from its Secret. The cluster admin, with the namespace admin's values:

```bash
kubectl apply --server-side -f deploy/chart/lemonnetes/crds/
helm template lemonade deploy/chart/lemonnetes -n lemonade <values> --dry-run=server --show-only templates/cluster.yaml | kubectl apply -f -
kubectl get endpointslice -n default kubernetes -o jsonpath='{.endpoints[*].addresses[*]} {.ports[*].port}'
kubectl -n kube-system get service -l k8s-app=kube-dns -o jsonpath='{.items[0].spec.clusterIP}'
```

The namespace admin then installs with `--skip-crds --set clusterResources=false`, sets `gateway.apiServer.cidrs` and `gateway.apiServer.ports` to the addresses, each with `/32`, and the ports the third command printed, sets `tools.codeRunner.sandbox.dnsServiceIP` with tools on, to cluster DNS's address, which the last command printed, and sets `node`, from `kubectl get nodes`, and the addresses apps use, in `tls.ipAddresses` or `tls.dnsNames`, since Helm can't read Nodes for them. To remove the cluster-scoped objects after an uninstall, the cluster admin runs the same `helm template` command into `kubectl delete -f -`.

## GitOps tools

GitOps tools such as Argo CD render the chart without reading the cluster, so with them set `tls.source` to `cert-manager` or `existing`, never the chart's own certificate, which they'd make again at each render, set `apiKey.existingSecret`, and set `node`, the addresses apps use, and `gateway.apiServer` to the API server's addresses and ports from `kubectl get endpointslice -n default kubernetes`. With tools, also set `tools.agentgateway.existingSecret`, and with several hosts, the registry's push password, as [Run it on several hosts](several-hosts.md#upgrade-or-move-from-one-host) says.

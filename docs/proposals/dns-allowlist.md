# Proposal: a DNS allowlist

Status: on the [roadmap](../../ROADMAP.md#a-dns-allowlist), not built. Everything here comes from documentation and source, read on 2026-12-01; none of it has run.

## The problem

NetworkPolicy limits where Lemonnetes's pods connect, but every pod may still ask cluster DNS to resolve a name, and cluster DNS forwards every name it doesn't serve to the host's own resolvers. K3s's CoreDNS configuration does exactly that: `forward . /etc/resolv.conf`. So a compromised workspace, gateway, or engine can send data out encoded in the names it looks up, to a DNS server its attacker runs, whatever NetworkPolicy says about other ports. [security.md](../security.md) states the risk.

The fix: Lemonnetes's pods get answers for external names only from an allowlist, such as the registered providers' API domains and the model download hosts (`huggingface.co` and `hf.co`), and NXDOMAIN for every other name.

## Two ways to build it

### Narrow each distribution's CoreDNS

CoreDNS has the pieces: a `view` block can match the asking pod's namespace, and `template ANY ANY { rcode NXDOMAIN }` answers everything else. Denials must be NXDOMAIN or an empty answer, never REFUSED: glibc stops walking its search list at REFUSED, so an allowed name can fail if a search domain is refused first.

But each distribution configures CoreDNS its own way, and two problems recur:

- **A view by namespace fails open.** CoreDNS learns a pod's namespace from its IP address, and only with `pods verified`, which watches every pod in the cluster. A pod it hasn't seen yet, or traffic through NodeLocal DNSCache, carries no namespace, so it gets the default block's answers.
- **Scoping isn't possible everywhere.**

| Distribution | Hook | Scoped to Lemonnetes's namespaces |
| --- | --- | --- |
| K3s and Rancher Desktop | The `coredns-custom` ConfigMap, whose `.server` blocks come after the default block, which shadows them | No: only cluster-wide narrowing, which changes DNS for every workload |
| RKE2 | A `HelmChartConfig` for `rke2-coredns`, whose `servers` list replaces RKE2's default; only one may exist per chart, so it clashes with an admin's own | Yes, failing open; not with NodeLocal DNSCache, which forwards external names itself |
| kubeadm, kind, and minikube | Editing the `coredns` ConfigMap, which kubeadm keeps on upgrade; its upgrade preflight then fails on `view`, `acl`, `template`, and `metadata` unless told to ignore it | Yes, failing open |
| k0s 1.36 and later | `spec.network.coreDNS.patches` in k0s's own configuration file | Yes, failing open |
| k0s 1.35 | None, short of disabling k0s's CoreDNS | No |
| kubeadm with Cilium | A CiliumNetworkPolicy with `rules.dns` on the gateway's pods, whose DNS proxy refuses other names | Yes, by construction; the default reject is REFUSED, and changing it is agent-wide |

### A resolver of Lemonnetes's own (recommended)

A CoreDNS Deployment in the release's namespace, from the upstream chart (coredns/helm 1.50.8, CoreDNS 1.14.7) with `isClusterService: false`:

```text
cluster.local:53 {
    forward . /etc/resolv.conf
}
huggingface.co:53 hf.co:53 api.anthropic.com:53 {
    cache 30
    forward . /etc/resolv.conf
}
.:53 {
    health
    ready
    reload
    template ANY ANY {
        rcode NXDOMAIN
    }
}
```

`health` and `ready` answer the chart's liveness and readiness probes (the upstream chart's default Corefile has both), and `reload` picks up a changed ConfigMap without a restart.

The most specific zone wins, so plugin order can't cause surprises. A zone covers its subdomains, which matches Hugging Face's advice to allow the `hf.co` and `huggingface.co` suffixes. Allowing a zone is safe as long as an attacker doesn't run its authoritative servers.

The gateway, the workspaces, and the download Job set `dnsPolicy: None`, with the resolver Service's address as their only nameserver and cluster-only search domains, which also keeps the host's search domains from leaking. Their NetworkPolicies allow port 53 to the resolver alone, and only the resolver reaches cluster DNS. Adding a provider rewrites the resolver's ConfigMap, and CoreDNS's `reload` picks it up.

It works the same on every distribution, fails closed, needs no `pods verified`, and changes nothing in `kube-system`. Its cost is one more pod on each lookup's path, so it runs two replicas.

## Tests

On every distribution in CI:

- a Lemonnetes pod resolves an allowed name and `kubernetes.default.svc.cluster.local`, and gets NXDOMAIN for `example.com`;
- the same pod's direct query to cluster DNS times out;
- a pod in another namespace resolves `example.com` normally;
- after `l8s provider add`, the provider's domain resolves with no restart.

## Open questions

- How long `reload` takes to apply a changed allowlist.
- Whether Kubernetes NetworkPolicy and Cilium's DNS rules combine as expected, for teams that prefer Cilium's route on kubeadm.
- Which external names Coder's control plane needs, if any, once it sits behind the same resolver.

## What brings it in

Either:

- [remote providers](remote-providers-and-engines.md), which give the gateway egress to named hosts;
- a team's review requiring that workspaces can't send data out through DNS.

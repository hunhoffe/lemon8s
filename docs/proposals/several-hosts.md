# Proposal: several hosts

Status: on the [roadmap](../../ROADMAP.md#several-hosts), not built.

## The problem

The first release runs on one host ([design.md](../design.md#the-host-and-the-cluster)). That host is a single point of failure, and its GPU's memory caps the team: a Strix Halo's 62.5 GiB of GTT, for example, fits three Qwen3-30B-A3B engines, each taking 4 requests of 8,192 tokens: on the prototype, one such engine took 19.4 GiB of GTT (in Docker, one run). A team that grows brings more hosts, of whatever kinds it has: servers nobody uses day to day, and workstations whose owners do.

Several hosts raise questions one host doesn't:

- Which hosts may serve which tags? A workstation's owner is root on it, and could read what it serves.
- How does a host join and leave without an operator editing values on every change?
- How does a host get its models without each host downloading every model?

## The design

Several hosts form one Kubernetes cluster behind one gateway. Each host joins and leaves with one command, run on the host, and the cluster reacts on its own, with no `helm upgrade`.

### Labels only an admin can set

Kubernetes' NodeRestriction admission stops a node from setting labels under `node-restriction.kubernetes.io/` on itself, so only an admin can. lemon8s keeps its placement facts there:

| Label | Meaning |
| --- | --- |
| `node-restriction.kubernetes.io/lemon8s-admitted` | The host is admitted |
| `node-restriction.kubernetes.io/lemon8s-tag-<tag>` | The host may serve `<tag>`; an engine needs every tag of its label |
| `node-restriction.kubernetes.io/lemon8s-trust-group` | The host's trust group, the set of hosts that may serve the same tags |
| `node-restriction.kubernetes.io/lemon8s-owner` | The workstation's owner, a User |
| `node-restriction.kubernetes.io/lemon8s-always-on` | A server: may run agents, and may serve tagged work with no owner |

ModelDeployments place engines with a `nodeSelector` over these labels only; a rule on the CRD requires every key to start with `node-restriction.kubernetes.io/`.

### The owner's clearance

Each workstation has an owner label naming a User. An admission policy, with Users as its parameters, refuses a tag label the owner isn't cleared for, and control checks again at every decision. A host with no owner serves only public work, unless it's an always-on server. The first release's [CPU weight for the owner](../design.md#the-owners-desktop-on-a-workstation-planned) is written at join and removed at leave.

### Joining

- **`lemon8s node token`**, run by an admin from any computer with kubectl, creates a bootstrap token that expires in 30 minutes. Its output bundles the registry's CA.
- **`lemon8s join`**, on the host:
  1. reads the token from standard input or a file, never the command line;
  2. lists the privileged components that will run on the host, which make cluster admins root there, and names the escape risk: an escape from an engine or agent on the host could reach the owner's home directory, SSH keys, and VPN credentials. The owner accepts, or the join stops;
  3. writes the conformance facts (below) and sysctl drop-ins (`kernel.yama.ptrace_scope` of 1 or more, and KSM off), and refuses a clock offset over 1 s;
  4. writes containerd's registry configuration;
  5. runs K3s's install script, pinned by SHA-256, at the cluster's exact version, with `--with-node-id` and the taint `lemon8s.io/unadmitted:NoSchedule`;
  6. deletes its token.

An admission policy requires that taint on every new Node, so nothing lands on a host until an admin admits it. Another refuses pods created by nodes themselves (static pods) in every lemon8s namespace, with a test that fails when a lemon8s namespace is missing from the list; it isn't cluster-wide, which would refuse kubeadm's and RKE2's own control-plane static pods.

### Conformance

Node Feature Discovery's built-in sources (kernel, kconfig, swap, SMT, RDT, and the OS release), plus a feature file the join writes (ptrace scope, KSM, time sync, and GPU memory), become labels, and NodeFeatureRules taint a host until it conforms. `k3s check-config` covers the kernel's configuration. Each kind of host has its own expected values. lemon8s writes no pass-or-fail code of its own.

### Pausing and leaving

- **Pause:** the owner says "not now". The host is cordoned and its engine pods drained, freeing GPU memory; if a node's own credential can't do that, the owner sets a `lemon8s.io/paused` label, and a privileged controller drains that host's engine pods. Engines' affinity requires the label absent, but that only keeps new engine pods off: Kubernetes doesn't evict running pods when a node label changes (`IgnoredDuringExecution`). `shutdownGracePeriod` stays at 5 s or less.
- **`lemon8s leave`:** refuses while local volumes are bound; deletes its own Node with its own credential (an admission policy limits that right to the node's own object); runs K3s's uninstall script; wipes pod logs and containerd's state; and rotates its trust group's Lemonade key, since the departed host knew it. It reboots to clear GPU memory only once a test shows that a reboot clears it on a Strix Halo.

### Where everything runs

- **The gateway, the registry, and the control plane** run on one always-on host, with a stable name through DNS or kube-vip.
- **Engines** run on any admitted host trusted for every tag of their label. One Lemonade runs per GPU; [engine pods](engine-pods.md) covers how engines share it.
- **Agents and the download Job** run only on always-on hosts, never on a workstation, and off the control-plane host once there are two always-on hosts.
- **A Lemonade key per trust group,** in its own Secret, rotated when a host leaves the group.

The gateway dials the address of the engine endpoint that control verified, on the engine's host, never the engine's Service name, which could reach a pod that became ready on another node before control's watch saw it. A stream to a host that slept ends through the stream's read deadline: on chat completions and the Responses API, Lemonade sends a comment every second while a response is open, so 10 seconds with no bytes ends the stream as truncated, and on the Messages API, which Lemonade leaves silent while the engine reads the prompt, 10 minutes do ([live cuts](live-cuts.md#honest-endings)). The gateway opens a new connection for each request, so no idle connection waits on a host that slept, and `TCP_USER_TIMEOUT` bounds a request whose bytes the host never acknowledges. The gateway answers a label with no ready engine with a 503 that says why: every trusted host asleep, a host still pulling, or none trusted.

### Models as images

In the first release, a download Job fetches models and engine builds into Lemonade's volume on the one host, and Lemonade runs offline ([design.md](../design.md#lemonade-never-reaches-the-internet-on-main)). With several hosts, the same Job packs each file as one uncompressed layer at Hugging Face's cache layout (GNU tar and the ORAS CLI, an estimated 40 lines of shell), and pushes the image to zot, a registry on the control-plane host. Hosts mount models, and the llama.cpp build, as read-only image volumes kept in containerd, and pull them from LAN peers through Spegel, then from zot. Each pod still checks every file against its pin before Lemonade starts, which also catches a mount that came up empty.

Only the Job reaches the internet, as in the first release. The registry's egress is capped with the `kubernetes.io/egress-bandwidth` annotation, so a late joiner's pull doesn't crowd prompts off the control-plane host's network link. Dragonfly takes over near 30 hosts.

Image volumes are GA in Kubernetes 1.36, so the chart's minimum moves to 1.36, and on K3s to v1.36.2: K3s v1.36.1 mounts image volumes empty, and a K3s maintainer believes v1.36.2, with containerd 2.3.2, supports them, which isn't tested ([k3s issue 14323](https://github.com/k3s-io/k3s/issues/14323)).

### The control-plane host

One K3s server, with `--cluster-init`, `--embedded-registry`, `--flannel-backend=wireguard-native` so prompts cross the LAN encrypted, off-host etcd snapshots (`--etcd-s3`), and `--secrets-encryption`. Root on that host reads etcd (every key's hash and every Secret), the CA, and the gateway's memory (every label's conversations in flight), so its owner, if it has one, is a cluster admin in effect. Teams that want the trust assumptions to hold as written put the control plane on a server, or on an admin's own workstation.

### Distribution-neutral first

The join, `k3s check-config`, and the server's flags are K3s's. The pieces that work on any distribution come first: zot or a standalone Spegel, NetworkPolicy, and the network plugin's own encryption.

## Tests

A CI job runs a K3s server and two K3s agents in containers, joined with a real token:

- each host pulls only its trust group's images, first from zot, then from a peer, and a second pack gives the same digest;
- keys reach engines on both hosts; a host that labels itself gets no engine; a tag label its owner isn't cleared for is refused;
- the Job reaches the internet on 443, and Lemonade doesn't; a pod other than the gateway can't reach Lemonade on another host;
- pausing one host keeps a label served on two hosts working, and a label on one host gets the descriptive 503, then recovers;
- a host deletes its own Node, its streams end, and it can't delete another;
- the restore drill passes.

On hardware: two Strix Halos, and a discrete-GPU host for its own conformance values.

## The evidence

On a prototype, with K3s v1.37.2 on two Strix Halos over 1 GbE (single runs unless noted):

| Step | Time |
| --- | --- |
| Create a join token | 0.46 s |
| Join to Node Ready | 8.4 s |
| A new host's first answer | 180 s, 158.5 s of it pulling a 17.4 GB model from a peer |
| Pack Qwen3-30B-A3B Q4_0 (17.4 GB) as one layer | 32–40 s each; three packs on two hosts gave the same digest |
| A slept host rejoining | 23.7–23.9 s (two runs) |

A second host gave 2.08× and 2.11× the agent throughput (two runs each), under an agent load with no pauses that saturated the engine. Both are above 2×, which suggests the one-engine runs were also bound by their slots, 16 sessions on 4 slots against 8; and the two hosts ran different kernels.

Spegel didn't advertise images imported before a host joined, so a late joiner got 404 from it for more than 11 minutes. That's why zot holds every image.

## Open questions

- How a host's trust-group label stays consistent with its tag labels; one option makes the group's name its sorted tag set, checked by the Node policy.
- Where the registry's certificate comes from, since the gateway's CA is constrained to the gateway's names; a separate long-lived CA under the control-plane host's stable name is the leading option.
- Whether zot accepts mTLS reads and password writes in one configuration, and whether its images are signed.
- Whether a node's own credential may cordon its Node and evict its pods.
- Whether image volumes work on Rancher Desktop's containerd.
- How fast Node Feature Discovery restores an extended resource that the kubelet zeroed.
- Whether a reboot clears GPU memory on a Strix Halo: a test writes a nonce to GPU memory, reboots, and searches for it.
- Whether `helm upgrade --wait` finishes while a host sleeps.

## What brings it in

A second host joining.

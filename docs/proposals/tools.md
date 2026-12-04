# Proposal: shared tools, through the gateway's `/mcp`

Status: discussed in [issue 53](https://github.com/lemonade-sdk/lemonnetes/issues/53). The first and third of four parts are built, and [design.md](../design.md#tools) describes them; the other two are planned, on the [roadmap](../../ROADMAP.md#tools-beyond-the-code-runner).

## The problem

People in a chat app such as Open WebUI, and agents such as Claude Code or one running unattended, want tools: run code, search the web, search a team's documents. A tool is a way out for whatever data reaches it. A code runner shared by two labels can hand one label's files to the other, and a web search sends its query to the internet. So a tool must follow the same rule an engine does: the key decides which data reaches it, never the request.

## The design

```mermaid
flowchart LR
  client["A chat app or an agent, with a person's key"] -->|"HTTPS /mcp"| gateway["Gateway: checks the key, sets the session's tags"]
  gateway -->|"l8s-tags"| agw["agentgateway: allows each tool by the tags"]
  agw --> runner["Code runner"] --> sandbox["A sandbox per call"]
  agw --> perlabel["A tool server per label (part 2)"]
  agw --> fetch["Docs fetcher (part 3)"]
  control["Control"] -->|"writes its configuration from the Tools"| agw
```

### A Tool, declared like a Model

A Tool resource names its MCP server, states its capabilities (whether it reaches the internet, holds a credential, or has side effects), lists the tags it's approved for, and sets its isolation; part 4 adds its approval rule. Control applies the rule below and writes agentgateway's configuration from the Tools, so a new tool needs no change to the gateway. Only the tools' descriptions, and with part 4 the approval rule, can change; a new label, a new server, or new capabilities make a new Tool.

### Who a tool serves

A tool serves a session whose every tag it's approved for. A tool that reaches the internet serves public sessions only, whatever it's approved for; results from such a tool carry `integrity: untrusted`. A setting per tag that lets data of that tag leave is a roadmap item, brought in by a team asking for it.

### Isolation: per call or per label, never shared

A Tool declares one of two:

- **Per call:** each call runs somewhere new, an agent-sandbox sandbox deleted after the call. The code runner works this way.
- **Per label:** one instance of the tool's server for each label in use, which control creates and removes as it does engines. Team documents search works this way, with each label's documents mounted read-only into its own instance.

No tool server holds two labels' data at once, except a per-call tool's own front end, which keeps nothing between calls.

### Approvals: the gateway holds the call

Part 4 adds the Tool's `approval` field, its approval rule: `never`, `always`, or `agent`, when a key issued to an agent makes the call; the built parts have no such field. Under a rule that asks, the gateway holds the call until the person approves it, through `l8s approvals` or inline in the chat app through MCP elicitation where the client supports it. Which versions of Open WebUI and Claude Code support elicitation is checked before that part lands. A timeout refuses, and every decision is audited.

### The sandbox: a locked-down container now, a VM later

The code runner's sandboxes run under restricted Pod Security, with no network, no service-account token, CPU, memory, and time limits, and no grace period, and each is deleted after its call. A values setting takes a VM runtime class later, as the [Firecracker proposal](firecracker-agents.md) describes. Until then, a sandbox shares the host's kernel, a risk [security.md](../security.md) states.

### Lemonade's own `/mcp` stays unreachable

Lemonade's MCP tools choose engines inside its pod and bypass routing by exact label. A tool backed by a model calls the gateway's own routes, which check the label.

### Agents' keys

A Session gains an optional agent name and tool list, never wider than the person's clearance, and the audit shows "agent X for person Y". Every tool call and sandbox carries the caller's kind, never an identity: `person`, `agent-supervised` (an agent with a person present to approve, such as Claude Code in a Coder workspace), `agent-unattended`, or `unknown`. The key carries it, set when it's issued, as in `l8s key create --agent NAME [--unattended]`, and a Coder workspace's key is supervised by default. Approval rules may depend on it: always ask for an unattended agent's call, and ask a supervised session's person inline. Part 1 already passes the kind from the gateway to the tool servers, which label each sandbox with it, as `unknown`; part 4 fills it in.

## Four parts

1. **The core (built):** the Tool resource, control's rule and configuration, the gateway's `/mcp`, agentgateway, and the code runner, per call, with CI on the CPU.
2. **Per-label instances,** with team documents search.
3. **An internet tool (built):** a docs fetcher for the sites an operator lists, public only, with untrusted results, behind an egress proxy that connects only to those sites; its approval rule becomes `agent` with part 4. Web search, through a self-hosted SearXNG or a search API, stays an option.
4. **Approvals and agents' keys:** the gateway's hold, `l8s approvals`, MCP elicitation, and the caller's kind.

## Open

- **MCP's 2026-07-28 revision.** It replaces `initialize` with `server/discover` and per-request metadata, and adds HTTP headers that repeat the method and tool name. The gateway passes the methods of the 2025-11-25 revision only, so a client speaks that revision or an earlier one. Passing the new revision means checking that those headers match the body.
- **Open WebUI holds one key per connection.** An admin adds an MCP connection with one key, so everyone who uses it works at that key's label. Access control in Open WebUI scopes the connection to the people cleared for it; a key per person would need Open WebUI to send each person's own.
- **A key on `/mcp` and MCP's authorization.** MCP's authorization is OAuth 2.1; whether a bearer key fits clients that expect it is open. Claude Code and Open WebUI take a bearer key in a header.
- **A tool's own timeout.** agentgateway waits 600 seconds for any tool, as the gateway waits for agentgateway; each tool bounds its own work.

## Checked instead

- **kmcp 0.4.0 and ToolHive 0.73.0,** each an operator with CRDs for MCP servers: kmcp has no tool allowlist or egress fields, and ToolHive's broker and authorization repeat what the gateway and agentgateway already do. Tool servers are plain Deployments and Services instead.
- **agentgateway with its controller,** through the Gateway API: its 1.3.1 CRDs fail on K3s 1.37, with 51 CEL rules over the cost budget, while 1.4.0 and later install. The standalone binary needs no CRDs or controller, only a configuration file.
- **A route per label,** for labels with a live key: agentgateway reloads a mounted ConfigMap after the kubelet updates it, up to about a minute later, so a new label's first key would wait for its tools. A rule per tool on the tags header needs a change only when a Tool changes.
- **agent-sandbox's own MCP server,** which lets the model create, name, and keep sandboxes across calls, and run commands in any of them by name: a sandbox would outlive its call, and another session could reach it.

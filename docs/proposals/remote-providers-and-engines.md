# Proposal: remote providers and remote engines

Status: on the roadmap, as [cloud models for public data](../../ROADMAP.md#cloud-models-for-public-data) and [remote engines](../../ROADMAP.md#remote-engines); not built.

## The problem

Some teams want models that Lemonnetes doesn't run:

- a cloud model for public work, such as a frontier model for a hard question with no sensitive data in it;
- an outside endpoint they already trust for some labels, such as a company-approved cloud tenant, another team's servers, or Lemonade running natively on a Windows host for a Windows-only recipe such as Ryzen AI LLM, since pods on Windows get no NPU.

The risk is a conversation with tags reaching a third party. Two kinds cover it:

- a **remote provider** is a public cloud model, for public data only;
- a **remote engine** is a specific outside endpoint that an admin trusts for named labels.

## Remote providers

### Public by construction

A `RemoteProvider` resource names an endpoint, a Secret reference, and its models. A CEL rule on the CRD pins its label empty and its endpoint to `https://`, so the API server, not a value or a manifest, keeps a provider public, and no typo can widen it. Every dispatch is authorized like an engine's: the request, every retry, and, once they exist, a router's candidates and any helper that reads the prompt. A provider passes only for the empty label, and a key with tags asking for a provider's model is refused as a model its label doesn't list.

### A deliberate choice, every time

- **Opt-in keys.** A Session field, set when the key is issued and checked by the admission policy, allows provider models, reached at the providers' own front-door name. The gateway refuses provider models on any other key, so a person's everyday public key never reaches a third party.
- **Named models only.** A provider's models are named `<provider>/<model>`, never a local model's name. Public chat reaches a provider only when the person names its model.
- **Busy or down never means the cloud,** for any label. A request for a local model waits in the queue's hold or gets an honest 503; nothing overflows to a provider.

### Dispatch

The gateway calls providers itself, with hyper and rustls, starting with OpenAI's chat-completions format:

- it verifies the provider's certificate, against the system's roots or a CA bundle on the resource;
- it rebuilds the body from the route's allowlist, with the model renamed and llama.cpp's fields left out;
- it sends only `Authorization` (the provider's key), `Content-Type`, and `Accept`, plus `Host` and `Content-Length`, which HTTP requires. No client header, label header, Lemonnetes key, or person, Session, or request identifier leaves;
- on OpenAI models whose docs give `prompt_cache_key` separate cache accounting (GPT-5.6 and later, marked per model on the resource), it sends a per-Session key, an HMAC of the Session's ID, so cache hits stay within one Session. OpenAI documents separate keys as helping "prevent cache-hit probing across users"; whether that fully isolates hits isn't tested.

A provider is a destination with its own admission, under the queue's caps per person. A failed connection, a 429, or a 503 holds it out for its `Retry-After`, or 10 seconds. While it's held out, its models get a 503 at once, and its waiting requests count against its own cap, never the queue's global bound, so an outage of the internet link removes only its models and local engines keep serving. A certificate that doesn't verify holds the provider out before any byte goes out, a 401 or 403 is passed on with no retry, and no request ever falls back to another destination.

### Keys for providers

One Secret in the release's namespace holds the team's shared key for each provider, and optional personal keys that override it for one person. A missing personal key falls back to the shared key: the credential changes, never the destination. The gateway mounts the Secret read-only, without `subPath`, and rereads it, so adding a key causes no restart of the front door. Control decides on metadata only, and the gateway's ServiceAccount has no rights on Secrets. Anyone who can create a Pod in the release's namespace can read the Secret; operators can't.

`l8s provider add` reads the key from standard input, writes the Secret, and creates the resource, with no option for tags. `l8s provider key set <provider> --user <person>` adds or replaces a personal key the same way. The operator sees each personal key, as with Lemonnetes's own keys until [keys are encrypted to each person](../../ROADMAP.md#keys-encrypted-to-each-person).

### Only the gateway reaches providers

The gateway gets egress on 443 to the registered endpoints only; its other egress stays limited to cluster DNS, Lemonade, and the API server. Engines, Lemonade, and agents get none. NetworkPolicy matches addresses, not names, so the method depends on the provider:

- a NetworkPolicy `ipBlock`, for a provider that publishes stable API ranges: Anthropic publishes fixed inbound ranges for its API, which it says "will not change without notice";
- otherwise an egress proxy in its own namespace that admits only the registered host names: OpenAI publishes no inbound range for its API.

DNS lookups are a way out too, which [the DNS allowlist](dns-allowlist.md) closes.

### Lemonade's cloud recipe stays blocked

The gateway routes none of Lemonade's `/v1/cloud/*` or `/v1/install`, engines have no egress, and Lemonade's configuration names no cloud providers. Lemonade's cloud recipe suits one Lemonade serving its own users: it calls providers from Lemonade's pod, keeps their keys in Lemonade's environment, passes session headers on as they arrive, and lists cloud models to every client. In Lemonnetes, Lemonade's pod has no egress and runs engines for several labels, so the gateway makes provider calls instead.

### Why Lemonnetes's own

Gateways that route to clouds fall back on errors, and none pins a destination to public data. LiteLLM v1.111.1's tags are routing directives, and a request whose tags are exhausted falls back "to the default pool if one exists"; Portkey v1.15.2 falls back on any non-2xx status by default; and Agent Router v1.3.0 falls back on 5xx. The provider side is estimated at about 1,000 lines, tests included.

### Proved by a recorder

A recording proxy sits in front of an OpenAI-compatible stand-in, llama-server outside the cluster, registered as a provider. Every conversation carries a canary string per tag, the engines with tags are taken offline, and every route runs with keys that have tags. No tagged canary may reach the recorder, and one public call proves it's listening. Canaries also go in identifying headers and body fields, such as `traceparent`, `user`, `safety_identifier`, and `prompt_cache_key`; none may reach the recorder. The tests check decisions, status codes, audit lines, and the recorder's contents, never generated text, so they hold whatever path a later change adds. Further tests: a tag or an `http://` endpoint is refused at admission; a key without the opt-in is refused a provider's model; the stand-in blackholed, then hung, leaves local requests unaffected; and `provider key set` takes effect with no restart.

### What stays accepted

[security.md](../security.md) states these once providers exist:

- a provider sees every public conversation sent to it, and could alter its answers;
- an `ipBlock` admits every host in the provider's ranges, shared cloud and CDN ranges included;
- a stolen provider key reads what the provider keeps under it: at OpenAI, Responses API state for 30 days, files, and batches;
- providers scope their prompt caches per organization, so Lemonnetes's users of one provider share its cache, which is accepted for public data;
- a person with a personal key can be linked at the provider, by their choice;
- no egress rule stops a compromised gateway from sending to its own account at the same provider;
- the client decides that a conversation is public, by its choice of key, so a wrong-key send on an opted-in key reaches a third party.

## Remote engines

A `RemoteEngine` is its own kind, so a provider's manifest can never carry tags. An admin trusts each one for named labels. Lemonnetes can't check a remote engine's isolation, so its trust rests on the admin's setting, and its status shows `remote-unverified`. Each has:

- a pinned certificate;
- a credential, in a Secret;
- a readiness URL, which the gateway polls;
- a stated promise about cache isolation: no prefix cache shared across conversations, or a per-conversation salt such as vLLM's `cache_salt`.

Dispatch, admission, and the hold work as for a provider, without the empty-label rule. Lemonade serves no TLS of its own, so a remote Lemonade sits behind a TLS terminator. Formats beyond OpenAI's chat completions come later, for both kinds.

## The evidence

Design analysis; demand isn't measured. Published: of 17 API providers tested from California in September and October 2024, 8 cached prompts and 7 shared their caches globally across users, OpenAI's text-embedding-3-small API among them, since patched; Anthropic's Claude 3 Haiku and OpenAI's GPT-4o mini APIs shared them per organization (Gu et al., ICML 2025, arXiv 2502.07776). Providers' documentation, read on 2026-12-01: OpenAI's prompt-caching guide, and Anthropic's and OpenAI's pages on IP addresses.

## Open questions

- Which existing recording proxy stands in front of the stand-in. It must terminate TLS with a CA the test supplies, and write each request's headers and body where the test reads them.
- The first-byte timeout for providers.
- Whether to use workload identity federation, which OpenAI and Anthropic both offer, in place of stored keys.
- How to bound the team's shared token quota at a provider, which caps per person don't.
- Whether Lemonade's router, once adopted, ever lists provider models as candidates; under the rules above, it doesn't.

## What brings it in

- **Remote providers:** a team asks for cloud models on public data.
- **Remote engines:** a team needs an outside endpoint, or a Windows-only recipe, for a label.

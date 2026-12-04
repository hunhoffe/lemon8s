# Proposal: the queue by band

Status: on the [roadmap](../../ROADMAP.md#the-queue-by-band), not built.

## The problem

In the first release, each engine admits 4 running requests and 32 waiting, each for up to 30 s, first come, first served, and a key waits on the engine it last used even while another engine of its label is idle ([design.md](../design.md#bounds-before-and-after-the-key-on-main)). People and agents share that line:

- an agent burst fills an engine's 4 running requests, and a person's request waits behind it;
- one key can hold all 4;
- a request whose engine isn't ready gets a 503 at once, even if the engine will be ready in seconds.

This proposal gives each key a band, serves people first, and waits for exactly the engines a request may use: with a label on several engines, a held request takes the first of them that frees, rather than the one it last used.

## The design

### Bands

Each Session gets a band, fixed when the key is issued:

- **interactive:** a person is waiting for the answer, whatever the client, a chat app or a coding agent the person is driving;
- **agent:** unattended work, such as a hosted agent running on its own.

The key's band sets the priority, never the route or the client. A person's own key is interactive; a person who runs an unattended agent uses an agent-band key, and the caps below bound misuse of an interactive one.

### Admission

The gateway keeps, for each engine, its running count and its capacity, the engine's `--parallel` slots, and one queue of waiters:

- **Interactive first,** with one slot per engine kept for interactive keys when the engine has 2 or more slots.
- **Late binding.** A waiter may use any engine whose label equals its key's exactly and that serves the model it asked for, so late binding never switches models. When any slot frees, the first eligible waiter, interactive first, takes it, so a request goes to whichever trusted engine frees first. A waiter re-reads its candidates whenever an engine turns ready, and per-engine state is kept per replica.
- **The hold.** With no engine ready for its label and model, a request waits up to 60 seconds, then gets `engine_not_ready`, naming the label and why. A streamed request is kept open with SSE comments, and the first comment sends the response's headers, so from then on `engine_not_ready` comes as the stream's error event, as a [cut](live-cuts.md#what-a-cut-looks-like) does; a 503 is only for a response whose headers haven't gone out. The hold also covers an engine scaling up from zero.
- **Caps per person.** Each person has caps on requests in flight, and their agents count against them, interactive ahead of agent within the person's share, so starting more agents doesn't buy a larger share.
- **Fairness within a band** by service received, counted in tokens with the Virtual Token Counter (Sheng et al., "Fairness in Serving Large Language Models", OSDI 2024), per person, then per Session. Prompt and output tokens get weights that a measurement under real agent load sets. Tokens don't depend on which host served them, so people served by a slower host aren't overcharged.
- **One agent prefill at a time.** While interactive work runs or waits on an engine, at most one agent-band request prefills there. And while an interactive request waits on a host, new agent requests wait on that host's other engines too, since engines on one GPU split its decode; a floor keeps agents from starving. A sibling engine's decode cost a running chat about 42% ([findings](../findings.md#3-what-does-keeping-labels-apart-cost)), so new agent requests on a host also wait while more than k chats run there, with k of 0 or 1 set by a measurement. This gate is a timing channel between labels: one label's agents can see when another label's people are busy.
- **Bounds.** A prompt longer than the engine's context is refused before it queues. At most 1,024 requests wait, each for at most 600 seconds. Past the first bound, 429 `engine_busy` with `Retry-After` (the median wait, at least 1 s); past the second, 503 `engine_busy`. Those bounds alone invite retry loops, since 1,024 waiters can be about 26 minutes of work and OpenAI's SDK retries 429 and 5xx twice by default. So each band's queue is sized by Little's law, sheds early on time in queue, as CoDel does, and adds ±50% jitter to `Retry-After`.
- **Failures.** A failed connection holds that engine out for 10 seconds, and the request, like one whose dispatch was refused, goes back to the head of its band once, without that engine. Repeated errors eject an engine for a while, with Envoy's outlier-detection parameters.

Every default ships as a chart value, so a measurement retunes it without code. Once the engines have a per-Session cache, requests stick to the engine that holds their Session's cache.

The gateway exports each engine's demand, running plus waiting, which KEDA can read to scale engines from zero ([engine pods](engine-pods.md)).

### Why Lemonnetes's own

Nothing upstream waits for a slot among exactly a subset of trusted engines. tokio's `Semaphore` and tower's `ConcurrencyLimit` limit one pool. The Gateway API Inference Extension's flow control returned 503 with the trusted engine full and another idle, and the llm-d router closed [issue 3077](https://github.com/llm-d/llm-d-router/issues/3077) by deprecating endpoint subsetting as "incompatible with flow control saturation", with its removal planned for v1.3 or later ([issue 4759](https://github.com/llm-d/llm-d-router/issues/4759)). llama-gate v0.2.0 has priority bands and the Virtual Token Counter, but counts tokens with llama-server's own tokenizer, so Lemonade in front breaks it; it's worth another look if that changes. Superfluid serves people ahead of agents, but replaces Lemonade as the engine front and shares caches across keys. The queue ports a prototype's dispatcher (563 lines, with its metrics), which already has bands, a kept interactive slot, bounded queues, and expiry, and adds what Lemonnetes needs: an estimated 500 lines of code and 350 of tests.

### Changes to the resources

- `band` on the Session: `interactive` by default, or `agent`, immutable like the rest of its spec.
- `parallelism` on the ModelDeployment: 4 by default, passed to the engine's `--parallel`.
- A cap per person on requests in flight, with a chart default, refused as `user_busy`.
- `l8s key create --band agent`.

## Tests

End-to-end on the CPU:

1. **People first under an agent burst:** an engine with 2 slots, 6 long agent-band streams, then an interactive request. Its first token arrives before every queued agent's, within twice the unloaded time to first token.
2. **It waits for its trusted engine:** with the `finance` engine busy and the `legal` engine idle, a `finance` request waits and is served by `finance`, never `legal`.
3. **Late binding:** two engines for one label, both busy; a waiter goes to whichever frees first.
4. **The bound:** with the queue's cap set small, the extra request gets 429 with `Retry-After`.
5. **The hold:** with an engine scaled to zero, a request waits until it's ready, then is served.
6. **Caps:** with one person's agent-band requests at their caps, that person's interactive request still gets the next slot.

## The evidence

On a prototype gateway on a Strix Halo, with Qwen3-30B-A3B Q4_0 on Vulkan, 4 slots, and prompt caching on, under an agent load with no think time or tool pauses that saturated the engine:

- a chat's first token came in 0.27 s at p50 with priority (two runs), against 40–70 s behind the agents without it (statistic and n not recorded);
- priority cost about 1% of the agents' throughput, 77.3 against 78.3 tok/s, though from different load drivers on different days;
- with 3 shared slots and 1 kept for interactive work, under a 12-request agent burst, an interactive request started at once, with its first token at 0.44 s, and a second took the next slot ahead of 9 queued agents (single run).

Published agent sessions are far sparser than that load: in FreeInference, user idle time is 49.1% and tool execution 22.3% of session time (means over sessions). And use is concentrated: over 14 months of one hospital's employee chatbot, the top 20% of users consumed 69.4% of tokens (InternalGPT, PLOS Digital Health, 2026).

## Open questions

- **Usage counts.** Fairness in tokens needs the engine's counts, and Lemonade's Messages route reports 0 for every count in llama.cpp streams until it asks llama-server for usage, a two-line change upstream ([design.md](../design.md#claude-codes-settings-on-main)). Wall time from dispatch to end would need no counts.
- **The parameters.** The kept slot, the agent floor, k, and the token weights rest on the prototype's few runs under a saturating load, until a measurement under real agent load retunes them, such as GitHub Copilot's agent trace replayed beside BurstGPT's chat trace, reporting the p99 of the worst gap between tokens and tasks per GPU-hour.
- **Separate agent engines.** Whether each label needs an engine of its own for agents.

## What brings it in

Either:

- people's first tokens missing the chat target, a p99 time to first token of 2.0 s or less for an uncached prompt of up to 2K tokens, while agents run;
- the audit showing one person holding an engine's 4 running requests while others wait.

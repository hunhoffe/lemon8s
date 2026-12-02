# Proposal: live cuts and honest stream endings

Status: on the [roadmap](../../ROADMAP.md#live-cuts-and-honest-stream-endings), not built.

## The problem

In the first release, revocation reaches new requests at once, and streams only at their end ([design.md](../design.md#revocation-on-main)):

- **A revoked key's current answer runs to its end.** Closing a key, its expiry, deleting its person, or narrowing their clearance refuses the key's next request, but an answer already streaming continues. Its bound is its `max_tokens` over the decode rate: minutes, for Claude Code's 32,000 output tokens ([derived in design.md](../design.md#bounds-before-and-after-the-key-on-main)).
- **A stream's ending reaches only the audit log.** The gateway logs a stream as completed only if its last complete event is `data: [DONE]` or the Messages API's `message_stop`, and otherwise as failed, but it adds nothing to the stream itself, so a client whose stream the engine ends early, but cleanly, sees no error.

Control already does the hard part. Whenever a Session, a User, a clearance, a ModelDeployment, a Model, or a Node changes, it re-checks every open request and returns the ones that no longer pass, each with its reason. The gateway uses that today to withhold answers that aren't streamed. This proposal delivers the same cuts to streams.

## The design

### Delivering a cut

A cutter task waits for control's change signal, marks the change seen, re-checks, and cancels each returned request's token. Marking the change seen before the re-check matters: a change that lands during the re-check then triggers another, instead of losing its cut.

Each open request registers its cut handle the moment control opens it, before anything can dispatch it. A cut that arrives between opening and dispatch names a request that dispatch then refuses, so nothing streams. Each request ends exactly once: completed, failed, or cut. The queue by band shares this seam: it attaches its slot to the same handle, so a cut also frees the slot.

### What a cut looks like

The gateway frames streams at event boundaries, so it only ever adds an event between two of the engine's events. A cut ends the stream with its format's error event, and the format's success event never comes:

- **Chat completions:** `data: {"error":{"message":"…","type":"access_revoked","code":"<reason>"}}`, with no `data: [DONE]`. OpenAI's Python SDK raises `APIError` on a chunk that carries `error`.
- **The Responses API:** `event: error`, with `{"type":"error","code":"<reason>","message":"…","sequence_number":<next>}`, and no `response.completed` or `response.incomplete`.
- **The Messages API:** an `error` event, and no `message_stop`.

A cut before the headers go out is a 403 `access_revoked`, never a 200. A cut answer that isn't streamed gets the same 403. Either way, the gateway closes its connection to the engine.

### Honest endings

A stream counts as whole only on its format's last event: on chat completions, `[DONE]` after a chunk with `finish_reason` set; on the Responses API, `response.completed`, or `response.incomplete`, which ends a response that stopped early, such as at `max_output_tokens`, and which the gateway passes on with its status and its `incomplete_details.reason`; on the Messages API, `message_stop`. A stream that ends any other way ends with an error event, `engine_stream_truncated`.

On chat completions and the Responses API, Lemonade sends an SSE comment, `: ping`, every second while an engine's response is open, so silence means Lemonade or its host is gone, and their idle timeout for streams drops from 60 seconds to 10. On the Messages API, Lemonade sends nothing while the engine reads the prompt, so its streams keep their 10 minutes. Answers that aren't streamed keep 600 seconds.

The gateway rewrites each event's `model` by parsing the event's JSON, never by replacing bytes. SSE framing comes from the `sse-stream` crate if it passes Lemonade's events through unchanged, `: ping` comments included, and otherwise from 60 lines of the gateway's own.

### Size

Estimated at 280 lines of gateway code, 250 of unit tests, and 150 of end-to-end tests.

## Tests

End-to-end on the CPU, on every distribution, on each streaming route:

1. **Revoked mid-stream:** deleting the User ends the stream with `user_revoked`, no success event, within 5 s.
2. **Expired mid-stream:** a Session set to expire 20 s ahead ends its stream with `session_expired` at expiry, within 3 s.
3. **Closed mid-stream:** deleting the Session ends the stream with `session_closed`.
4. **Clearance narrowed:** dropping the tag from the person's clearance ends the stream with the clearance's reason.
5. **Engine replaced:** deleting the stream's ModelDeployment ends it with a cut.
6. **The engine stops:** the engine's count of generated tokens, read at the cut and 5 s later, doesn't grow.
7. **Lemonade killed:** deleting its pod with no grace period ends the stream with `engine_stream_truncated`.
8. **An answer that isn't streamed,** revoked while it's generated, gets 403 `access_revoked`.

After it merges, a measurement on the GPU: time from a revocation to the stream's end, tokens generated after a cut, a revoked key's refusal time, and time from `l8s session create` to the key's first use, with 200 samples per route in each of 5 blocks (1,000 per route), reporting p50, p99, and the maximum.

## The evidence

On a prototype gateway on a Strix Halo, with Qwen3-30B-A3B Q4_0 on Vulkan and a control design different from Lemonnetes's:

- narrowing a clearance cut a live stream 11–22 ms after control applied the change (n not recorded), and 312–962 ms after an operator's `kubectl patch`, `kubectl` included (six runs);
- a killed engine's stream ended as `engine_stream_truncated` 0.84 s after one SIGTERM to its llama-server, and the engine was reloaded 8.8 s after it (one run);
- when a second host was stopped with `k3s-killall.sh`, its 3 streams ended the same way 0.9 s after (two runs).

These aren't claims about Lemonnetes's gateway until the measurement above runs. Among existing proxies, agentgateway documents that "a request that is already in flight when you delete a key can still complete", and Envoy Gateway checks a request once.

## Open questions

- **Does Lemonade stop generating when the gateway closes the connection?** Test 6 answers it. If it doesn't, the queue keeps the slot counted until the engine finishes, and it becomes a request to Lemonade.
- **A hung engine under a live Lemonade isn't detected.** Lemonade keeps sending `: ping`, so the idle timeout can't see it, and Lemonade's health report missed a stopped engine for 37.1 s in one measurement.

## What brings it in

Either:

- a team policy that sets a revocation bound below that output time;
- the first revocation with a stream open.

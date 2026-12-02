# lemon8s tests

Every suite runs against a live install, through the same API key apps use, and with Python's standard library and pytest only.

| Suite | What it checks | Runs in CI |
| --- | --- | --- |
| [e2e](e2e) | Keys, the backend, the GPU, and an answer | Every Kubernetes flavor, in the Check workflow |
| [isolation](isolation) | One user's conversation never reaches another user | K3s, in the Isolation workflow, with one llama.cpp slot and with four |
| [bench](bench) | Tokens per second, time to first token, and latency, at several requests at once | K3s, in the Isolation workflow, reported in the run's summary |
| [drills](drills) | Losing the pod or its backend mid-answer: no hang, no misrouted answer, models and keys kept | K3s, in the Isolation workflow |

## Run them against your own install

With the README's port-forward and `OPENAI_BASE_URL` and `OPENAI_API_KEY` set, and the backend your install runs:

```bash
pip install --require-hashes -r tests/requirements.txt
export LEMON8S_ADMIN_API_KEY=$(kubectl -n lemonade get secret lemonade-api-key -o jsonpath='{.data.admin-api-key}' | base64 -d)
LEMON8S_ISOLATION=1 python -m pytest tests/isolation --backend vulkan --model Qwen3-4B-Instruct-2507-GGUF
python tests/bench/bench.py --model Qwen3-4B-Instruct-2507-GGUF --concurrency 1,2,4,8 --output bench.json --lemonade-bench
LEMON8S_DRILLS=1 python -m pytest tests/drills --backend vulkan --model Qwen3-4B-Instruct-2507-GGUF -rA
```

The drills break the install on purpose: they delete its pod, kill its llama-server, and restart it under load. Run them on an install nobody else is using.

## Cross-user isolation

lemon8s gives every app one shared API key, so Lemonade can't tell users apart, and nothing but Lemonade and llama.cpp keeps their conversations apart. The tests give each simulated user a random six-digit secret in their system prompt, then fail if any other user's answer, or any endpoint the shared key can read, repeats it. They reproduce these known leak classes:

| Leak | Test |
| --- | --- |
| An app's system prompt reaching another app's requests, as in lemonade-sdk/lemonade#3228 | `test_a_secret_does_not_reach_the_next_user`, through chat completions, responses, Anthropic messages, and Ollama chat, and with a prompt that differs only in its secret, which reuses the previous prompt's cache |
| Users decoded together getting each other's answers, as in ggml-org/llama.cpp#25992 on gfx1151 | `test_concurrent_users_hear_only_their_own_secret` and its streaming twin, with four slots |
| Concurrent requests getting wrong output, as in ggml-org/llama.cpp#33302 | `test_an_answer_is_the_same_alone_and_among_other_users` |
| Another user's prompt read from `slots`, `stats`, `jobs`, `/metrics`, or another shared endpoint | `test_shared_endpoints_do_not_reveal_a_conversation` |

Unless at least half the answers repeat their own secret, a test fails rather than pass without having been able to see a leak. Each leak was injected into a fake server and caught by its test before these tests were committed. A GPU leak such as llama.cpp#25992 shows only on that GPU, so run the suite on the Strix Halo after every image or backend upgrade.

With one shared key, anyone holding a response's ID can continue it through `previous_response_id`, by design. Per-user keys or tags would make that a boundary to test.

## Benchmarks

[bench.py](bench/bench.py) reports the metrics vLLM's `benchmark_serving` and [GuideLLM](https://github.com/vllm-project/guidellm) report, defined the same way, so numbers compare with theirs: time to first token (TTFT), time per output token after the first (TPOT), inter-token latency (ITL), end-to-end latency, and request and token throughput, as means, medians, and 90th and 99th percentiles. Every prompt starts with a random nonce, as in vLLM's random dataset, so no request reuses another's prompt cache, and every answer runs to `--max-tokens`. With `--lemonade-bench`, it also runs Lemonade's own `lemonade bench` in the pod, for llama.cpp's single-request prefill and decode rates.

Save a run with `--output`, then pass it as `--baseline` to a later run: bench.py exits with 1 if throughput falls, or median TTFT or TPOT rises, by more than `--tolerance`, 25% by default.

CI checks bench.py against GuideLLM's mock server, which serves a set TTFT, ITL, and answer length, so a change to bench.py that misreports them fails. It installs only what the mock server needs, from [bench/requirements.txt](bench/requirements.txt).

For a full sweep on your own machine, GuideLLM itself needs PyTorch:

```bash
pip install guidellm==0.8.1
guidellm run \
  --backend kind=openai_http,target=http://localhost:13308,model=Qwen3-4B-Instruct-2507-GGUF,api_key=$OPENAI_API_KEY \
  --tokenizer kind=hf_auto,model=Qwen/Qwen3-4B-Instruct-2507 \
  --data kind=synthetic_text,prompt_tokens=512,output_tokens=128 \
  --profile kind=concurrent,streams=1 --override profile.streams 1,2,4,8 \
  --constraint kind=max_requests,count=32 \
  --output kind=json,path=guidellm.json --output kind=console
```

Lemonade starts llama-server with one slot, so requests beyond the first wait in turn: throughput stays flat as concurrency rises, and TTFT grows with it. To compare, load the model with more slots, which needs the admin key:

```bash
curl "$OPENAI_BASE_URL/load" -H "Authorization: Bearer $LEMON8S_ADMIN_API_KEY" -H "Content-Type: application/json" \
  -d '{"model_name": "Qwen3-4B-Instruct-2507-GGUF", "llamacpp_args": "--parallel 4"}'
```

## Drills

| Drill | Passes when |
| --- | --- |
| Delete the pod mid-answer | The stream ends within two minutes instead of hanging, and the new pod serves the same keys and the model from the volume, without downloading it again |
| Kill llama-server in the pod | Lemonade answers again without the pod restarting |
| `kubectl rollout restart` with three users sending requests | No answer reaches the wrong user, and service resumes within `LEMON8S_DRILL_MAX_OUTAGE_S`, 600 seconds by default |

Each drill records its outage in the JUnit report's properties. Upgrading from the previous chart, rolling back, and reinstalling over the kept volume are drilled in the Check workflow's `e2e-cpu` job, and a wrong model pin in every end-to-end job.

# Continue

[Continue](https://docs.continue.dev) is a coding assistant for VS Code and JetBrains. It chats, edits code, and completes code as you type, with any OpenAI-compatible server. Start with [Connect apps to lemon8s](README.md) for the URL, key, and model names.

## Reach lemon8s from your editor

Continue usually runs on a laptop, not on the lemon8s host. Forward the port over SSH, as [the playbook shows](../playbooks/lemonade-on-kubernetes.md#reach-it-from-another-computer), and use `http://localhost:13308/v1` on the laptop.

## Configure it

Put the key in `~/.continue/.env`, which keeps it out of the configuration file:

```bash
LEMONADE_API_KEY=<api-key>
```

Then add the models to `~/.continue/config.yaml`:

```yaml
name: lemon8s
version: 0.0.1
schema: v1
models:
  - name: Qwen3 Coder on lemon8s
    provider: openai
    model: Qwen3-Coder-30B-A3B-Instruct-GGUF
    apiBase: http://localhost:13308/v1
    apiKey: ${{ secrets.LEMONADE_API_KEY }}
    roles:
      - chat
      - edit
      - apply
    capabilities:
      - tool_use
  - name: Qwen3 Coder autocomplete on lemon8s
    provider: openai
    model: Qwen3-Coder-30B-A3B-Instruct-GGUF
    apiBase: http://localhost:13308/v1
    apiKey: ${{ secrets.LEMONADE_API_KEY }}
    roles:
      - autocomplete
```

Continue reloads the file when you save it, and the models appear in its model picker.

- **The chat model** handles chat, edits, and agent mode. `tool_use` turns on agent mode, which needs a model that can call tools.
- **The autocomplete model** completes code as you type, through `/v1/completions`. It needs a model trained to fill in the middle of code, such as Qwen3 Coder. Both entries use the same model here, so Lemonade loads it only once. A smaller coder model answers faster, at the cost of a second model in the GPU's memory.
- **Download the model first,** with `kubectl -n lemonade exec deploy/lemonade -- lemonade pull Qwen3-Coder-30B-A3B-Instruct-GGUF`. It's about 18 GB, and the first request would otherwise wait for the download.

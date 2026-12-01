# n8n

[n8n](https://docs.n8n.io) builds workflows, including AI agents, from nodes. Its OpenAI credential takes a base URL, so its OpenAI nodes work with lemon8s. Start with [Connect apps to lemon8s](README.md) for the URL, key, and model names.

## Run it on the same host, in Docker

With the port-forward running:

```bash
docker run -d --name n8n --network host --restart unless-stopped \
  -v n8n_data:/home/node/.n8n \
  docker.n8n.io/n8nio/n8n
```

Open `http://localhost:5678`. n8n in another place works the same way, with the URL that matches where it runs, as [Reach lemon8s from where the app runs](README.md#reach-lemon8s-from-where-the-app-runs) describes.

## Add the credential

Go to **Credentials > Create credential**, pick **OpenAI**, and fill in:

| Field | Value |
|-------|-------|
| API Key | the `api-key` |
| Organization ID | leave empty |
| Base URL | `http://localhost:13308/v1` |

Save, and n8n tests the connection by listing the models.

## Use it in a workflow

- **An AI agent or LLM chain:** add an **AI Agent** or **Basic LLM Chain** node, and attach an **OpenAI Chat Model** to it with the credential. Pick the model from the list, or choose **By ID** and type its name, such as `Qwen3-4B-Instruct-2507-GGUF`. An agent that uses tools needs a model that can call them, as that one can. If the node offers **Use Responses API**, turn it off, so that n8n sends chat completions.
- **Embeddings for a vector store:** attach an **Embeddings OpenAI** node with the same credential, and the model `nomic-embed-text-v1-GGUF`.
- **Any other endpoint:** use an **HTTP Request** node. Its **Import cURL** takes a command like this one, with the key in place of `$OPENAI_API_KEY`:

  ```bash
  curl http://localhost:13308/v1/chat/completions -H "Authorization: Bearer $OPENAI_API_KEY" -H "Content-Type: application/json" \
    -d '{"model": "Qwen3-4B-Instruct-2507-GGUF", "messages": [{"role": "user", "content": "Hello"}]}'
  ```

  Then move the key into a **Header Auth** credential, with the name `Authorization` and the value `Bearer <api-key>`, so it isn't saved in the workflow.

A workflow's first request may wait for a model to load. If it times out, raise the node's timeout under **Options**, or load the model first.

# Home Assistant

Home Assistant can use lemon8s as the conversation agent behind its voice assistant, Assist, so that you can talk to your home in your own words and the model controls the devices you expose to it. Start with [Connect apps to lemon8s](README.md) for the URL, key, and model names.

At the time of writing, Home Assistant's built-in OpenAI integration has no setting for the server's URL, and its Ollama integration can't send an API key, which lemon8s requires. So these steps use [Extended OpenAI Conversation](https://github.com/jekalmin/extended_openai_conversation), a community integration installed through [HACS](https://hacs.xyz).

## Reach lemon8s

Home Assistant usually runs on another device, so pick one of the addresses in [Reach lemon8s from where the app runs](README.md#reach-lemon8s-from-where-the-app-runs):

- **Home Assistant Container on the lemon8s host,** run with `--network host`: `http://localhost:13308/v1`.
- **Home Assistant OS or another device on your network:** `http://<host's LAN IP>:13308/v1`, with the port-forward listening on the LAN, and the caveats that section gives.

## Add the integration

1. In HACS, search for **Extended OpenAI Conversation**, download it, and restart Home Assistant.
2. Go to **Settings > Devices & services > Add integration**, and pick **Extended OpenAI Conversation**.
3. Fill in:

   | Field | Value |
   |-------|-------|
   | Name | `lemon8s` |
   | API Key | the `api-key` |
   | Base Url | the URL from above, ending in `/v1` |
   | API Version | leave empty |
   | Organization | leave empty |
   | Skip Authentication | off |

4. Open the new entry's **Configure**, and set **Chat model** to a model that can call tools, such as `Qwen3-4B-Instruct-2507-GGUF`. Keep the default functions, which let the model turn devices on and off.
5. Go to **Settings > Voice assistants**, open your assistant, and set **Conversation agent** to `lemon8s`.

Try it from the Assist dialog: "Turn on the kitchen light."

## Keep it fast and accurate

- **Expose only what you need.** The integration sends every exposed entity with every request, in **Settings > Voice assistants > Expose**. A long list makes each answer slower and needs a larger context.
- **Size the context for the prompt.** If requests fail with context errors, raise Lemonade's context, such as with `--set settings.ctx_size=16384` in an [upgrade](../playbooks/lemonade-on-kubernetes.md#change-a-setting).
- **Keep the model loaded.** A voice request that has to wait for a model to load times out. Load it once after each restart: `kubectl -n lemonade exec deploy/lemonade -- lemonade load Qwen3-4B-Instruct-2507-GGUF`. Other apps that load other models can unload it, since Lemonade keeps a limited number of models loaded at once.

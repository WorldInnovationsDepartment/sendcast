# Generating images

Sendcast can generate an image from a prompt while you write, for example a cover for a blog article you publish with the Site (git) connector. The image is stored like an uploaded file: attach it to any post, set it as a site article's cover, give it alternative text.

## Providers

Set up one or more in **Settings > Image generation**, or with `sendcast set-image-provider`.

| Provider | What it needs | Usually takes |
|---|---|---|
| `openai` | An OpenAI API key. Uses `gpt-image-1` unless you set another model | 20 to 60 s |
| `google` | A Google AI Studio (Gemini API) key. Uses `gemini-2.5-flash-image` unless you set another model | 10 to 30 s |
| `codex` | The [Codex CLI](https://github.com/openai/codex) installed and signed in (`codex login`) on the machine that runs Sendcast. Uses Codex's built-in image generation; no API key | 1 to 2 min |
| `agy` | The Antigravity CLI (`agy`) installed and signed in on the machine that runs Sendcast | 1 to 2 min |

Keys are stored encrypted with the instance's secret key and are never shown again. Settings shows only their last four characters.

Sendcast looks for `codex` and `agy` on the search path and in `~/.local/bin`, `~/.npm-global/bin`, `~/.cargo/bin`, `/opt/homebrew/bin` and `/usr/local/bin`. A system service often runs with a short search path, so give the full path when it is somewhere else:

```sh
sendcast set-image-provider --provider codex --command /home/me/.volta/bin/codex
```

The CLI runs as the user that runs Sendcast, with that user's sign-in. With `install.sh --system` that is the `sendcast` user, so sign in as that user, or use a key provider.

One ready provider is the default. Choose another with the radio button in Settings or `--default true`.

```sh
sendcast set-image-provider --provider openai --api-key "$(cat ~/openai.key)" --default true
sendcast list-image-providers
```

## Generating

In the composer, press **Generate image** under the shared media, or **Generate cover** on a site target. The prompt starts from the article's title and first sentence; change it freely. Choose Wide, Square or Tall. While it runs you can keep writing. Each result offers **Keep as cover** (or **Add to post**), **Try again** and **Discard**. Try again keeps the earlier results.

From the command line, an API client or an MCP client:

```sh
sendcast generate-image --prompt "Flat illustration of paper planes over a teal sea, no text" --shape wide --alt "Paper planes over a teal sea"
```

The answer is the finished job; `media.id` is the stored image. A run that fails answers with its errors and a non-zero exit, like any other command. With `--wait false` the answer comes at once with the job id; ask for it with `sendcast get-image-job --job-id img_…`.

### Codex skills

codex can follow one of its skills while it makes the image, for example a skill of your own that describes your blog's cover style. Sendcast lists the skills codex has on this machine: the folders of `$CODEX_HOME/skills` (or `~/.codex/skills`), its built-in `.system` skills such as `imagegen`, and `~/.agents/skills`, each with a `SKILL.md`. When codex is the chosen provider, the composer shows a **Codex skill** choice under it and remembers the last one. Skills are listed for the user that runs Sendcast, so a system install sees that user's skills.

From the command line, name the skill with `--skill`; `sendcast list-image-providers` shows the names under codex's `skills`:

```sh
sendcast generate-image --provider codex --skill imagegen --prompt "Flat illustration of paper planes over a teal sea, no text"
```

codex is then asked to use the `$imagegen` skill to generate the image. A skill codex does not have is refused with `unknown_skill`; the other providers do not use skills.

## Privacy and limits

1. **Only the prompt is sent.** Sendcast sends the prompt and the requested shape and size to the provider, nothing else: not the post, not your accounts, not your media.
2. **CLIs run in an empty folder.** A CLI runs in a new empty folder under the data directory, which is deleted afterwards. The prompt is passed as one argument, never through a shell.
3. **One generation runs at a time.** Another request meanwhile is refused with `image_busy`.
4. **Only the named CLI can run.** A path given for a CLI must name a file called `codex` or `agy`, so an API token cannot start another program. The CLIs are agents themselves: codex runs with `--sandbox workspace-write` and agy with `--sandbox`, both in the empty folder.
5. **Generations have time limits.** A key provider has 2 minutes, a CLI 5 minutes; a CLI still running at its limit is stopped.
6. **Unused images are cleaned up.** Generated images count against the storage limit like uploads. An image never attached to a post is deleted after 7 days.
7. **Jobs live in memory.** They are kept for an hour after they end and are lost when the instance restarts.

## Errors

| Code | What happened |
|---|---|
| `no_image_provider` | No provider is ready; set one up |
| `provider_not_ready` | The named provider has no key, or its CLI was not found |
| `image_busy` | Another image is being generated |
| `image_key_refused` | The provider refused the key; replace it |
| `image_rate_limited` | The provider's rate limit or quota is reached |
| `image_prompt_refused` | The provider refused the prompt |
| `image_not_signed_in` | The CLI is not signed in on this machine |
| `no_image` | The provider or CLI finished without an image; the message has what it said |
| `image_timeout` | No image within the time limit |
| `image_failed` | Any other failure, with the provider's message |

## Proxies

`SENDCAST_OPENAI_URL` and `SENDCAST_GOOGLE_AI_URL` change the API addresses, for a proxy or a gateway (see [configuration.md](configuration.md)).

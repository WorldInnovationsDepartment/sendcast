# Spec Delta

## Purpose

Lets a person or an agent generate an image from a text prompt, such as a cover for a blog article, with an image provider set up on the instance, and store it as ordinary media for posts.

## ADDED Requirements

### Requirement: Four image providers
The system SHALL offer four image providers: `openai` and `google`, which use an API key entered in Sendcast, and `codex` and `agy`, which run the CLI of that name on the instance's machine with the CLI's own sign-in.

#### Scenario: Providers are listed
- **WHEN** the image providers are listed on a new instance
- **THEN** all four are returned, each with its kind (key or command) and whether it is ready

### Requirement: API keys are stored sealed and never shown
An entered API key SHALL be stored encrypted with the instance's secret key and SHALL NOT be returned by any operation or screen. A listing SHALL show only that a key is saved and its last four characters.

#### Scenario: Key entered
- **WHEN** an OpenAI key `sk-test-abcd1234` is saved and the providers are listed
- **THEN** OpenAI is ready, shows a saved key ending in `1234`, and the full key appears in no answer

#### Scenario: Key removed
- **WHEN** the OpenAI provider is removed
- **THEN** its key is deleted and OpenAI is no longer ready

### Requirement: CLIs are found on the machine
For `codex` and `agy`, the system SHALL look for the command on the search path and in the usual user install folders, and SHALL accept a path given for it when the file is named after that CLI. A command provider SHALL be ready only when its file exists and is executable.

#### Scenario: CLI found
- **WHEN** `codex` is installed in `~/.local/bin` and the providers are listed
- **THEN** codex is ready and its path is shown

#### Scenario: Path given for a missing file
- **WHEN** the path `/nowhere/agy` is saved for agy
- **THEN** the answer is an error at `command` saying the file does not exist

#### Scenario: Path of another program
- **WHEN** the path `/bin/sh` is saved for agy
- **THEN** the answer is an error at `command` saying the file must be named `agy`

### Requirement: One default provider
The system SHALL use the default provider when a generation names none. A provider SHALL become the default when chosen, or when it is the only ready provider. Choosing a provider that is not ready as the default SHALL be refused.

#### Scenario: Only one ready provider
- **WHEN** only the Google key is saved and an image is generated without naming a provider
- **THEN** Google generates it

#### Scenario: No provider ready
- **WHEN** an image is generated and no provider is ready
- **THEN** the answer is the error `no_image_provider` with a hint naming Settings and `sendcast set-image-provider`

### Requirement: Generate an image from a prompt
The system SHALL generate one image from a prompt and a shape (`wide`, `square` or `tall`, wide by default) with the chosen provider, and SHALL store it as media like an uploaded file, with its real type and dimensions and the given alternative text.

#### Scenario: Wide cover with OpenAI
- **WHEN** an image is generated with OpenAI, the prompt "Paper planes over a teal sea" and the shape `wide`
- **THEN** OpenAI is asked for a landscape image and the stored media is a PNG whose width is greater than its height

#### Scenario: Empty prompt
- **WHEN** an image is generated with an empty prompt
- **THEN** the answer is an error at `prompt` and no provider is called

### Requirement: codex can be told to use one of its skills
The system SHALL list with the codex provider the skills codex has on the machine, by name and the start of its description. A generation with codex SHALL accept one of their names and SHALL ask codex to use that skill (`$<name>`). Any other skill SHALL be refused at `skill`.

#### Scenario: Where skills are found
- **WHEN** a folder with a `SKILL.md` is in `$CODEX_HOME/skills` (or `~/.codex/skills`), its `.system` folder or `~/.agents/skills`
- **THEN** codex lists it as a skill

#### Scenario: A chosen skill
- **WHEN** codex has the skills `blog-covers` and `imagegen` and an image is generated with codex and the skill `blog-covers`
- **THEN** codex is asked to use the `$blog-covers` skill and the job names the skill

#### Scenario: Unknown skill
- **WHEN** an image is generated with the skill `nope`, which codex does not have
- **THEN** the answer is an error `unknown_skill` at `skill` and nothing runs

#### Scenario: Skill with another provider
- **WHEN** an image is generated with agy and the skill `imagegen`
- **THEN** the answer is an error at `skill` saying agy does not use skills

### Requirement: Generation runs as a job
Each generation SHALL be a job with an id and a state (`running`, `done` or `failed`). A caller SHALL be able to wait for the result in the same request or get the job id at once and ask for the job later. A done job SHALL carry the stored media; a failed job SHALL carry its problems.

#### Scenario: Poll a job
- **WHEN** a generation is started without waiting and its job is asked for until it ends
- **THEN** the job is `running`, then `done` with the stored media

#### Scenario: Unknown job
- **WHEN** a job id that does not exist is asked for
- **THEN** the answer is a not-found error

### Requirement: One generation at a time
The system SHALL run at most one generation at a time on an instance and SHALL refuse another while one runs, with the running job's id.

#### Scenario: Second request while running
- **WHEN** a generation is started while another is running
- **THEN** it is refused with the error `image_busy` naming the running job

### Requirement: Generation has a time limit
A generation SHALL fail after 2 minutes with a key provider and after 5 minutes with a command provider, and a command still running SHALL be stopped.

#### Scenario: CLI hangs
- **WHEN** the command of a command provider does not finish within its limit
- **THEN** the job fails with the error `image_timeout` and the command is no longer running

### Requirement: Failures say what happened
A failed generation SHALL report why: a refused key, a prompt refused by the provider, a quota or rate limit, a command that ended without producing an image (with the last lines it printed), or a command that is not signed in. The message SHALL NOT contain an API key.

#### Scenario: Key refused
- **WHEN** OpenAI answers 401 to a generation
- **THEN** the job fails with the error `image_key_refused` and a hint to replace the key in Settings

#### Scenario: Command made no image
- **WHEN** the agy command exits without writing an image file
- **THEN** the job fails with the error `no_image` and the last lines the command printed

### Requirement: Only the prompt leaves the instance
A generation SHALL send the provider only the prompt and the requested shape and size. It SHALL NOT send the post's text, accounts or media unless the person put them in the prompt. A command provider SHALL run in its own empty working folder that is deleted afterwards.

#### Scenario: CLI working folder
- **WHEN** codex generates an image
- **THEN** it runs in a new empty folder under the instance's data directory, and the folder is gone after the job ends

### Requirement: Image generation is available to agents
The operations to list, set up and remove providers, generate an image and get a job SHALL be available as CLI commands, HTTP API operations and MCP tools, like every other operation.

#### Scenario: Generate from the CLI
- **WHEN** `sendcast generate-image --prompt "A red guitar" --shape square` runs against an instance with a ready provider
- **THEN** it prints the done job with the stored media's id, which can be used in a post's media

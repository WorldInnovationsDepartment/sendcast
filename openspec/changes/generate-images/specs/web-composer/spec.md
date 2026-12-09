# Spec Delta

## ADDED Requirements

### Requirement: Generate an image while writing
The composer SHALL offer a "Generate image" button below the shared media that opens an inline panel with a prompt, a shape choice (Wide, Square, Tall) as a group of radio buttons, a provider choice when more than one provider is ready, and a Generate button. The panel SHALL NOT be a dialog and SHALL NOT block writing, scheduling or saving.

#### Scenario: Open the panel
- **WHEN** a person presses "Generate image" in the composer
- **THEN** a panel opens below it with the prompt focused, and the button reports itself as expanded

#### Scenario: One provider ready
- **WHEN** only one provider is ready
- **THEN** the panel shows no provider choice and names the provider it will use

### Requirement: Choose a codex skill
When codex is the chosen provider and has skills, the panel SHALL offer a "Codex skill" choice, with "None" first, showing the start of the chosen skill's description, and SHALL remember the last choice in this browser. Each result SHALL name the skill it was made with.

#### Scenario: Generate with a skill
- **WHEN** a person chooses codex and the skill `blog-covers` and presses Generate
- **THEN** the result is labelled "codex · $blog-covers", and after a reload the choice is still `blog-covers`

#### Scenario: Another provider
- **WHEN** another provider is chosen
- **THEN** the panel offers no skill choice

### Requirement: The prompt starts from the post
When the panel opens with an empty prompt, the composer SHALL fill it from the selected site target's title when there is one and the first sentence of the shared text. Text the person typed in the prompt SHALL NOT be replaced.

#### Scenario: Site article with a title
- **WHEN** a site target has the title "Technically My Father", the text starts "I grew up in a workshop.", and the panel opens
- **THEN** the prompt names that title and that sentence

### Requirement: Progress is shown while generating
While a generation runs, the panel SHALL show a progress bar, the elapsed time and how long the provider usually takes, and SHALL announce the start and the end once to assistive technology. A reload of the composer during a run SHALL resume showing that run.

#### Scenario: Slow CLI provider
- **WHEN** a generation with codex is running
- **THEN** the panel shows elapsed time and says codex usually takes 1 to 2 minutes, and the person can keep editing the post

#### Scenario: Reload during a run
- **WHEN** the composer page is reloaded while a generation runs
- **THEN** the panel opens again and shows the same run until it ends

### Requirement: Keep, try again or discard a generated image
The panel SHALL show each generated image with its size and the buttons Keep, Try again and Discard. Try again SHALL keep earlier results in the panel, up to four. Keep SHALL attach the image to the shared media. Discard SHALL remove it from the panel only.

#### Scenario: Try again keeps the first result
- **WHEN** a person generates an image and presses Try again
- **THEN** both images are shown, each with its own Keep and Discard

### Requirement: A kept image becomes the cover
When a kept image is attached and selected targets have a connector option `cover`, the composer SHALL set each such target's cover to the image, and SHALL also add the image to the first part of a target that has its own content. The Keep button SHALL be named "Keep as cover" when such a target is selected and "Add to post" otherwise.

#### Scenario: Keep as a site cover
- **WHEN** a site target is selected and the person presses "Keep as cover"
- **THEN** the image is in the shared media, the site target's cover is that image, and the target has no cover error

### Requirement: Generate a cover from a site target
A target whose connector takes a cover SHALL show a "Generate cover" button next to its insert buttons, which opens the panel with the Wide shape chosen and the prompt focused.

#### Scenario: Generate cover button
- **WHEN** a person presses "Generate cover" on a site target
- **THEN** the panel opens with Wide chosen

### Requirement: No provider set up
When no image provider is ready, the panel SHALL say so and link to the image generation section of Settings in a new tab, so the post being written is kept.

#### Scenario: Nothing set up
- **WHEN** no provider is ready and the person opens the panel
- **THEN** the panel says no image provider is set up and links to `/settings#images` in a new tab

### Requirement: Generation errors stay in the panel
A failed generation SHALL show its message and hint in the panel as an alert, and the prompt and earlier results SHALL stay.

#### Scenario: Key refused
- **WHEN** a generation fails because the key was refused
- **THEN** the panel shows the error with the hint to replace the key in Settings, and the prompt is unchanged

### Requirement: Image providers are set up in Settings
Settings SHALL have an "Image generation" section listing the four providers with their state: for key providers, a password field to save or replace the key and a Remove button; for command providers, the found path or "not found" and a field for a path. A radio button SHALL choose the default among ready providers. The section SHALL say that only the prompt is sent.

#### Scenario: Save a key
- **WHEN** a person enters a Google key in Settings and saves it
- **THEN** Google shows as ready with a saved key ending in its last four characters, and the key field is empty

#### Scenario: Choose the default
- **WHEN** two providers are ready and the person chooses codex as the default
- **THEN** codex is marked as the default after a reload

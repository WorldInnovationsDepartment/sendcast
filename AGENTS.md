# Working on Sendcast

## Pull requests

Every pull request shows what changed, not only describes it:

- **UI change** (anything a person sees in the web screens or the CLI output): include a GIF demo of the change in use. Save it in `docs/demo/<change-name>.gif` and embed it in the pull request description. Keep it short (around 10–15 s) and under ~3 MB.
- **Logic change** (scheduling, publishing, connectors, storage, the API): include a high-level diagram of the flow that changed, as a Mermaid block in the pull request description. Show the parts involved and how data or control moves between them, not every function.
- A change that is both gets both. A change that is neither (docs, dependencies, CI) needs neither.

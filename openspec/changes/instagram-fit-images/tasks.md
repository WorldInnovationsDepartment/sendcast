# Tasks

## 1. Image fitting

- [x] 1.1 Add the `image` dependency (jpeg, png, gif, webp only) and `src/imagefit.rs`: `Limits`, `FitImages`, `Background`, `Plan`, `geometry`, `fit_file`; verify unit tests: geometry ends inside the ratio range for sizes from 1 px to 9999 px in both modes, pad keeps the whole image, crop keeps the middle, wide images scale to 1440 px, transparency takes the background, `auto` takes the edge colour, a corrupt file gives a reason
- [x] 1.2 Add `Connector::image_fit` (default `None`), call `imagefit::prepare` from the scheduler before building the publish context, and a cache of prepared copies on `App`; verify scheduler tests: padded copy published and original untouched, in-range JPEG sent as is with no copy, a polled target reuses its copy, a corrupt image fails the target with the file name

## 2. Instagram

- [x] 2.1 Add the options `fit_images` and `fit_background`, widen the declared image types, move the type, size and ratio checks into `Core::validate` with their old codes and a hint naming `fit_images`, and refuse bad option values with `bad_option`; verify connector tests
- [x] 2.2 Implement `image_fit` for both Instagram connectors

## 3. Docs and integration

- [x] 3.1 Document the options in `docs/connectors/instagram.md`
- [x] 3.2 Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`; verify all pass

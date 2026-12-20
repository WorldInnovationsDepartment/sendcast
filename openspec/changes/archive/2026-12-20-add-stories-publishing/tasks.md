# Tasks

## 1. Stories

- [x] 1.1 Add the `PostAs` option and `post_as` to the Facebook Page and Instagram options
- [x] 1.2 Instagram: create story containers with `media_type=STORIES`, skip caption, alternative text and first comment; verify tests: one image and one video as a story are created as `STORIES` and published
- [x] 1.3 Facebook Page: photo stories through `photo_stories` and video stories through `video_stories`; verify tests: a photo story is uploaded unpublished, posted as a story and not posted again on retry, and a video story finishes with its post id
- [x] 1.4 Validate stories at validation time; verify tests: stories with the wrong number of files, text, a link, a first comment, the wrong duration or a non-vertical Facebook video are refused
- [x] 1.5 Update `docs/connectors/instagram.md`, `docs/connectors/facebook-page.md` and `docs/connectors/meta.md`
- [ ] 1.6 Record a first real story through each login before the connectors' verification notes change

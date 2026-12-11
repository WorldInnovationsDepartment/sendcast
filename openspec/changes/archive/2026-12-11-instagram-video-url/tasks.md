# Tasks

## 1. Facebook Page video

- [x] 1.1 Create video containers with `video_url` for both logins, record `by_url` on the item, and only upload to rupload for containers saved without it; verify tests: a reel is created once with `video_url`, polled until FINISHED and then published, nothing is sent to rupload, a carousel with a video works, and a container saved for a resumable upload still gets its bytes
- [x] 1.2 Declare video as fetched from a public link on the Facebook Page connector and update its guide text; verify the descriptor test
- [x] 1.3 Update `docs/connectors/instagram.md`

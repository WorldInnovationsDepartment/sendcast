# Sendcast launch video

Remotion project for `brand/launch/sendcast-launch.mp4` (1920x1080) and `brand/launch/sendcast-launch-vertical.mp4` (1080x1920). The app screens are rebuilt from `templates/` and `static/app.css`; fonts are the app's JetBrains Mono; the logo is drawn from the grain positions in `brand/logo/final/`. Sound effects in `public/sfx/` are synthesised with ffmpeg.

```sh
npm i
npx remotion studio                       # preview
npx remotion render SendcastLaunch ../brand/launch/sendcast-launch.mp4 --crf=20
npx remotion render SendcastLaunchVertical ../brand/launch/sendcast-launch-vertical.mp4 --crf=20
```

# Sendcast launch video

Remotion project for `brand/launch/sendcast-launch.mp4` (1920x1080) and `brand/launch/sendcast-launch-vertical.mp4` (1080x1920), 46.452 s at 30 fps. The app screens are rebuilt from `templates/` and `static/app.css`; fonts are the app's JetBrains Mono; the logo is drawn from the grain positions in `brand/logo/final/`. The 34 platform names come from the connector descriptors in `src/connectors/`.

Every cut lands on the music grid in `src/beat.ts`: 124 BPM, 24 bars. The track is `brand/launch/music/sendcast-theme.wav`; `npm run music` copies it into `public/music/` (not tracked). Without it the video renders silent.

```sh
npm i
npm run music                             # copy the soundtrack into public/
npx remotion studio                       # preview
npx remotion render SendcastLaunch ../brand/launch/sendcast-launch.mp4 --codec=h264 --audio-codec=aac --audio-bitrate=192k --crf=20
npx remotion render SendcastLaunchVertical ../brand/launch/sendcast-launch-vertical.mp4 --codec=h264 --audio-codec=aac --audio-bitrate=192k --crf=20
```

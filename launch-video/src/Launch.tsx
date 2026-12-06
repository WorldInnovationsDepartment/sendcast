// The cut, on the music's grid (124 BPM, 24 bars, 1394 frames). Every scene starts on a bar
// downbeat. Only the background grain field moves with the music: it brightens on each kick.
import React from "react";
import { AbsoluteFill, getStaticFiles, interpolate, Sequence, staticFile, useCurrentFrame, useVideoConfig } from "remotion";
import { Audio } from "@remotion/media";
import { C } from "./brand/tokens";
import { bar, BEAT, hit, TOTAL } from "./beat";
import { Hook } from "./scenes/Hook";
import { Memory } from "./scenes/Memory";
import { Drop } from "./scenes/Drop";
import { Wall } from "./scenes/Wall";
import { Channels } from "./scenes/Channels";
import { Schedule } from "./scenes/Schedule";
import { Cta } from "./scenes/Cta";

export const DURATION = TOTAL;
const MUSIC = "music/sendcast-theme.wav";

// The kick plays on every beat from bar 5 to the end of bar 22, except the break on bar 12's
// beats 3–4. The big hits: bars 5, 9, 13 and 23.
const kickOn = (frame: number) => {
  const n = Math.floor(frame / BEAT + 1e-6);
  return n >= 16 && n < 88 && n !== 46 && n !== 47;
};
const BIG = [bar(5), bar(9), bar(13), bar(23)];

const Field: React.FC = () => {
  const frame = useCurrentFrame();
  const { width, height } = useVideoConfig();
  const kick = kickOn(frame) ? hit(frame, 9) : 0;
  const big = Math.max(0, ...BIG.map((b) => (frame >= b ? 1 - (frame - b) / 24 : 0)));
  const pitch = 60;
  const cols = Math.ceil(width / pitch);
  const rows = Math.ceil(height / pitch);
  const op = 0.05 + 0.06 * kick + 0.1 * big;
  return (
    <AbsoluteFill
      style={{
        opacity: op,
        backgroundImage: `linear-gradient(${C.dim}, ${C.dim})`,
        WebkitMaskImage: `radial-gradient(circle at 50% 50%, black 0, black 100%)`,
      }}
    >
      <svg width={width} height={height}>
        <defs>
          <pattern id="grains" width={pitch} height={pitch} patternUnits="userSpaceOnUse">
            <rect x={pitch * 0.35} y={pitch * 0.35} width={pitch * 0.3} height={pitch * 0.3} rx={2} fill={C.sand} />
          </pattern>
        </defs>
        <rect width={cols * pitch} height={rows * pitch} fill="url(#grains)" />
      </svg>
    </AbsoluteFill>
  );
};

// Each scene fades out over its last frames; the next one fades its own content in.
const FadeOut: React.FC<{ len: number; last: boolean; children: React.ReactNode }> = ({ len, last, children }) => {
  const frame = useCurrentFrame();
  const op = last ? 1 : interpolate(frame, [len - 8, len], [1, 0], { extrapolateLeft: "clamp", extrapolateRight: "clamp" });
  return <AbsoluteFill style={{ opacity: op }}>{children}</AbsoluteFill>;
};

const SCENES = [
  { name: "4 GB of RAM?", C: Hook, from: 1, bars: 4 },
  { name: "Memory and the Pi", C: Memory, from: 5, bars: 4 },
  { name: "Logo, one binary", C: Drop, from: 9, bars: 4 },
  { name: "34 platforms", C: Wall, from: 13, bars: 4 },
  { name: "Groups", C: Channels, from: 17, bars: 2 },
  { name: "Calendar", C: Schedule, from: 19, bars: 2 },
  { name: "End card", C: Cta, from: 21, bars: 4 },
] as const;

export const Launch: React.FC = () => {
  const hasMusic = getStaticFiles().some((f) => f.name === MUSIC);
  return (
    <AbsoluteFill style={{ background: C.wafer }}>
      {hasMusic ? <Audio src={staticFile(MUSIC)} volume={1} /> : null}
      <Field />
        {SCENES.map((s) => {
          const start = bar(s.from);
          const end = s.from + s.bars > 24 ? TOTAL : bar(s.from + s.bars);
          const Scene = s.C;
          return (
            <Sequence key={s.name} name={s.name} from={start} durationInFrames={end - start}>
              <FadeOut len={end - start} last={s.from + s.bars > 24}>
                <Scene start={start} />
              </FadeOut>
            </Sequence>
          );
        })}
    </AbsoluteFill>
  );
};

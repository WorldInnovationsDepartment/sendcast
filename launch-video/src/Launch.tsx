// The cut, on the music's grid (124 BPM, 24 bars, 1394 frames). Every scene starts on a bar
// downbeat; the background grain field and a small camera push hit on each kick.
import React from "react";
import { AbsoluteFill, getStaticFiles, Sequence, staticFile, useCurrentFrame, useVideoConfig } from "remotion";
import { Audio } from "@remotion/media";
import { C } from "./brand/tokens";
import { bar, BEAT, hit, sinceBeat, TOTAL } from "./beat";
import { Whip } from "./components/Kinetic";
import { Hook } from "./scenes/Hook";
import { Contrast } from "./scenes/Contrast";
import { Pi } from "./scenes/Pi";
import { Drop } from "./scenes/Drop";
import { Wall } from "./scenes/Wall";
import { Channels } from "./scenes/Channels";
import { Compose } from "./scenes/Composer";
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
  const op = 0.05 + 0.1 * kick + 0.25 * big;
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

const Push: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const frame = useCurrentFrame();
  const kick = kickOn(frame) ? Math.max(0, 1 - sinceBeat(frame) / 8) : 0;
  const big = Math.max(0, ...BIG.map((b) => (frame >= b ? 1 - (frame - b) / 14 : 0)));
  return <AbsoluteFill style={{ scale: String(1 + 0.008 * kick + 0.035 * big) }}>{children}</AbsoluteFill>;
};

// [component, first bar, bars, whip direction]
const SCENES = [
  { name: "Hook: 4 GB?!", C: Hook, from: 1, bars: 4, whip: null },
  { name: "Contrast: grains", C: Contrast, from: 5, bars: 2, whip: "bottom" },
  { name: "Raspberry Pi", C: Pi, from: 7, bars: 2, whip: "right" },
  { name: "Logo drop + one binary", C: Drop, from: 9, bars: 4, whip: null },
  { name: "34 platforms", C: Wall, from: 13, bars: 4, whip: null },
  { name: "Groups to channels", C: Channels, from: 17, bars: 2, whip: "right" },
  { name: "Compose", C: Compose, from: 19, bars: 1, whip: "bottom" },
  { name: "Calendar: sends", C: Schedule, from: 20, bars: 1, whip: "right" },
  { name: "CTA", C: Cta, from: 21, bars: 4, whip: "top" },
] as const;

export const Launch: React.FC = () => {
  const hasMusic = getStaticFiles().some((f) => f.name === MUSIC);
  return (
    <AbsoluteFill style={{ background: C.wafer }}>
      {hasMusic ? <Audio src={staticFile(MUSIC)} volume={1} /> : null}
      <Field />
      <Push>
        {SCENES.map((s) => {
          const start = bar(s.from);
          const end = s.from + s.bars > 24 ? TOTAL : bar(s.from + s.bars);
          const Scene = s.C;
          return (
            <Sequence key={s.name} name={s.name} from={start} durationInFrames={end - start}>
              {s.whip ? (
                <Whip start={start} from={s.whip}>
                  <Scene start={start} />
                </Whip>
              ) : (
                <Scene start={start} />
              )}
            </Sequence>
          );
        })}
      </Push>
    </AbsoluteFill>
  );
};

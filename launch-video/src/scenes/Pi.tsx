import React from "react";
import { AbsoluteFill, Easing, interpolate, Sequence, staticFile, useCurrentFrame } from "remotion";
import { Audio } from "@remotion/media";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";
import { Caption } from "../components/Caption";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const ease = Easing.bezier(0.16, 1, 0.3, 1);

// A small single-board computer drawn in the brand's own terms: the GPIO header is a row of
// grains, and one of them leaves.
const Board: React.FC<{ width: number }> = ({ width }) => {
  const frame = useCurrentFrame();
  const leave = interpolate(frame, [40, 50], [0, 1], { ...clamp, easing: ease });
  const pins = [];
  for (let r = 0; r < 2; r++) {
    for (let c = 0; c < 20; c++) {
      const lead = r === 0 && c === 19;
      pins.push(
        <rect
          key={`${r}-${c}`}
          x={70 + c * 20 + (lead ? 20 * leave : 0)}
          y={22 + r * 20 - (lead ? 20 * leave : 0)}
          width={16}
          height={16}
          rx={1.92}
          fill={lead && leave > 0 ? C.signal : C.sand}
        />,
      );
    }
  }
  return (
    <svg viewBox="0 0 560 380" width={width} height={(width * 380) / 560} style={{ overflow: "visible" }}>
      <rect x={6} y={6} width={540} height={360} rx={24} fill={C.panel} stroke={C.edge} strokeWidth={4} />
      {[
        [34, 34],
        [518, 34],
        [34, 338],
        [518, 338],
      ].map(([x, y], i) => (
        <circle key={i} cx={x} cy={y} r={12} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      ))}
      {pins}
      {/* SoC and memory */}
      <rect x={150} y={130} width={130} height={130} rx={6} fill={C.dim} stroke={C.edge} strokeWidth={3} />
      <rect x={300} y={150} width={60} height={90} rx={4} fill={C.dim} />
      {/* ports on the right edge */}
      <rect x={470} y={90} width={90} height={70} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      <rect x={470} y={180} width={90} height={70} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      <rect x={480} y={270} width={80} height={64} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      {/* power and video along the bottom */}
      <rect x={80} y={340} width={50} height={34} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      <rect x={160} y={340} width={40} height={30} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      <rect x={220} y={340} width={40} height={30} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      {/* activity LED */}
      <rect x={80} y={300} width={10} height={10} rx={1.2} fill={frame % 20 < 10 ? C.sand : C.dim} />
    </svg>
  );
};

const STATS = [
  { at: 50, big: "5.7 MB", small: "idle, measured on the author's Raspberry Pi 4" },
  { at: 62, big: "25.7 MB", small: "CI benchmark peak, publishing a 500 MB video" },
  { at: 74, big: "40 / 96 MB", small: "memory budget, idle / publishing" },
];

export const Pi: React.FC = () => {
  const frame = useCurrentFrame();
  const { v } = useLayout();
  const board = interpolate(frame, [0, 14], [0, 1], { ...clamp, easing: ease });
  const foot = interpolate(frame, [92, 102], [0, 1], clamp);

  return (
    <AbsoluteFill style={{ background: C.wafer }}>
      <Sequence from={40} layout="none"><Audio src={staticFile("sfx/pop.wav")} /></Sequence>
      {STATS.map((s) => (
        <Sequence key={s.at} from={s.at} layout="none"><Audio src={staticFile("sfx/click.wav")} volume={0.7} /></Sequence>
      ))}
      <Caption
        kicker="hardware"
        lines={[
          { at: 0, text: "Runs on a Raspberry Pi." },
          { at: 84, text: "Or that old laptop in a drawer." },
        ]}
      />
      <div
        style={{
          position: "absolute",
          left: v ? 120 : 120,
          top: v ? 600 : 330,
          opacity: board,
          translate: `0 ${(1 - board) * 60}px`,
          rotate: `${(1 - board) * -4}deg`,
        }}
      >
        <Board width={v ? 840 : 760} />
      </div>
      <div style={{ position: "absolute", left: v ? 120 : 1000, top: v ? 1200 : 350, right: v ? 80 : 100, display: "flex", flexDirection: "column", gap: v ? 28 : 34 }}>
        {STATS.map((s) => {
          const p = interpolate(frame, [s.at, s.at + 10], [0, 1], { ...clamp, easing: ease });
          return (
            <div key={s.big} style={{ opacity: p, translate: `${(1 - p) * 40}px 0` }}>
              <div style={{ fontFamily: FONT_MONO, fontWeight: 600, fontSize: v ? 88 : 84, lineHeight: 1, color: C.sand }}>{s.big}</div>
              <div style={{ fontFamily: FONT_BODY, fontSize: v ? 36 : 34, color: C.muted, marginTop: 8 }}>{s.small}</div>
            </div>
          );
        })}
      </div>
      <div
        style={{
          position: "absolute",
          left: v ? 120 : 120,
          bottom: v ? 70 : 60,
          display: "flex",
          gap: 36,
          fontFamily: FONT_MONO,
          fontSize: v ? 32 : 28,
          color: C.muted,
          opacity: foot,
        }}
      >
        <span>sendcast 0.1.0</span>
        <span>up 12 min</span>
        <span>6 MB</span>
      </div>
    </AbsoluteFill>
  );
};

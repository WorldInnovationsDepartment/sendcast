// Bars 7–8: the board slams in on bar 7, the three numbers land on beats 2–4, one header pin
// leaves on bar 8, and the app's footer line closes it.
import React from "react";
import { AbsoluteFill, Easing, interpolate } from "remotion";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";
import { bar, beat } from "../beat";
import { Kicker, punch, useG } from "../components/Kinetic";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const ease = Easing.bezier(0.16, 1, 0.3, 1);

// A small single-board computer drawn in the brand's own terms: the GPIO header is a row of
// grains, and one of them leaves.
const Board: React.FC<{ width: number; g: number }> = ({ width, g }) => {
  const frame = g;
  const leave = interpolate(g, [bar(8), bar(8) + 8], [0, 1], { ...clamp, easing: ease });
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
      <rect x={80} y={300} width={10} height={10} rx={1.2} fill={frame % 14 < 7 ? C.sand : C.dim} />
    </svg>
  );
};

const STATS = [
  { at: beat(25), big: "5.7 MB", small: "idle, measured on the author's Raspberry Pi 4" },
  { at: beat(26), big: "25.7 MB", small: "CI benchmark peak, publishing a 500 MB video" },
  { at: beat(27), big: "40 / 96 MB", small: "memory budget, idle / publishing" },
];

export const Pi: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  const b = punch(g, bar(7), 6);
  const foot = punch(g, beat(30), 4);

  return (
    <AbsoluteFill>
      <Kicker kicker="hardware" start={start} lines={[{ at: bar(7), text: "Runs on a Raspberry Pi." }, { at: bar(8), text: "Or that old laptop." }]} />
      <div style={{ position: "absolute", left: 120, top: v ? 600 : 330, opacity: Math.min(1, b * 2), translate: `0 ${(1 - b) * 200}px`, rotate: `${(1 - b) * -8}deg` }}>
        <Board width={v ? 840 : 760} g={g} />
      </div>
      <div style={{ position: "absolute", left: v ? 120 : 1000, top: v ? 1200 : 350, right: v ? 80 : 100, display: "flex", flexDirection: "column", gap: v ? 28 : 34 }}>
        {STATS.map((s) => {
          const p = punch(g, s.at, 4);
          return (
            <div key={s.big} style={{ opacity: g >= s.at ? 1 : 0, scale: String(1.35 - 0.35 * p), transformOrigin: "0% 50%" }}>
              <div style={{ fontFamily: FONT_MONO, fontWeight: 600, fontSize: v ? 88 : 84, lineHeight: 1, color: C.sand }}>{s.big}</div>
              <div style={{ fontFamily: FONT_BODY, fontSize: v ? 36 : 34, color: C.muted, marginTop: 8 }}>{s.small}</div>
            </div>
          );
        })}
      </div>
      <div style={{ position: "absolute", left: 120, bottom: v ? 70 : 60, display: "flex", gap: 36, fontFamily: FONT_MONO, fontSize: v ? 32 : 28, color: C.muted, opacity: Math.min(1, foot) }}>
        <span>sendcast 0.1.0</span>
        <span>up 12 min</span>
        <span>6 MB</span>
      </div>
    </AbsoluteFill>
  );
};

// Bars 5–8. Bars 5–6: those 2–4 GB as a grid of grains, one grain = 10 MB, filling calmly row
// by row. Bars 7–8: Sendcast's 5.7 MB idle, and where that lets it run.
import React from "react";
import { AbsoluteFill, Easing, interpolate } from "remotion";
import { C, FONT_MONO, useLayout } from "../brand/tokens";
import { bar } from "../beat";
import { ease, enter, Headline, useG } from "../components/Kinetic";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

// A small single-board computer in the brand's own terms: the GPIO header is a row of grains,
// and one of them leaves.
const Board: React.FC<{ width: number; g: number }> = ({ width, g }) => {
  const leave = interpolate(g, [bar(8), bar(8) + 12], [0, 1], { ...clamp, easing: Easing.bezier(0.16, 1, 0.3, 1) });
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
      <rect x={150} y={130} width={130} height={130} rx={6} fill={C.dim} stroke={C.edge} strokeWidth={3} />
      <rect x={300} y={150} width={60} height={90} rx={4} fill={C.dim} />
      <rect x={470} y={90} width={90} height={70} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      <rect x={470} y={180} width={90} height={70} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      <rect x={480} y={270} width={80} height={64} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      <rect x={80} y={340} width={50} height={34} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      <rect x={160} y={340} width={40} height={30} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      <rect x={220} y={340} width={40} height={30} rx={4} fill={C.wafer} stroke={C.edge} strokeWidth={3} />
      <rect x={80} y={300} width={10} height={10} rx={1.2} fill={g % 29 < 15 ? C.sand : C.dim} />
    </svg>
  );
};

export const Memory: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v, W } = useLayout();
  const cols = v ? 20 : 25;
  const rows = 400 / cols;
  const pitch = v ? 42 : 40;
  const grain = v ? 34 : 32;
  const gridW = cols * pitch - (pitch - grain);
  const left = W / 2 - gridW / 2;
  const top = v ? 560 : 230;
  const gridOut = 1 - ease(g, bar(7) - 10, 10);
  const pi = bar(7) + 4;
  const legend = enter(g, bar(5) + 30);

  const grains = [];
  for (let i = 0; i < 400; i++) {
    const r = Math.floor(i / cols);
    const c = i % cols;
    const p = ease(g, bar(5) + 4 + (r / rows) * 44, 14);
    const solid = i < 200; // 2 GB solid, up to 4 GB hollow
    grains.push(
      <i
        key={i}
        style={{
          position: "absolute",
          left: c * pitch,
          top: r * pitch,
          width: grain,
          height: grain,
          borderRadius: grain * 0.12,
          background: solid ? C.bad : "transparent",
          boxShadow: solid ? "none" : `inset 0 0 0 ${v ? 3 : 2}px ${C.bad}`,
          opacity: p * (solid ? 0.85 : 0.7),
        }}
      />,
    );
  }

  return (
    <AbsoluteFill>
      <Headline
        start={start}
        lines={[
          {
            at: bar(7),
            text: (
              <>
                Sendcast: 5.7 MB idle.
                <div style={{ marginTop: v ? 24 : 16, fontSize: "0.62em", lineHeight: 1.2, color: C.muted }}>Runs on a Raspberry Pi. Or your Mac, unnoticed.</div>
              </>
            ),
          },
        ]}
      />
      {g < bar(7) ? (
        <>
          <div style={{ position: "absolute", left, top: top - (v ? 80 : 66), fontFamily: FONT_MONO, fontWeight: 600, fontSize: v ? 52 : 44, color: C.bad, ...enter(g, bar(5) + 4), opacity: Number(enter(g, bar(5) + 4).opacity) * gridOut }}>2–4 GB</div>
          <div style={{ position: "absolute", left, top, width: gridW, height: rows * pitch, opacity: gridOut }}>{grains}</div>
          <div style={{ position: "absolute", left, top: top + rows * pitch + (v ? 30 : 24), fontFamily: FONT_MONO, fontSize: v ? 34 : 28, color: C.muted, ...legend, opacity: Number(legend.opacity) * gridOut }}>
            1 grain = 10 MB
          </div>
        </>
      ) : (
        <>
          <div style={{ position: "absolute", left: 0, right: 0, top: v ? 640 : 350, display: "flex", flexDirection: "column", alignItems: "center", gap: v ? 60 : 50, ...enter(g, pi, Infinity, 14) }}>
            <Board width={v ? 820 : 600} g={g} />
            <div style={{ fontFamily: FONT_MONO, fontSize: v ? 34 : 30, color: C.muted, textAlign: "center", padding: "0 80px" }}>Idle memory, measured on a Raspberry Pi 4.</div>
          </div>
        </>
      )}
    </AbsoluteFill>
  );
};

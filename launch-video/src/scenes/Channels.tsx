// Bars 17–18: two groups. One click on a group lights its channels, and each channel's grain
// leaves. Personal brand on bar 17, Music on bar 18. State changes fade; nothing pops.
import React from "react";
import { AbsoluteFill, interpolate } from "remotion";
import { C, FONT_BODY, useLayout } from "../brand/tokens";
import { bar, beat } from "../beat";
import { ease, enter, Headline, useG } from "../components/Kinetic";
import { MUSIC, PERSONAL } from "../screens/platforms";

const mix = (a: string, b: string, t: number) => {
  const p = (h: string) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
  const [x, y] = [p(a), p(b)];
  return `rgb(${x.map((v, i) => Math.round(v + (y[i] - v) * t)).join(",")})`;
};

const Lane: React.FC<{ g: number; group: { name: string; members: string[] }; appear: number; click: number; v: boolean }> = ({ g, group, appear, click, v }) => {
  const fs = v ? 40 : 40;
  const pressed = ease(g, click, 8);
  return (
    <div style={{ display: "flex", flexDirection: v ? "column" : "row", alignItems: v ? "flex-start" : "center", gap: v ? 30 : 44, ...enter(g, appear, Infinity, 14) }}>
      <span
        style={{
          flex: "none",
          padding: `${fs * 0.42}px ${fs * 0.7}px`,
          border: `2px dashed ${mix(C.edge, C.sand, pressed)}`,
          borderRadius: 3,
          background: pressed > 0 ? `rgba(232,220,194,${pressed})` : "transparent",
          color: mix(C.sand, C.wafer, pressed),
          fontFamily: FONT_BODY,
          fontWeight: 600,
          fontSize: fs * 1.15,
          whiteSpace: "nowrap",
        }}
      >
        {group.name}
      </span>
      {!v ? <span style={{ flex: "none", width: 60, height: 2, background: mix(C.dim, C.sand, pressed) }} /> : null}
      <div style={{ display: "flex", flexWrap: "wrap", gap: 16 }}>
        {group.members.map((m, i) => {
          const lit = ease(g, click + 6 + 4 * i, 10);
          const leaveAt = click + beat(1) + 4 * i;
          const leave = interpolate(g, [leaveAt + 6, leaveAt + 18], [0, 1], { extrapolateLeft: "clamp", extrapolateRight: "clamp" });
          const t = ease(g, leaveAt, 12);
          const gs = fs * 0.34;
          return (
            <span
              key={m}
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: fs * 0.42,
                padding: `${fs * 0.34}px ${fs * 0.55}px ${fs * 0.34}px ${fs * 0.42}px`,
                border: `2px solid ${mix(C.dim, C.sand, lit)}`,
                borderRadius: 3,
                color: C.sand,
                fontFamily: FONT_BODY,
                fontSize: fs,
                lineHeight: 1,
                whiteSpace: "nowrap",
              }}
            >
              <span style={{ position: "relative", width: gs, height: gs, display: "block", flex: "none" }}>
                <i style={{ position: "absolute", inset: 0, borderRadius: 2, background: mix(C.edge, C.sand, lit), display: "block" }} />
                {g >= leaveAt && leave < 1 ? (
                  <i style={{ position: "absolute", inset: 0, borderRadius: 2, background: C.signal, opacity: 1 - leave, translate: `${gs * 1.25 * t}px ${-gs * 1.25 * t}px`, display: "block" }} />
                ) : null}
              </span>
              {m}
            </span>
          );
        })}
      </div>
    </div>
  );
};

export const Channels: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  return (
    <AbsoluteFill>
      <Headline start={start} lines={[{ at: bar(17), text: "Group your accounts." }]} />
      <div style={{ position: "absolute", left: v ? 80 : 120, right: v ? 60 : 100, top: v ? 520 : 360, display: "flex", flexDirection: "column", gap: v ? 110 : 110 }}>
        <Lane g={g} v={v} group={PERSONAL} appear={bar(17) + 6} click={beat(65)} />
        <Lane g={g} v={v} group={MUSIC} appear={bar(17) + 14} click={beat(69)} />
      </div>
    </AbsoluteFill>
  );
};

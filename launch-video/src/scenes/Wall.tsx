// Bars 13–16: the 34 connector names fade in calmly in reading order over two bars while the
// count climbs to 34, then the wall holds for two bars.
import React from "react";
import { AbsoluteFill } from "remotion";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";
import { bar } from "../beat";
import { enter, useG } from "../components/Kinetic";
import { PLATFORMS } from "../screens/platforms";

const appearAt = (i: number) => bar(13) + 6 + Math.round((i * (bar(15) - bar(13) - 20)) / PLATFORMS.length);

export const Wall: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  const shown = PLATFORMS.filter((_, i) => g >= appearAt(i)).length;
  const fs = v ? 44 : 38;

  return (
    <AbsoluteFill>
      <div style={{ position: "absolute", left: v ? 80 : 120, top: v ? 190 : 90, display: "flex", alignItems: "baseline", gap: v ? 26 : 28, color: C.sand, ...enter(g, bar(13), Infinity, 10) }}>
        <span style={{ fontFamily: FONT_MONO, fontWeight: 600, fontSize: v ? 110 : 104, lineHeight: 1, letterSpacing: "-0.04em", minWidth: "1.2em", textAlign: "right", fontVariantNumeric: "tabular-nums" }}>{shown}</span>
        <span style={{ fontFamily: FONT_BODY, fontWeight: 600, fontSize: v ? 96 : 92, letterSpacing: "-0.025em" }}>platforms</span>
      </div>
      <div
        style={{
          position: "absolute",
          left: v ? 60 : 110,
          right: v ? 60 : 110,
          top: v ? 440 : 280,
          display: "flex",
          flexWrap: "wrap",
          justifyContent: "center",
          alignContent: "flex-start",
          gap: v ? "22px 16px" : "18px 16px",
        }}
      >
        {PLATFORMS.map((name, i) => (
          <span key={name} style={{ display: "inline-block", ...enter(g, appearAt(i), Infinity, 14) }}>
            <Chip name={name} fs={fs} />
          </span>
        ))}
      </div>
    </AbsoluteFill>
  );
};

// A composer chip at video size: one grain, the platform's display name.
export const Chip: React.FC<{ name: string; fs: number; on?: boolean }> = ({ name, fs, on }) => (
  <span
    style={{
      display: "inline-flex",
      alignItems: "center",
      gap: fs * 0.4,
      padding: `${fs * 0.34}px ${fs * 0.55}px ${fs * 0.34}px ${fs * 0.42}px`,
      border: `2px solid ${on ? C.sand : C.dim}`,
      borderRadius: 3,
      background: C.wafer,
      color: C.sand,
      fontFamily: FONT_BODY,
      fontSize: fs,
      lineHeight: 1,
      whiteSpace: "nowrap",
    }}
  >
    <i style={{ width: fs * 0.32, height: fs * 0.32, borderRadius: 2, background: C.sand, display: "block", flex: "none" }} />
    {name}
  </span>
);

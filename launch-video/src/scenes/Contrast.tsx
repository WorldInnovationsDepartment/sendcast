// Bars 5–6: one grain = 10 MB. 2–4 GB floods in on bar 5 (200 solid grains, 200 hollow for
// "up to"); Sendcast's 25.7 MB benchmark peak (two grains and 57% of a third) pops on bar 6.
import React from "react";
import { AbsoluteFill, interpolate } from "remotion";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";
import { bar, beat } from "../beat";
import { Kicker, punch, useG } from "../components/Kinetic";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const FILL_AT = bar(5) + 2;
const SC = [beat(20), beat(20.5), beat(21)];
const SC_FILL = [1, 1, 0.57];

export const Contrast: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  const cols = v ? 20 : 40;
  const pitch = v ? 42 : 34;
  const grain = v ? 34 : 27;
  const gridW = cols * pitch - (pitch - grain);
  const left = (v ? 1080 : 1920) / 2 - gridW / 2;
  const top = v ? 640 : 350;
  const gridH = (400 / cols) * pitch;
  const dim = interpolate(g, [beat(19), beat(19) + 6], [1, 0.25], clamp);

  const grains = [];
  for (let i = 0; i < 400; i++) {
    const r = Math.floor(i / cols);
    const c = i % cols;
    const at = FILL_AT + (i / 400) * 22;
    const p = interpolate(g, [at, at + 2], [0, 1], clamp);
    const solid = i < 200;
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
          opacity: p * (solid ? 0.9 : 0.75),
        }}
      />,
    );
  }
  const label = punch(g, SC[2] + 3, 5);
  const foot = punch(g, beat(22), 5);

  return (
    <AbsoluteFill>
      <Kicker kicker="same job" start={start} lines={[{ at: bar(5), text: "Typical scheduler: 2–4 GB." }, { at: bar(6), text: "Sendcast: tens of MB." }]} />
      <div style={{ position: "absolute", left, top: top - (v ? 70 : 56), width: gridW, display: "flex", justifyContent: "space-between", fontFamily: FONT_MONO, fontSize: v ? 42 : 34, color: C.bad, opacity: Math.max(dim, 0.5) }}>
        <span>Typical scheduler</span>
        <span>2–4 GB</span>
      </div>
      <div style={{ position: "absolute", left, top, width: gridW, height: gridH, opacity: dim }}>{grains}</div>
      <div style={{ position: "absolute", left, top: top + gridH + (v ? 50 : 34), width: gridW, display: "flex", alignItems: "center", gap: v ? 28 : 24 }}>
        <div style={{ display: "flex", gap: pitch - grain }}>
          {SC.map((at, i) => {
            const p = punch(g, at, 4);
            return (
              <i key={i} style={{ position: "relative", width: grain, height: grain, borderRadius: grain * 0.12, background: C.dim, display: "block", overflow: "hidden", opacity: g >= at ? 1 : 0, scale: String(2 - p) }}>
                <i style={{ position: "absolute", left: 0, top: 0, bottom: 0, width: `${SC_FILL[i] * 100}%`, background: C.sand, display: "block" }} />
              </i>
            );
          })}
        </div>
        <div style={{ fontFamily: FONT_MONO, fontSize: v ? 46 : 52, color: C.sand, opacity: g >= SC[2] + 3 ? 1 : 0, scale: String(1.3 - 0.3 * label), transformOrigin: "0% 50%", whiteSpace: "nowrap" }}>
          Sendcast <b style={{ fontWeight: 600 }}>25.7 MB</b> peak
        </div>
      </div>
      <div style={{ position: "absolute", left, width: gridW, top: top + gridH + (v ? 190 : 120), fontFamily: FONT_BODY, fontSize: v ? 40 : 32, lineHeight: 1.35, color: C.muted, opacity: Math.min(1, foot) }}>
        <span style={{ fontFamily: FONT_MONO, color: C.sand }}>1 grain = 10 MB.</span> Sendcast's CI benchmark peak, publishing a 500 MB video.
      </div>
    </AbsoluteFill>
  );
};

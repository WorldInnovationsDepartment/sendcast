// Bars 9–12: the logo drops on bar 9's downbeat in a burst of grains, the leaving grain leaves
// on beat 3; the tagline on bar 10; "One Rust binary." and its three parts on bar 11; bar 12
// says "No other services." and winds up through the break into the platform wall.
import React from "react";
import { AbsoluteFill } from "remotion";
import { C, FONT_MONO, useLayout } from "../brand/tokens";
import { bar, beat, hit } from "../beat";
import { Logo } from "../components/Logo";
import { Burst, punch, useG, Words } from "../components/Kinetic";

const PARTS = ["web screens", "SQLite", "scheduler"];

export const Drop: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();

  if (g < bar(11)) {
    const pulse = g < bar(10) ? 1 + 0.05 * hit(g, 7) : 1;
    return (
      <AbsoluteFill style={{ alignItems: "center", justifyContent: "center" }}>
        <Burst start={start} at={bar(9)} x="50%" y="45%" count={44} spread={v ? 620 : 900} size={v ? 26 : 22} />
        <div style={{ scale: String(pulse), translate: `0 ${v ? -80 : -40}px` }}>
          <Logo kind={v ? "stacked" : "wordmark"} width={v ? 700 : 1240} assembleAt={0} spread={5} dur={6} leaveAfter={beat(34) - bar(9)} />
        </div>
        <div style={{ position: "absolute", left: 80, right: 80, top: v ? 1280 : 700 }}>
          <Words
            start={start}
            size={v ? 80 : 76}
            words={[
              { at: bar(10), text: "Self-hosted" },
              { at: beat(37), text: "social" },
              { at: beat(37), text: "scheduler." },
            ]}
          />
        </div>
      </AbsoluteFill>
    );
  }

  if (g < beat(46)) {
    const box = punch(g, beat(41) - 2, 4);
    return (
      <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", padding: 80 }}>
        <Words
          start={start}
          size={v ? 120 : 150}
          words={g < bar(12) ? [{ at: bar(11), text: "One" }, { at: bar(11), text: "Rust" }, { at: bar(11), text: "binary." }] : [{ at: bar(12), text: "No" }, { at: bar(12), text: "other" }, { at: beat(45), text: "services." }]}
        />
        <div
          style={{
            marginTop: v ? 70 : 60,
            display: "flex",
            flexDirection: v ? "column" : "row",
            alignItems: "center",
            gap: v ? 22 : 26,
            padding: v ? "34px 46px" : "26px 34px",
            border: `2px dashed ${C.edge}`,
            borderRadius: 4,
            opacity: Math.min(1, box * 2),
            position: "relative",
          }}
        >
          <span style={{ position: "absolute", top: v ? -30 : -24, left: 24, padding: "0 10px", background: C.wafer, fontFamily: FONT_MONO, fontSize: v ? 34 : 28, color: C.muted }}>$ sendcast serve</span>
          {PARTS.map((p, i) => {
            const at = beat(41 + i);
            const t = punch(g, at, 4);
            return (
              <span key={p} style={{ fontFamily: FONT_MONO, fontSize: v ? 56 : 48, color: C.wafer, background: C.sand, padding: v ? "12px 30px" : "10px 26px", borderRadius: 2, opacity: g >= at ? 1 : 0, scale: String(1.5 - 0.5 * t) }}>
                {p}
              </span>
            );
          })}
        </div>
      </AbsoluteFill>
    );
  }

  // Bar 12 beats 3–4, the break: the wind-up. Grains on the last eighths, growing.
  const grow = 1 + (g - beat(46)) / 60;
  return (
    <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", scale: String(grow) }}>
      <Words start={start} size={v ? 120 : 140} words={[{ at: beat(46), text: "And" }, { at: beat(46), text: "it" }, { at: beat(46.5), text: "posts" }, { at: beat(46.5), text: "to" }]} />
      <div style={{ display: "flex", gap: v ? 22 : 26, marginTop: 50 }}>
        {[47, 47.5, 47.75].map((n) => {
          const p = punch(g, beat(n), 3);
          return <i key={n} style={{ width: v ? 44 : 48, height: v ? 44 : 48, borderRadius: 5, background: C.sand, display: "block", opacity: g >= beat(n) ? 1 : 0, scale: String(1.6 - 0.6 * p) }} />;
        })}
      </div>
    </AbsoluteFill>
  );
};

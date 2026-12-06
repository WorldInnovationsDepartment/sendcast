// Fast, beat-cut text and entrances. Frames here are global (the music grid), so each scene
// passes its own start and every hit lands on beat() / bar() frames.
import React from "react";
import { AbsoluteFill, Easing, interpolate, random, useCurrentFrame } from "remotion";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const snap = Easing.bezier(0.16, 1, 0.3, 1); // smooth settle, no cartoon overshoot

// The scene's global frame.
export const useG = (start: number) => useCurrentFrame() + start;

// A punch: 0 before `at`, overshoots to 1 within `len` frames.
export const punch = (g: number, at: number, len = 5) => interpolate(g, [at, at + len], [0, 1], { ...clamp, easing: snap });

// Whip in: the scene arrives sideways with a short blur.
export const Whip: React.FC<{ start: number; from?: "right" | "left" | "bottom" | "top"; children: React.ReactNode; len?: number }> = ({ start, from = "right", children, len = 6 }) => {
  const g = useG(start);
  const t = interpolate(g, [start, start + len], [1, 0], { ...clamp, easing: Easing.bezier(0.16, 1, 0.3, 1) });
  const d = { right: [1, 0], left: [-1, 0], bottom: [0, 1], top: [0, -1] }[from];
  return (
    <AbsoluteFill style={{ translate: `${d[0] * t * 60}% ${d[1] * t * 60}%`, filter: t > 0.02 ? `blur(${t * 24}px)` : undefined }}>{children}</AbsoluteFill>
  );
};

// A scene caption: mono kicker with its grain, then lines that swap at their frames with a punch.
export const Kicker: React.FC<{ kicker: string; start: number; lines: { at: number; text: React.ReactNode }[]; size?: number }> = ({ kicker, start, lines, size }) => {
  const g = useG(start);
  const { v } = useLayout();
  const fs = size ?? (v ? 84 : 80);
  const k = punch(g, start, 5);
  return (
    <AbsoluteFill style={{ pointerEvents: "none" }}>
      <div style={{ position: "absolute", left: v ? 80 : 120, right: v ? 80 : 120, top: v ? 150 : 60 }}>
        <div style={{ display: "flex", alignItems: "center", gap: 14, fontFamily: FONT_MONO, fontSize: v ? 38 : 30, color: C.muted, opacity: Math.min(1, k) }}>
          <i style={{ width: v ? 16 : 14, height: v ? 16 : 14, borderRadius: 2, background: C.sand, display: "block" }} />
          {kicker}
        </div>
        <div style={{ position: "relative", marginTop: v ? 22 : 12 }}>
          {lines.map((l, i) => {
            const next = lines[i + 1]?.at ?? Infinity;
            if (g < l.at || g >= next) return null;
            const p = punch(g, l.at, 5);
            return (
              <div
                key={i}
                style={{
                  fontFamily: FONT_BODY,
                  fontWeight: 600,
                  fontSize: fs,
                  lineHeight: 1.06,
                  letterSpacing: "-0.025em",
                  color: C.sand,
                  opacity: Math.min(1, p * 1.5),
                  scale: String(1.18 - 0.18 * p),
                  transformOrigin: "0% 50%",
                  textWrap: "balance",
                }}
              >
                {l.text}
              </div>
            );
          })}
        </div>
      </div>
    </AbsoluteFill>
  );
};

// Big centred words that land one per hit.
export const Words: React.FC<{ start: number; words: { at: number; text: React.ReactNode; color?: string }[]; size: number; gap?: number; style?: React.CSSProperties; font?: "body" | "mono" }> = ({
  start,
  words,
  size,
  gap = 0.3,
  style,
  font = "body",
}) => {
  const g = useG(start);
  return (
    <div style={{ display: "flex", flexWrap: "wrap", justifyContent: "center", alignItems: "baseline", columnGap: `${gap}em`, fontSize: size, fontFamily: font === "body" ? FONT_BODY : FONT_MONO, fontWeight: 600, letterSpacing: "-0.03em", lineHeight: 1.05, color: C.sand, ...style }}>
      {words.map((w, i) => {
        const p = punch(g, w.at, 4);
        return (
          <span key={i} style={{ display: "inline-block", opacity: g >= w.at ? 1 : 0, scale: String(1.25 - 0.25 * p), color: w.color, filter: p < 0.6 ? `blur(${(0.6 - p) * 14}px)` : undefined }}>
            {w.text}
          </span>
        );
      })}
    </div>
  );
};

// A burst of grains thrown out from a point on a hit (the logo drop, the wall).
export const Burst: React.FC<{ start: number; at: number; x: string; y: string; count?: number; spread?: number; size?: number }> = ({ start, at, x, y, count = 28, spread = 520, size = 18 }) => {
  const g = useG(start);
  const t = (g - at) / 20;
  if (t < 0 || t > 1) return null;
  const e = 1 - Math.pow(1 - t, 3);
  return (
    <div style={{ position: "absolute", left: x, top: y, width: 0, height: 0, pointerEvents: "none" }}>
      {Array.from({ length: count }).map((_, i) => {
        const a = random(`a${at}-${i}`) * Math.PI * 2;
        const r = spread * (0.35 + 0.65 * random(`r${at}-${i}`)) * e;
        const s = size * (0.5 + random(`s${at}-${i}`) * 0.8);
        return (
          <i
            key={i}
            style={{ position: "absolute", left: Math.cos(a) * r - s / 2, top: Math.sin(a) * r - s / 2, width: s, height: s, borderRadius: s * 0.12, background: C.sand, opacity: 1 - t, display: "block" }}
          />
        );
      })}
    </div>
  );
};

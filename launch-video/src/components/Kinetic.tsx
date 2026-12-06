// Calm motion on the music grid. Text and UI only ever fade in with a short ease-out slide and
// hold; nothing bounces, punches or shakes. Frames are global, so each scene passes its start.
import React from "react";
import { Easing, interpolate, useCurrentFrame } from "remotion";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
export const easeOut = Easing.bezier(0.16, 1, 0.3, 1); // --ease-out, no overshoot

// The scene's global frame.
export const useG = (start: number) => useCurrentFrame() + start;

// 0 → 1 over `len` frames from `at`, eased out.
export const ease = (g: number, at: number, len = 12) => interpolate(g, [at, at + len], [0, 1], { ...clamp, easing: easeOut });

// A fade in with a 10 px rise, and an optional fade out before `until`.
export const enter = (g: number, at: number, until = Infinity, len = 12): React.CSSProperties => {
  const p = ease(g, at, len);
  const out = Number.isFinite(until) ? interpolate(g, [until - 8, until], [1, 0], clamp) : 1;
  return { opacity: p * out, translate: `0 ${(1 - p) * 10}px` };
};

// The one headline of a screen, top left. Lines swap at their frames: the old one fades out,
// the new one fades in.
export const Headline: React.FC<{ start: number; lines: { at: number; text: React.ReactNode }[] }> = ({ start, lines }) => {
  const g = useG(start);
  const { v } = useLayout();
  return (
    <div style={{ position: "absolute", left: v ? 80 : 120, right: v ? 80 : 120, top: v ? 190 : 90 }}>
      {lines.map((l, i) => {
        const next = lines[i + 1]?.at ?? Infinity;
        if (g < l.at || g >= next) return null;
        return (
          <div
            key={i}
            style={{
              position: "absolute",
              left: 0,
              right: 0,
              fontFamily: FONT_BODY,
              fontWeight: 600,
              fontSize: v ? 96 : 92,
              lineHeight: 1.08,
              letterSpacing: "-0.025em",
              color: C.sand,
              textWrap: "balance",
              ...enter(g, l.at, next),
            }}
          >
            {l.text}
          </div>
        );
      })}
    </div>
  );
};

// One small muted footnote, bottom left.
export const Footnote: React.FC<{ start: number; at: number; children: React.ReactNode }> = ({ start, at, children }) => {
  const g = useG(start);
  const { v } = useLayout();
  return (
    <div style={{ position: "absolute", left: v ? 80 : 120, right: v ? 80 : 120, bottom: v ? 150 : 70, fontFamily: FONT_MONO, fontSize: v ? 32 : 28, color: C.muted, ...enter(g, at) }}>{children}</div>
  );
};

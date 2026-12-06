import React from "react";
import { AbsoluteFill, Easing, interpolate, useCurrentFrame } from "remotion";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

// A scene's headline: a small mono kicker led by one grain, then the line in the display face.
// Several `lines` swap in place at their `at` frames.
export const Caption: React.FC<{ kicker: string; lines: { at: number; text: React.ReactNode }[]; outAt?: number }> = ({ kicker, lines, outAt }) => {
  const frame = useCurrentFrame();
  const { v } = useLayout();
  const size = v ? 84 : 76;
  const k = interpolate(frame, [0, 8], [0, 1], { ...clamp, easing: Easing.bezier(0.16, 1, 0.3, 1) });
  return (
    <AbsoluteFill style={{ pointerEvents: "none" }}>
      <div style={{ position: "absolute", left: v ? 80 : 120, right: v ? 80 : 120, top: v ? 150 : 64 }}>
        <div style={{ display: "flex", alignItems: "center", gap: 14, fontFamily: FONT_MONO, fontSize: v ? 38 : 30, color: C.muted, opacity: k, translate: `${(1 - k) * -20}px 0` }}>
          <i style={{ width: v ? 16 : 14, height: v ? 16 : 14, borderRadius: 2, background: C.sand, display: "block" }} />
          {kicker}
        </div>
        <div style={{ position: "relative", marginTop: v ? 22 : 14 }}>
          {lines.map((l, i) => {
            const next = lines[i + 1]?.at ?? outAt ?? Infinity;
            const inP = interpolate(frame, [l.at, l.at + 9], [0, 1], { ...clamp, easing: Easing.bezier(0.16, 1, 0.3, 1) });
            const outP = Number.isFinite(next) ? interpolate(frame, [next - 5, next], [0, 1], clamp) : 0;
            if (frame < l.at || frame > next) return null;
            return (
              <div
                key={i}
                style={{
                  position: i === 0 ? "relative" : "absolute",
                  top: 0,
                  left: 0,
                  right: 0,
                  fontFamily: FONT_BODY,
                  fontWeight: 600,
                  fontSize: size,
                  lineHeight: 1.08,
                  letterSpacing: "-0.02em",
                  color: C.sand,
                  opacity: inP * (1 - outP),
                  translate: `0 ${(1 - inP) * 30 - outP * 20}px`,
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

// Where the app window sits under the caption, per format.
export const useStage = () => {
  const { v } = useLayout();
  return v
    ? { left: 50, top: 600, width: 980, height: 1400, logicalWidth: 700 }
    : { left: 160, top: 270, width: 1600, height: 860, logicalWidth: 1080 };
};

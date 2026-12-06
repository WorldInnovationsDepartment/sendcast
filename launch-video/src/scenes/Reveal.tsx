import React from "react";
import { AbsoluteFill, Easing, interpolate, Sequence, staticFile, useCurrentFrame } from "remotion";
import { Audio } from "@remotion/media";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";
import { Logo } from "../components/Logo";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const ease = Easing.bezier(0.16, 1, 0.3, 1);

const PARTS = ["web screens", "SQLite", "scheduler"];

export const Reveal: React.FC = () => {
  const frame = useCurrentFrame();
  const { v } = useLayout();
  const line = interpolate(frame, [50, 60], [0, 1], { ...clamp, easing: ease });
  const box = interpolate(frame, [60, 70], [0, 1], { ...clamp, easing: ease });
  const tail = interpolate(frame, [92, 102], [0, 1], { ...clamp, easing: ease });
  const lift = interpolate(frame, [44, 58], [0, 1], { ...clamp, easing: ease });

  return (
    <AbsoluteFill style={{ background: C.wafer, alignItems: "center", justifyContent: "center" }}>
      <Sequence from={0} layout="none"><Audio src={staticFile("sfx/whoosh.wav")} /></Sequence>
      <Sequence from={30} layout="none"><Audio src={staticFile("sfx/pop.wav")} /></Sequence>
      {PARTS.map((_, i) => (
        <Sequence key={i} from={64 + i * 7} layout="none"><Audio src={staticFile("sfx/click.wav")} volume={0.7} /></Sequence>
      ))}

      <div style={{ display: "flex", flexDirection: "column", alignItems: "center", translate: `0 ${lift * (v ? -120 : -60)}px` }}>
        <Logo kind={v ? "stacked" : "wordmark"} width={v ? 640 : 1100} assembleAt={0} />
        <div style={{ height: v ? 110 : 70 }} />
        <div style={{ fontFamily: FONT_BODY, fontWeight: 600, fontSize: v ? 92 : 84, letterSpacing: "-0.02em", color: C.sand, opacity: line, translate: `0 ${(1 - line) * 30}px` }}>
          One Rust binary.
        </div>
        <div
          style={{
            marginTop: v ? 50 : 40,
            display: "flex",
            flexDirection: v ? "column" : "row",
            alignItems: "center",
            gap: v ? 22 : 26,
            padding: v ? "34px 46px" : "24px 32px",
            border: `2px dashed ${C.edge}`,
            borderRadius: 4,
            opacity: box,
            position: "relative",
          }}
        >
          <span style={{ position: "absolute", top: v ? -30 : -24, left: 24, padding: "0 10px", background: C.wafer, fontFamily: FONT_MONO, fontSize: v ? 34 : 28, color: C.muted }}>
            $ sendcast serve
          </span>
          {PARTS.map((p, i) => {
            const t = interpolate(frame, [64 + i * 7, 72 + i * 7], [0, 1], { ...clamp, easing: Easing.bezier(0.2, 0.9, 0.3, 1.4) });
            return (
              <span
                key={p}
                style={{
                  fontFamily: FONT_MONO,
                  fontSize: v ? 52 : 44,
                  color: C.wafer,
                  background: C.sand,
                  padding: v ? "12px 30px" : "10px 26px",
                  borderRadius: 2,
                  opacity: t,
                  scale: String(0.6 + 0.4 * t),
                }}
              >
                {p}
              </span>
            );
          })}
        </div>
        <div style={{ marginTop: v ? 50 : 36, fontFamily: FONT_BODY, fontSize: v ? 50 : 42, color: C.muted, opacity: tail }}>No other services.</div>
      </div>
    </AbsoluteFill>
  );
};

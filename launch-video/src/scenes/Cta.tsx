import React from "react";
import { AbsoluteFill, Easing, interpolate, Sequence, staticFile, useCurrentFrame } from "remotion";
import { Audio } from "@remotion/media";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";
import { Logo } from "../components/Logo";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const ease = Easing.bezier(0.16, 1, 0.3, 1);

export const Cta: React.FC = () => {
  const frame = useCurrentFrame();
  const { v } = useLayout();
  const head = interpolate(frame, [26, 36], [0, 1], { ...clamp, easing: ease });
  const url = interpolate(frame, [40, 50], [0, 1], { ...clamp, easing: ease });
  const meta = interpolate(frame, [56, 66], [0, 1], clamp);
  const caret = Math.floor(frame / 10) % 2 === 0;

  return (
    <AbsoluteFill style={{ background: C.wafer, alignItems: "center", justifyContent: "center", padding: v ? 80 : 120 }}>
      <Sequence from={0} layout="none"><Audio src={staticFile("sfx/whoosh.wav")} /></Sequence>
      <Sequence from={30} layout="none"><Audio src={staticFile("sfx/pop.wav")} /></Sequence>
      <Sequence from={40} layout="none"><Audio src={staticFile("sfx/ding.wav")} volume={0.6} /></Sequence>
      <Logo kind={v ? "stacked" : "wordmark"} width={v ? 520 : 760} assembleAt={0} />
      <div
        style={{
          marginTop: v ? 100 : 70,
          fontFamily: FONT_BODY,
          fontWeight: 600,
          fontSize: v ? 84 : 84,
          lineHeight: 1.08,
          letterSpacing: "-0.02em",
          color: C.sand,
          textAlign: "center",
          textWrap: "balance",
          opacity: head,
          translate: `0 ${(1 - head) * 30}px`,
        }}
      >
        Your posts. Your box. Tens of MB.
      </div>
      <div
        style={{
          marginTop: v ? 80 : 56,
          padding: v ? "30px 40px" : "22px 40px",
          border: `2px solid ${C.sand}`,
          borderRadius: 4,
          fontFamily: FONT_MONO,
          fontSize: v ? 52 : 50,
          lineHeight: 1.3,
          color: C.sand,
          textAlign: v ? "left" : "center",
          opacity: url,
          scale: String(0.92 + 0.08 * url),
        }}
      >
        {v ? (
          <>
            github.com/
            <br />
            WorldInnovationsDepartment
            <br />
            /sendcast
          </>
        ) : (
          "github.com/WorldInnovationsDepartment/sendcast"
        )}
        <span style={{ display: "inline-block", width: "0.55em", height: "1em", marginLeft: 6, verticalAlign: "-0.12em", background: caret ? C.signal : "transparent" }} />
      </div>
      <div style={{ marginTop: v ? 60 : 40, fontFamily: FONT_MONO, fontSize: v ? 38 : 32, color: C.muted, opacity: meta, textAlign: "center" }}>
        Open source · AGPL-3.0 · Rust · v0.1
      </div>
    </AbsoluteFill>
  );
};

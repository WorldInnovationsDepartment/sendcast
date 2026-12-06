import React from "react";
import { AbsoluteFill, Easing, interpolate, random, Sequence, staticFile, useCurrentFrame } from "remotion";
import { Audio } from "@remotion/media";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

const SLAM = 30; // "4 GB" lands
const WORDS = ["Scheduling", "one", "post?"];

// Memory filling the screen: a grid of Dim grains that floods in behind the number.
const Flood: React.FC = () => {
  const frame = useCurrentFrame();
  const { W, H, v } = useLayout();
  const pitch = v ? 54 : 48;
  const cols = Math.ceil(W / pitch) + 1;
  const rows = Math.ceil(H / pitch) + 1;
  const cells = [];
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < cols; c++) {
      const order = (rows - r) / rows; // bottom up, like a filling tank
      const at = SLAM + order * 14 + random(`f${r}-${c}`) * 6;
      const p = interpolate(frame, [at, at + 4], [0, 1], clamp);
      if (p <= 0) continue;
      cells.push(
        <i
          key={`${r}-${c}`}
          style={{ position: "absolute", left: c * pitch, top: r * pitch, width: pitch * 0.8, height: pitch * 0.8, borderRadius: pitch * 0.1, background: C.dim, opacity: p * 0.55 }}
        />,
      );
    }
  }
  return <AbsoluteFill>{cells}</AbsoluteFill>;
};

export const Hook: React.FC = () => {
  const frame = useCurrentFrame();
  const { v } = useLayout();

  const slam = interpolate(frame, [SLAM, SLAM + 6], [1.9, 1], { ...clamp, easing: Easing.bezier(0.2, 0.9, 0.3, 1.2) });
  const shakeAmt = interpolate(frame, [SLAM, SLAM + 12], [26, 0], clamp);
  const shake = frame >= SLAM ? `${(random(`sx${frame}`) - 0.5) * shakeAmt}px ${(random(`sy${frame}`) - 0.5) * shakeAmt}px` : "0px 0px";
  const count = Math.round(interpolate(frame, [SLAM, SLAM + 6], [1, 4], clamp));
  const bang = interpolate(frame, [SLAM + 22, SLAM + 26], [0, 1], { ...clamp, easing: Easing.bezier(0.2, 0.9, 0.3, 1.4) });
  const sub = interpolate(frame, [SLAM + 40, SLAM + 50], [0, 1], { ...clamp, easing: Easing.bezier(0.16, 1, 0.3, 1) });

  return (
    <AbsoluteFill style={{ background: C.wafer }}>
      <Audio src={staticFile("sfx/tick.wav")} volume={0.8} />
      <Sequence from={6} layout="none"><Audio src={staticFile("sfx/tick.wav")} volume={0.8} /></Sequence>
      <Sequence from={12} layout="none"><Audio src={staticFile("sfx/tick.wav")} volume={0.8} /></Sequence>
      <Sequence from={SLAM} layout="none"><Audio src={staticFile("sfx/boom.wav")} volume={0.6} /></Sequence>
      <Sequence from={SLAM + 22} layout="none"><Audio src={staticFile("sfx/pop.wav")} volume={0.9} /></Sequence>

      {frame < SLAM ? (
        <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", padding: v ? 80 : 120 }}>
          <div style={{ display: "flex", flexWrap: "wrap", justifyContent: "center", gap: v ? "0 34px" : "0 40px", fontFamily: FONT_BODY, fontWeight: 600, fontSize: v ? 132 : 140, letterSpacing: "-0.03em", color: C.sand, lineHeight: 1.05 }}>
            {WORDS.map((w, i) => {
              const p = interpolate(frame, [i * 6, i * 6 + 5], [0, 1], { ...clamp, easing: Easing.bezier(0.2, 0.9, 0.3, 1.3) });
              return (
                <span key={w} style={{ opacity: p, scale: String(0.7 + 0.3 * p), display: "inline-block" }}>
                  {w}
                </span>
              );
            })}
          </div>
        </AbsoluteFill>
      ) : (
        <>
          <Flood />
          <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", translate: shake }}>
            <div style={{ fontFamily: FONT_MONO, fontWeight: 600, fontSize: v ? 300 : 360, lineHeight: 0.9, color: C.bad, scale: String(slam), letterSpacing: "-0.04em", display: "flex", alignItems: "baseline" }}>
              {count}<span style={{ display: "inline-block", width: "0.28em" }} />GB
              <span style={{ color: C.sand, scale: String(bang), opacity: bang, display: "inline-block", marginLeft: v ? 10 : 24 }}>?!</span>
            </div>
            <div style={{ marginTop: v ? 40 : 30, fontFamily: FONT_BODY, fontWeight: 600, fontSize: v ? 76 : 72, color: C.sand, letterSpacing: "-0.02em", scale: String(slam), textAlign: "center", padding: "0 80px", textWrap: "balance" }}>
              of RAM. To schedule a post.
            </div>
            <div
              style={{
                position: "absolute",
                bottom: v ? 260 : 90,
                left: v ? 80 : 160,
                right: v ? 80 : 160,
                textAlign: "center",
                fontFamily: FONT_BODY,
                fontSize: v ? 46 : 40,
                lineHeight: 1.3,
                color: C.sand,
                opacity: sub,
                translate: `0 ${(1 - sub) * 20}px`,
                textWrap: "balance",
              }}
            >
              Typical self-hosted schedulers, like Postiz, need <b style={{ color: C.bad }}>2–4 GB</b> just to schedule posts.
            </div>
          </AbsoluteFill>
        </>
      )}
    </AbsoluteFill>
  );
};

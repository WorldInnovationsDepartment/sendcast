import React from "react";
import { AbsoluteFill, Easing, interpolate, Sequence, staticFile, useCurrentFrame } from "remotion";
import { Audio } from "@remotion/media";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";
import { Caption } from "../components/Caption";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

// One grain = 10 MB. 2–4 GB is 200 solid grains plus 200 hollow ones ("up to");
// Sendcast's 25.7 MB benchmark peak is two grains and 57% of a third.
const FILL_AT = 14;
const SC_AT = 62;
const DIM_AT = 58;

export const Contrast: React.FC = () => {
  const frame = useCurrentFrame();
  const { v } = useLayout();
  const cols = v ? 20 : 40;
  const pitch = v ? 42 : 34;
  const grain = v ? 34 : 27;
  const gridW = cols * pitch - (pitch - grain);
  const left = (v ? 1080 : 1920) / 2 - gridW / 2;
  const top = v ? 640 : 370;
  const rows = 400 / cols;
  const gridH = rows * pitch;
  const dim = interpolate(frame, [DIM_AT, DIM_AT + 12], [1, 0.28], clamp);
  const labelSize = v ? 42 : 34;

  const grains = [];
  for (let i = 0; i < 400; i++) {
    const r = Math.floor(i / cols);
    const c = i % cols;
    const at = FILL_AT + (i / 400) * 26;
    const p = interpolate(frame, [at, at + 3], [0, 1], clamp);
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
          scale: String(0.5 + 0.5 * p),
        }}
      />,
    );
  }

  const SC_FILL = [1, 1, 0.57];
  const sc = [0, 1, 2].map((i) => interpolate(frame, [SC_AT + i * 4, SC_AT + i * 4 + 6], [0, 1], { ...clamp, easing: Easing.bezier(0.2, 0.9, 0.3, 1.5) }));
  const scLabel = interpolate(frame, [SC_AT + 14, SC_AT + 24], [0, 1], clamp);
  const foot = interpolate(frame, [SC_AT + 40, SC_AT + 50], [0, 1], clamp);
  const typLabel = interpolate(frame, [FILL_AT, FILL_AT + 10], [0, 1], clamp);

  return (
    <AbsoluteFill style={{ background: C.wafer }}>
      {Array.from({ length: 9 }).map((_, i) => (
        <Sequence key={i} from={FILL_AT + i * 3} layout="none">
          <Audio src={staticFile("sfx/tick.wav")} volume={0.5} />
        </Sequence>
      ))}
      {[0, 1, 2].map((i) => (
        <Sequence key={`p${i}`} from={SC_AT + i * 4} layout="none">
          <Audio src={staticFile("sfx/pop.wav")} volume={0.7} />
        </Sequence>
      ))}

      <Caption kicker="same job" lines={[{ at: 0, text: "Sendcast needs tens of MB." }]} />

      <div style={{ position: "absolute", left, top: top - (v ? 70 : 56), width: gridW, display: "flex", justifyContent: "space-between", fontFamily: FONT_MONO, fontSize: labelSize, color: C.bad, opacity: typLabel * Math.max(dim, 0.5) }}>
        <span>Typical scheduler</span>
        <span>2–4 GB</span>
      </div>
      <div style={{ position: "absolute", left, top, width: gridW, height: gridH, opacity: dim }}>{grains}</div>

      <div style={{ position: "absolute", left, top: top + gridH + (v ? 50 : 34), width: gridW, display: "flex", alignItems: "center", gap: v ? 28 : 24 }}>
        <div style={{ display: "flex", gap: pitch - grain }}>
          {sc.map((p, i) => (
            <i key={i} style={{ position: "relative", width: grain, height: grain, borderRadius: grain * 0.12, background: C.dim, display: "block", overflow: "hidden", opacity: p, scale: String(p) }}>
              <i style={{ position: "absolute", left: 0, top: 0, bottom: 0, width: `${SC_FILL[i] * 100}%`, background: C.sand, display: "block" }} />
            </i>
          ))}
        </div>
        <div style={{ fontFamily: FONT_MONO, fontSize: v ? 46 : 52, color: C.sand, opacity: scLabel, translate: `${(1 - scLabel) * -20}px 0`, whiteSpace: "nowrap" }}>
          Sendcast <b style={{ fontWeight: 600 }}>25.7 MB</b> peak
        </div>
      </div>

      <div
        style={{
          position: "absolute",
          left,
          width: gridW,
          top: top + gridH + (v ? 190 : 120),
          fontFamily: FONT_BODY,
          fontSize: v ? 40 : 32,
          lineHeight: 1.35,
          color: C.muted,
          opacity: foot,
        }}
      >
        <span style={{ fontFamily: FONT_MONO, color: C.sand }}>1 grain = 10 MB.</span> Sendcast's CI benchmark peak, publishing a 500 MB video.
      </div>
    </AbsoluteFill>
  );
};

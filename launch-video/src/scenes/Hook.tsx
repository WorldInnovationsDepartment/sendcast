// Bars 1–4, the sparse intro: the question on beats 0–2, "4 GB" slams on bar 2, the
// typical-scheduler line on bar 4.
import React from "react";
import { AbsoluteFill, interpolate, random } from "remotion";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";
import { bar, beat } from "../beat";
import { punch, useG, Words } from "../components/Kinetic";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const SLAM = bar(2);

// Memory filling the screen: Dim grains flood up from the bottom over one beat.
const Flood: React.FC<{ g: number }> = ({ g }) => {
  const { W, H, v } = useLayout();
  const pitch = v ? 54 : 48;
  const cols = Math.ceil(W / pitch) + 1;
  const rows = Math.ceil(H / pitch) + 1;
  const cells = [];
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < cols; c++) {
      const at = SLAM + ((rows - r) / rows) * 12 + random(`f${r}-${c}`) * 4;
      const p = interpolate(g, [at, at + 3], [0, 1], clamp);
      if (p <= 0) continue;
      cells.push(<i key={`${r}-${c}`} style={{ position: "absolute", left: c * pitch, top: r * pitch, width: pitch * 0.8, height: pitch * 0.8, borderRadius: pitch * 0.1, background: C.dim, opacity: p * 0.55 }} />);
    }
  }
  return <AbsoluteFill>{cells}</AbsoluteFill>;
};

export const Hook: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();

  if (g < SLAM) {
    return (
      <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", padding: v ? 80 : 120 }}>
        <Words
          start={start}
          size={v ? 132 : 150}
          words={[
            { at: beat(0), text: "Scheduling" },
            { at: beat(1), text: "one" },
            { at: beat(2), text: "post?" },
          ]}
        />
      </AbsoluteFill>
    );
  }

  const slam = interpolate(g, [SLAM, SLAM + 5], [2, 1], { ...clamp, easing: (t) => 1 - Math.pow(1 - t, 3) });
  const shakeAmt = interpolate(g, [SLAM, SLAM + 10], [30, 0], clamp);
  const shake = `${(random(`sx${g}`) - 0.5) * shakeAmt}px ${(random(`sy${g}`) - 0.5) * shakeAmt}px`;
  const count = Math.round(interpolate(g, [SLAM, SLAM + 5], [1, 4], clamp));
  const bang = punch(g, beat(6), 4);
  const ram = punch(g, bar(3), 5);
  const line = g >= bar(4);

  return (
    <AbsoluteFill>
      <Flood g={g} />
      <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", translate: shake }}>
        <div
          style={{
            fontFamily: FONT_MONO,
            fontWeight: 600,
            fontSize: v ? 300 : 360,
            lineHeight: 0.9,
            color: C.bad,
            scale: String(slam * (line ? 0.72 : 1)),
            translate: line ? `0 ${v ? -260 : -150}px` : "0 0",
            letterSpacing: "-0.04em",
            display: "flex",
            alignItems: "baseline",
          }}
        >
          {count}
          <span style={{ display: "inline-block", width: "0.28em" }} />
          GB
          <span style={{ color: C.sand, scale: String(bang), opacity: g >= beat(6) ? 1 : 0, display: "inline-block", marginLeft: v ? 10 : 24 }}>?!</span>
        </div>
        <div
          style={{
            marginTop: v ? 40 : 30,
            fontFamily: FONT_BODY,
            fontWeight: 600,
            fontSize: v ? 76 : 76,
            color: C.sand,
            letterSpacing: "-0.02em",
            opacity: g >= bar(3) ? 1 : 0,
            scale: String((1.3 - 0.3 * ram) * (line ? 0.85 : 1)),
            translate: line ? `0 ${v ? -250 : -150}px` : "0 0",
            textAlign: "center",
            padding: "0 80px",
            textWrap: "balance",
          }}
        >
          of RAM. To schedule a post.
        </div>
        {line ? (
          <div style={{ position: "absolute", left: v ? 70 : 140, right: v ? 70 : 140, top: v ? 1100 : 700 }}>
            <Words
              start={start}
              size={v ? 62 : 58}
              gap={0.26}
              style={{ fontWeight: 600, letterSpacing: "-0.02em" }}
              words={[
                { at: bar(4), text: "Typical" },
                { at: bar(4), text: "self-hosted" },
                { at: bar(4), text: "schedulers," },
                { at: beat(13), text: "like" },
                { at: beat(13), text: "Postiz," },
                { at: beat(14), text: "need" },
                { at: beat(14), text: "2–4 GB.", color: C.bad },
              ]}
            />
          </div>
        ) : null}
      </AbsoluteFill>
    </AbsoluteFill>
  );
};

// Bars 21–24: the logo on bar 21, the line on bar 22, the address lands on bar 23 when the
// drums stop, and the last chord rings out over the open-source line.
import React from "react";
import { AbsoluteFill } from "remotion";
import { C, FONT_MONO, useLayout } from "../brand/tokens";
import { bar, beat } from "../beat";
import { Logo } from "../components/Logo";
import { Burst, punch, useG, Words } from "../components/Kinetic";

export const Cta: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  const url = punch(g, bar(23), 8);
  const meta = punch(g, beat(90), 10);
  const caret = Math.floor((g - start) / 14) % 2 === 0;

  return (
    <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", padding: v ? 80 : 120 }}>
      <Burst start={start} at={bar(23)} x="50%" y={v ? "60%" : "64%"} count={36} spread={v ? 560 : 860} size={20} />
      <Logo kind={v ? "stacked" : "wordmark"} width={v ? 520 : 760} assembleAt={0} spread={8} dur={10} leaveAfter={beat(82) - bar(21)} />
      <div style={{ marginTop: v ? 90 : 60, minHeight: v ? 190 : 90 }}>
        <Words
          start={start}
          size={v ? 84 : 84}
          words={[
            { at: bar(22), text: "Your" },
            { at: bar(22), text: "posts." },
            { at: beat(86), text: "Your" },
            { at: beat(86), text: "box." },
          ]}
        />
      </div>
      <div
        style={{
          marginTop: v ? 60 : 44,
          padding: v ? "30px 40px" : "22px 40px",
          border: `2px solid ${C.sand}`,
          borderRadius: 4,
          fontFamily: FONT_MONO,
          fontSize: v ? 52 : 50,
          lineHeight: 1.3,
          color: C.sand,
          textAlign: v ? "left" : "center",
          opacity: g >= bar(23) ? Math.min(1, url * 1.5) : 0,
          scale: String(1.12 - 0.12 * url),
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
      <div style={{ marginTop: v ? 60 : 40, fontFamily: FONT_MONO, fontSize: v ? 38 : 32, color: C.muted, opacity: Math.min(1, meta), textAlign: "center", textWrap: "balance" }}>
        34 platforms · 5.7 MB idle · AGPL-3.0 · Rust
      </div>
    </AbsoluteFill>
  );
};

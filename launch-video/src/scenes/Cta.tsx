// Bars 21–24, the end card: the logo assembles on bar 21 with a gentle settle and "Free and
// open source." fades in under it; the address joins on bar 23 when the drums stop, and holds.
import React from "react";
import { AbsoluteFill } from "remotion";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";
import { bar, beat } from "../beat";
import { Logo } from "../components/Logo";
import { enter, useG } from "../components/Kinetic";
import { useLogoSettle } from "./Drop";

export const Cta: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  const settle = useLogoSettle(g, bar(21));
  return (
    <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", padding: v ? 80 : 120, textAlign: "center" }}>
      <div style={{ scale: String(settle) }}>
        <Logo kind={v ? "stacked" : "wordmark"} width={v ? 560 : 780} assembleAt={0} spread={10} dur={16} leaveAfter={beat(82) - bar(21)} />
      </div>
      <div style={{ marginTop: v ? 80 : 56, fontFamily: FONT_BODY, fontWeight: 600, fontSize: v ? 76 : 76, letterSpacing: "-0.025em", color: C.sand, ...enter(g, bar(21) + 16, Infinity, 14) }}>
        Free and open source.
      </div>
      <div
        style={{
          marginTop: v ? 70 : 50,
          padding: v ? "28px 40px" : "20px 40px",
          border: `2px solid ${C.edge}`,
          borderRadius: 4,
          fontFamily: FONT_MONO,
          fontSize: v ? 50 : 46,
          lineHeight: 1.3,
          color: C.sand,
          ...enter(g, bar(23), Infinity, 14),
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
      </div>
    </AbsoluteFill>
  );
};

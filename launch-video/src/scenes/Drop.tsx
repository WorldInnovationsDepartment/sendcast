// Bars 9–12: the logo assembles on bar 9 with a gentle settle (the only bounce in the film,
// with the end card), its leaving grain leaves on beat 3; "One small Rust binary." on bar 11.
import React from "react";
import { AbsoluteFill, spring } from "remotion";
import { C, FONT_BODY, useLayout } from "../brand/tokens";
import { bar, beat } from "../beat";
import { Logo } from "../components/Logo";
import { enter, useG } from "../components/Kinetic";

// A soft settle for the logo: grows from 92% with one small overshoot.
export const useLogoSettle = (g: number, at: number) => {
  const { fps } = useLayout();
  const s = spring({ frame: g - at, fps, config: { damping: 9, mass: 0.9, stiffness: 90 } });
  return 0.92 + 0.08 * s;
};

export const Drop: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  const settle = useLogoSettle(g, bar(9));
  return (
    <AbsoluteFill style={{ alignItems: "center", justifyContent: "center" }}>
      <div style={{ scale: String(settle), translate: `0 ${v ? -120 : -60}px` }}>
        <Logo kind={v ? "stacked" : "wordmark"} width={v ? 640 : 1100} assembleAt={0} spread={10} dur={16} leaveAfter={beat(34) - bar(9)} />
      </div>
      <div
        style={{
          position: "absolute",
          left: 80,
          right: 80,
          top: v ? 1240 : 720,
          textAlign: "center",
          fontFamily: FONT_BODY,
          fontWeight: 600,
          fontSize: v ? 84 : 84,
          letterSpacing: "-0.025em",
          color: C.sand,
          textWrap: "balance",
          ...enter(g, bar(11), Infinity, 14),
        }}
      >
        One small Rust binary.
      </div>
    </AbsoluteFill>
  );
};

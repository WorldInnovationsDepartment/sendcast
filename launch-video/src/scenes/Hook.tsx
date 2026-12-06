// Bars 1–4: the question, then the job it is for. Two lines, each fades in and holds.
import React from "react";
import { AbsoluteFill } from "remotion";
import { C, FONT_BODY, useLayout } from "../brand/tokens";
import { bar } from "../beat";
import { enter, useG } from "../components/Kinetic";

export const Hook: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  return (
    <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", padding: v ? 80 : 120, fontFamily: FONT_BODY, fontWeight: 600, letterSpacing: "-0.03em", color: C.sand, textAlign: "center" }}>
      <div style={{ fontSize: v ? 124 : 168, lineHeight: 1.05, ...enter(g, 4, Infinity, 14) }}>
        <span style={{ color: C.bad }}>4 GB</span> of RAM?
      </div>
      <div style={{ marginTop: v ? 50 : 40, fontSize: v ? 76 : 84, lineHeight: 1.1, color: C.sand, ...enter(g, bar(3), Infinity, 14) }}>To schedule a post.</div>
    </AbsoluteFill>
  );
};

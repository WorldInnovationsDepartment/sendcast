// Bars 1–4, the problem in plain words. Bars 1–2: what a scheduler is for, with a faint row of
// platform names. Bars 3–4: what it usually costs. Each screen fades in and holds.
import React from "react";
import { AbsoluteFill } from "remotion";
import { C, FONT_BODY, useLayout } from "../brand/tokens";
import { bar } from "../beat";
import { enter, useG } from "../components/Kinetic";
import { Chip } from "./Wall";

const CONTEXT = ["LinkedIn", "X", "YouTube", "TikTok", "Bluesky"];

export const Hook: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  const box: React.CSSProperties = { position: "absolute", inset: 0, display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center", padding: v ? 80 : 160 };
  const big: React.CSSProperties = { fontSize: v ? 96 : 104, lineHeight: 1.08, textWrap: "balance" };
  const sub: React.CSSProperties = { marginTop: v ? 50 : 40, fontSize: v ? 64 : 64, lineHeight: 1.15, color: C.muted, textWrap: "balance" };

  return (
    <AbsoluteFill style={{ fontFamily: FONT_BODY, fontWeight: 600, letterSpacing: "-0.025em", color: C.sand, textAlign: "center" }}>
      {g < bar(3) ? (
        <div style={box}>
          <div style={{ ...big, ...enter(g, 4, bar(3), 14) }}>
            Posting to <span style={{ whiteSpace: "nowrap", textDecoration: "underline", textDecorationThickness: "0.06em", textUnderlineOffset: "0.16em" }}>all your platforms</span> <span style={{ whiteSpace: "nowrap" }}>on a schedule?</span>
          </div>
          <div style={{ marginTop: v ? 70 : 60, display: "flex", flexWrap: "wrap", justifyContent: "center", gap: 16, ...enter(g, 20, bar(3), 14), opacity: Number(enter(g, 20, bar(3), 14).opacity) * 0.55 }}>
            {CONTEXT.map((n) => (
              <Chip key={n} name={n} fs={v ? 40 : 36} />
            ))}
          </div>
        </div>
      ) : (
        <div style={box}>
          <div style={{ ...big, ...enter(g, bar(3), Infinity, 14) }}>Most schedulers need their own machine.</div>
          <div style={{ ...sub, ...enter(g, bar(3) + 12, Infinity, 14) }}>
            <span style={{ color: C.bad }}>2–4 GB</span> of RAM. Just for that.
          </div>
        </div>
      )}
    </AbsoluteFill>
  );
};

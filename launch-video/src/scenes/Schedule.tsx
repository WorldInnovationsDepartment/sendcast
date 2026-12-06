// Bar 20: templates/calendar.html in its List view. From beat 1½ the post's nine targets go
// out on sixteenths: each grain plays the leave and its badge turns "published".
import React from "react";
import { AbsoluteFill, interpolate } from "remotion";
import { C, FONT_MONO } from "../brand/tokens";
import { bar, beat } from "../beat";
import { AppWindow } from "../components/AppWindow";
import { useStage } from "../components/Caption";
import { Kicker, useG } from "../components/Kinetic";
import { Badge, Button, Field, GrainState, H1, S, Strip, T } from "../components/ui";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

const TARGETS = [
  "Dan · LinkedIn",
  "@dan · X",
  "dan · Threads",
  "dan.bsky.social · Bluesky",
  "@dan · Mastodon",
  "Night Shift · YouTube",
  "Night Shift · TikTok",
  "nightshift · Instagram (Instagram Login)",
  "Night Shift · Discord",
];
const sendAt = (i: number) => beat(76.5 + 0.25 * i);

const Select: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <div style={{ flex: "0 1 192px", minWidth: 150 }}>
    <Field style={{ marginTop: 0, paddingRight: 32, position: "relative" }}>
      {children}
      <svg width={10} height={6} viewBox="0 0 10 6" style={{ position: "absolute", right: 12, top: 15 }}>
        <path d="M0 0 L5 6 L10 0 Z" fill={C.muted} />
      </svg>
    </Field>
  </div>
);

export const Schedule: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const st = useStage();
  const phone = st.logicalWidth <= 700;
  const grains: GrainState[] = TARGETS.map((_, i) => (g >= sendAt(i) ? "sent" : "queued"));
  const leaves = TARGETS.map((_, i) => (g >= sendAt(i) ? interpolate(g, [sendAt(i), sendAt(i) + 8], [0, 1], clamp) : undefined));

  return (
    <AbsoluteFill>
      <Kicker kicker="calendar" start={start} lines={[{ at: bar(20), text: "09:30. Out it goes." }, { at: beat(78.5), text: "Exactly once. With retries." }]} />
      <AppWindow page="calendar" path="/calendar?view=list" {...st}>
        <H1>Calendar</H1>
        <div style={{ display: "flex", flexWrap: "wrap", alignItems: "center", gap: S.xs, margin: `0 0 ${S.md}px`, padding: `${S.xs}px ${S.sm}px`, background: C.panel, borderRadius: 2 }}>
          <Select>All accounts</Select>
          <Select>All groups</Select>
          <Button kind="secondary">Filter</Button>
          <span style={{ display: "flex", gap: S.x2s, marginLeft: phone ? 0 : "auto" }}>
            <Button kind="secondary">Month</Button>
            <Button kind="secondary" style={{ borderColor: C.sand, background: C.wafer }}>
              List
            </Button>
          </span>
        </div>
        <div style={{ padding: `${S.sm}px 0` }}>
          <div style={{ display: "grid", gridTemplateColumns: phone ? "minmax(0, 1fr) auto" : "208px minmax(0, max-content) minmax(8px, 1fr)", gap: `${S.xs}px ${S.md}px`, alignItems: "baseline" }}>
            <span style={{ fontFamily: FONT_MONO, color: C.muted, fontSize: T.sm, gridColumn: phone ? "1 / -1" : undefined }}>Wed 9 Dec 2026, 09:30</span>
            <span style={{ minWidth: 0, overflowWrap: "anywhere", textDecoration: "underline", textUnderlineOffset: "0.18em" }}>Sendcast 0.1 is out: one small binary posts to 34 platforms…</span>
            <Strip grains={grains} leaves={leaves} style={{ justifySelf: phone ? "end" : "start", alignSelf: "center" }} />
          </div>
          <ul style={{ listStyle: "none", margin: `${S.xs}px 0 0`, padding: `0 0 0 ${phone ? 0 : 208 + S.md}px` }}>
            {TARGETS.map((t, i) => {
              const at = sendAt(i);
              const state = g < at - 4 ? "scheduled" : g < at ? "publishing" : "published";
              return (
                <li key={t} style={{ display: "flex", flexWrap: "wrap", alignItems: "center", gap: `${S.x2s}px ${S.xs}px`, padding: `${S.x2s}px 0` }}>
                  <Badge state={state} />
                  <span>{t}</span>
                  {state === "published" ? <span style={{ textDecoration: "underline", textUnderlineOffset: "0.18em" }}>open</span> : null}
                </li>
              );
            })}
          </ul>
        </div>
      </AppWindow>
    </AbsoluteFill>
  );
};

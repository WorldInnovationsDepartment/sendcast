// templates/calendar.html in its List view: the toolbar, then one .post-row per post with its
// target strip and one line per target. At 09:30 the first post goes out: each grain plays the
// leave and its target turns "published".
import React from "react";
import { AbsoluteFill, Easing, interpolate, Sequence, staticFile, useCurrentFrame } from "remotion";
import { Audio } from "@remotion/media";
import { C, FONT_MONO } from "../brand/tokens";
import { AppWindow } from "../components/AppWindow";
import { Caption, useStage } from "../components/Caption";
import { Badge, Button, Field, GrainState, H1, H2, Muted, S, Strip, T } from "../components/ui";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const SEND = [34, 42, 50, 58]; // each target of the first post leaves

type Target = { acct: string; state: string; at?: number };
type Post = { when: string; text: string; targets: Target[] };

const POSTS: Post[] = [
  {
    when: "Wed 9 Dec 2026, 09:30",
    text: "Sendcast 0.1 is out: schedule posts to LinkedIn, X and your own site…",
    targets: [
      { acct: "Dan · LinkedIn", state: "scheduled", at: SEND[0] },
      { acct: "@dan · X", state: "scheduled", at: SEND[1] },
      { acct: "dan.dev · Site", state: "scheduled", at: SEND[2] },
      { acct: "Night Shift · X", state: "scheduled", at: SEND[3] },
    ],
  },
  {
    when: "Fri 11 Dec 2026, 18:00",
    text: "New single “Low Tide” is out Friday. Pre-save link inside.",
    targets: [
      { acct: "Night Shift · X", state: "scheduled" },
      { acct: "nightshift.band · Site", state: "scheduled" },
    ],
  },
];

const Select: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <div style={{ flex: "0 1 192px", minWidth: 150 }}>
    <Field style={{ marginTop: 0, paddingRight: 32, position: "relative", fontSize: T.md }}>
      {children}
      <svg width={10} height={6} viewBox="0 0 10 6" style={{ position: "absolute", right: 12, top: 15 }}>
        <path d="M0 0 L5 6 L10 0 Z" fill={C.muted} />
      </svg>
    </Field>
  </div>
);

export const Schedule: React.FC = () => {
  const frame = useCurrentFrame();
  const st = useStage();
  const phone = st.logicalWidth <= 700;
  const enter = interpolate(frame, [0, 12], [80, 0], { ...clamp, easing: Easing.bezier(0.16, 1, 0.3, 1) });

  const targetState = (t: Target): { state: string; label: string } => {
    if (t.at === undefined || frame < t.at - 6) return { state: "scheduled", label: "scheduled" };
    if (frame < t.at) return { state: "publishing", label: "publishing" };
    return { state: "published", label: "published" };
  };

  return (
    <AbsoluteFill style={{ background: C.wafer }}>
      {SEND.map((f) => (
        <Sequence key={f} from={f} layout="none"><Audio src={staticFile("sfx/pop.wav")} volume={0.6} /></Sequence>
      ))}
      <Sequence from={SEND[3] + 4} layout="none"><Audio src={staticFile("sfx/ding.wav")} volume={0.7} /></Sequence>
      <Caption
        kicker="calendar"
        lines={[
          { at: 0, text: "09:30. It goes out." },
          { at: SEND[3] + 12, text: "Retries, token refresh, no double posts." },
        ]}
      />
      <AppWindow page="calendar" path="/calendar?view=list" {...st} style={{ translate: `0 ${enter}px` }}>
        <H1>Calendar</H1>
        <div style={{ display: "flex", flexWrap: "wrap", alignItems: "center", gap: S.xs, margin: `0 0 ${S.md}px`, padding: `${S.xs}px ${S.sm}px`, background: C.panel, borderRadius: 2 }}>
          <Select>All accounts</Select>
          <Select>All groups</Select>
          <Button kind="secondary">Filter</Button>
          <span style={{ display: "flex", gap: S.x2s, marginLeft: phone ? 0 : "auto" }}>
            <Button kind="secondary">Month</Button>
            <Button kind="secondary" style={{ borderColor: C.sand, background: C.wafer }}>List</Button>
          </span>
        </div>
        <ul style={{ listStyle: "none", margin: 0, padding: 0 }}>
          {POSTS.map((p, pi) => {
            const grains: GrainState[] = p.targets.map((t) => (t.at !== undefined && frame >= t.at ? "sent" : "queued"));
            const leaves = p.targets.map((t) => (t.at !== undefined && frame >= t.at ? interpolate(frame, [t.at, t.at + 8], [0, 1], clamp) : undefined));
            return (
              <li key={pi} style={{ padding: `${S.sm}px 0`, borderTop: pi === 0 ? "none" : `1px solid ${C.dim}` }}>
                <div
                  style={{
                    display: "grid",
                    gridTemplateColumns: phone ? "minmax(0, 1fr) auto" : "208px minmax(0, max-content) minmax(8px, 1fr)",
                    gap: `${S.xs}px ${S.md}px`,
                    alignItems: "baseline",
                  }}
                >
                  <span style={{ fontFamily: FONT_MONO, color: C.muted, fontSize: T.sm, gridColumn: phone ? "1 / -1" : undefined }}>{p.when}</span>
                  <span style={{ minWidth: 0, overflowWrap: "anywhere", textDecoration: "underline", textDecorationThickness: 1, textUnderlineOffset: "0.18em" }}>{p.text}</span>
                  <Strip grains={grains} leaves={leaves} style={{ justifySelf: phone ? "end" : "start", alignSelf: "center" }} />
                </div>
                <ul style={{ listStyle: "none", margin: `${S.xs}px 0 0`, padding: `0 0 0 ${phone ? 0 : 208 + S.md}px` }}>
                  {p.targets.map((t) => {
                    const s = targetState(t);
                    const pop = t.at !== undefined && frame >= t.at ? interpolate(frame, [t.at, t.at + 6], [1.25, 1], clamp) : 1;
                    return (
                      <li key={t.acct} style={{ display: "flex", flexWrap: "wrap", alignItems: "center", gap: `${S.x2s}px ${S.xs}px`, padding: `${S.x2s}px 0` }}>
                        <span style={{ scale: String(pop), display: "inline-flex" }}>
                          <Badge state={s.state}>{s.label}</Badge>
                        </span>
                        <span>{t.acct}</span>
                        {s.state === "published" ? <span style={{ textDecoration: "underline", textUnderlineOffset: "0.18em" }}>open</span> : null}
                      </li>
                    );
                  })}
                </ul>
              </li>
            );
          })}
        </ul>
        <section style={{ padding: `${S.lg}px 0`, borderTop: `1px solid ${C.dim}` }}>
          <div style={{ marginBottom: S.sm }}>
            <H2>Drafts without a time</H2>
          </div>
          <Muted>No drafts.</Muted>
        </section>
      </AppWindow>
    </AbsoluteFill>
  );
};

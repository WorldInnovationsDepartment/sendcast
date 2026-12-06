// Bar 19: templates/compose.html plus the cards static/composer.js builds. The group chip is
// pressed on beat 2, its five accounts select on sixteenths, the text types, the page runs down
// to the one Signal button, and Schedule is pressed on beat 4.
import React from "react";
import { AbsoluteFill, Easing, interpolate } from "remotion";
import { C, FONT_MONO, useLayout } from "../brand/tokens";
import { bar, beat } from "../beat";
import { AppWindow, Flash } from "../components/AppWindow";
import { useStage } from "../components/Caption";
import { Kicker, useG } from "../components/Kinetic";
import { Badge, Button, Check, Chip, Field, H1, H2, Label, Muted, S, Sect, SectHead, T } from "../components/ui";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

// Sample accounts: a name, and the connector's display name as the chip shows it.
const ACCS = [
  { name: "Dan", c: "LinkedIn", limit: 3000, group: "p" },
  { name: "@dan", c: "X", limit: 280, group: "p" },
  { name: "dan", c: "Threads", limit: 500, group: "p" },
  { name: "dan.bsky.social", c: "Bluesky", limit: 300, group: "p" },
  { name: "@dan", c: "Mastodon", limit: 500, group: "p" },
  { name: "Night Shift", c: "YouTube", limit: 5000, group: "m" },
  { name: "Night Shift", c: "TikTok", limit: 2200, group: "m" },
  { name: "nightshift", c: "Instagram (Instagram Login)", limit: 2200, group: "m" },
  { name: "Night Shift", c: "Discord", limit: 2000, group: "m" },
];
const TEXT = "Sendcast 0.1 is out: one small binary posts to 34 platforms. Self-hosted, AGPL.";

const CLICK = beat(73);
const TYPE = beat(73.5);
const SCHEDULE = beat(75);
const selAt = (i: number) => CLICK + beat(0.25 * (i + 1));

const Preview: React.FC<{ text: string }> = ({ text }) => (
  <div style={{ marginTop: S.sm, padding: S.sm, borderRadius: 2, background: C.panel, fontSize: T.sm }}>
    <div style={{ color: C.muted, fontSize: T.sm }}>Preview</div>
    <div style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere", padding: `${S.xs}px 0`, borderTop: `1px solid ${C.dim}` }}>{text || <Muted>(no text)</Muted>}</div>
  </div>
);

// One .target card: the grain before it, name, connector badge, Own text, counter, preview.
const Card: React.FC<{ name: string; connector: string; appear: number; valid: boolean; counter: string; text: string }> = (p) => (
  <section style={{ display: "grid", gridTemplateColumns: "8px minmax(0, 1fr)", gap: `0 ${S.md}px`, padding: `${S.lg}px 0`, borderTop: `1px solid ${C.dim}`, opacity: p.appear, translate: `0 ${(1 - p.appear) * 24}px` }}>
    <i style={{ display: "block", width: 8, height: 8, marginTop: S.xs + 10, borderRadius: 1, background: p.valid ? C.sand : C.dim }} />
    <div style={{ minWidth: 0 }}>
      <header style={{ display: "flex", flexWrap: "wrap", gap: S.xs, alignItems: "center", marginBottom: S.xs }}>
        <H2 style={{ fontSize: T.md }}>{p.name}</H2>
        <Badge state="plain">{p.connector}</Badge>
        <span style={{ flex: "1 1 auto" }} />
        <span style={{ display: "inline-flex", alignItems: "center", minHeight: 44, fontSize: T.sm }}>
          <Check on={false} />
          Own text
        </span>
      </header>
      <div style={{ fontFamily: FONT_MONO, fontSize: T.xs, color: C.muted, minHeight: 18 }}>{p.counter}</div>
      <Preview text={p.text} />
    </div>
  </section>
);

export const Compose: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  const st = useStage();
  const text = TEXT.slice(0, Math.max(0, Math.min(TEXT.length, Math.floor((g - TYPE) * 4.5))));
  const scrollY = interpolate(g, [beat(74.4), SCHEDULE - 3], [v ? 120 : 0, v ? 1500 : 1430], { ...clamp, easing: Easing.bezier(0.6, 0, 0.3, 1) });
  const flash = interpolate(g, [SCHEDULE + 1, SCHEDULE + 5], [0, 1], clamp);
  const pressed = g >= SCHEDULE && g < SCHEDULE + 4;

  return (
    <AbsoluteFill>
      <Kicker kicker="compose" start={start} lines={[{ at: bar(19), text: "Write once." }, { at: SCHEDULE, text: "Schedule." }]} />
      <AppWindow page="compose" path="/compose" {...st} scrollY={scrollY} overlay={g >= SCHEDULE + 1 ? <Flash progress={flash}>Scheduled</Flash> : null}>
        <H1>Write a post</H1>
        <Sect lead>
          <SectHead>
            <H2>Accounts</H2>
          </SectHead>
          <div style={{ display: "flex", flexWrap: "wrap", gap: S.xs, margin: `0 0 ${S.xs}px` }}>
            <Chip group on={g >= CLICK} style={{ scale: String(g >= CLICK - 1 && g < CLICK + 3 ? 0.92 : 1) }}>
              Personal brand (5)
            </Chip>
            <Chip group>Music (4)</Chip>
          </div>
          <div style={{ display: "flex", flexWrap: "wrap", gap: S.xs, margin: `0 0 ${S.xs}px` }}>
            {ACCS.map((a, i) => (
              <Chip key={a.name + a.c} on={a.group === "p" && g >= selAt(i)}>
                {a.name} · {a.c}
              </Chip>
            ))}
          </div>
        </Sect>
        <Sect>
          <Label style={{ margin: 0 }}>Text for every account</Label>
          <Field area minHeight={160} fontSize={T.lg} placeholder="What do you want to say?" caret={g >= TYPE - 4 && g < SCHEDULE} focus={g >= TYPE - 4 && g < beat(74.4)}>
            {text}
          </Field>
          <div style={{ margin: `${S.sm}px 0 0`, fontSize: T.sm, fontWeight: 500 }}>
            Add image or video
            <div style={{ display: "flex", alignItems: "center", gap: S.sm, marginTop: S.x2s, fontWeight: 400 }}>
              <Button kind="secondary">Choose Files</Button>
              <Muted>No file chosen</Muted>
            </div>
          </div>
        </Sect>
        {ACCS.slice(0, 5).map((a, i) => {
          if (g < selAt(i)) return null;
          const ap = interpolate(g, [selAt(i), selAt(i) + 6], [0, 1], clamp);
          return <Card key={a.c} name={a.name} connector={a.c} appear={ap} valid={g >= selAt(i) + 6} counter={text.length ? `${text.length} / ${a.limit}` : ""} text={text} />;
        })}
        <Sect>
          <div style={{ display: "flex", flexWrap: "wrap", alignItems: "flex-end", gap: `${S.xs}px ${S.md}px` }}>
            <div style={{ flex: "0 1 288px", fontSize: T.sm, fontWeight: 500 }}>
              When
              <Field>12/09/2026, 09:30</Field>
            </div>
            <span style={{ paddingBottom: S.xs, fontSize: T.sm, color: C.muted, fontFamily: FONT_MONO }}>UTC</span>
          </div>
          <div style={{ display: "flex", flexWrap: "wrap", gap: S.xs, alignItems: "center", marginTop: S.md }}>
            <Button kind="signal" pressed={pressed ? 1 : 0} hover={g >= SCHEDULE - 3 && g < SCHEDULE + 8} style={{ scale: String(pressed ? 0.94 : 1) }}>
              Schedule
            </Button>
            <Button kind="secondary">Publish now</Button>
            <Button kind="secondary">Save draft</Button>
          </div>
        </Sect>
      </AppWindow>
    </AbsoluteFill>
  );
};

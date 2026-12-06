// templates/compose.html plus the cards static/composer.js builds: group and account chips, the
// shared text, one card per selected account (own text, counter, inserts, preview), the time and
// the one Signal button, Schedule.
import React from "react";
import { AbsoluteFill, Easing, interpolate, Sequence, staticFile, useCurrentFrame } from "remotion";
import { Audio } from "@remotion/media";
import { C, FONT_MONO, useLayout } from "../brand/tokens";
import { AppWindow, Flash } from "../components/AppWindow";
import { Caption, useStage } from "../components/Caption";
import { Logo } from "../components/Logo";
import { Badge, Button, Check, Chip, Cursor, Field, H1, H2, Label, Muted, S, Sect, SectHead, T, typed } from "../components/ui";
import { ACCOUNTS, AccId, GROUPS, SHARED_TEXT, X_TEXT } from "../screens/data";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const ease = Easing.bezier(0.45, 0, 0.2, 1);

// Beats, in frames from the scene start.
export const F = {
  group: 22, // click "Personal (3)"
  single: 66, // click "Night Shift · X"
  typeShared: 92,
  upload: 150,
  own: 178, // tick "Own text" on @dan · X
  typeOwn: 186,
  ownMedia: 236,
  schedule: 288,
  end: 330,
};

const CHARS = 2.2; // typing speed, characters per frame

const selectedAt = (id: AccId): number => {
  const order: AccId[] = ["li", "x", "site"];
  if (order.includes(id)) return F.group + order.indexOf(id) * 3;
  if (id === "nsx") return F.single;
  return Infinity;
};

// A media figure: 132px wide, 90px thumbnail, the file name, alt text for images, Remove.
const Figure: React.FC<{ name: string; video?: boolean; appear: number; alt?: string }> = ({ name, video, appear, alt }) => (
  <figure style={{ margin: 0, width: 132, opacity: appear, scale: String(0.8 + 0.2 * appear) }}>
    <div style={{ width: "100%", height: 90, borderRadius: 2, background: C.panel, overflow: "hidden", display: "flex", alignItems: "center", justifyContent: "center", position: "relative" }}>
      {video ? (
        <>
          <span style={{ fontFamily: FONT_MONO, fontWeight: 600, fontSize: 30, color: C.bad }}>4 GB?!</span>
          <svg width={22} height={22} viewBox="0 0 22 22" style={{ position: "absolute", right: 6, bottom: 6 }}>
            <path d="M6 4 L18 11 L6 18 Z" fill={C.sand} />
          </svg>
        </>
      ) : (
        <Logo kind="stacked" width={86} />
      )}
    </div>
    <figcaption style={{ fontSize: T.xs, display: "grid", gap: S.x2s, marginTop: S.x2s }}>
      {name}
      {!video ? (
        <Field minHeight={28} fontSize={T.xs} placeholder="Alt text" style={{ padding: S.x2s, marginTop: 0 }}>
          {alt}
        </Field>
      ) : null}
      <span>
        <Button kind="secondary" small>Remove</Button>
      </span>
    </figcaption>
  </figure>
);

const Upload: React.FC<{ small?: boolean }> = ({ small }) => (
  <div style={{ margin: `${S.sm}px 0 0`, fontSize: small ? T.sm : T.sm, fontWeight: 500 }}>
    Add image or video
    <div style={{ display: "flex", alignItems: "center", gap: S.sm, marginTop: S.x2s, fontSize: T.sm, fontWeight: 400 }}>
      <Button kind="secondary">Choose Files</Button>
      <Muted>No file chosen</Muted>
    </div>
  </div>
);

const Preview: React.FC<{ text: string; attached?: number }> = ({ text, attached }) => (
  <div style={{ marginTop: S.sm, padding: S.sm, borderRadius: 2, background: C.panel, fontSize: T.sm }}>
    <div style={{ color: C.muted, fontSize: T.sm }}>Preview</div>
    <div style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere", padding: `${S.xs}px 0`, borderTop: `1px solid ${C.dim}` }}>
      {text || <Muted>(no text)</Muted>}
      {attached ? <div style={{ color: C.muted, fontSize: T.sm }}>{attached} attached</div> : null}
    </div>
  </div>
);

// One .target card. The grain before it turns Sand once validation passes.
const Card: React.FC<{
  name: string;
  connector: string;
  appear: number;
  valid: boolean;
  counter: string;
  own?: boolean;
  ownText?: string;
  ownCaret?: boolean;
  ownMedia?: number;
  thread?: boolean;
  inserts?: boolean;
  previewText: string;
  attached?: number;
  cursor?: React.ReactNode;
}> = (p) => (
  <section
    style={{
      display: "grid",
      gridTemplateColumns: "8px minmax(0, 1fr)",
      gap: `0 ${S.md}px`,
      padding: `${S.lg}px 0`,
      borderTop: `1px solid ${C.dim}`,
      opacity: p.appear,
      translate: `0 ${(1 - p.appear) * 24}px`,
    }}
  >
    <i style={{ display: "block", width: 8, height: 8, marginTop: S.xs + 10, borderRadius: 1, background: p.valid ? C.sand : C.dim }} />
    <div style={{ minWidth: 0 }}>
      <header style={{ display: "flex", flexWrap: "wrap", gap: S.xs, alignItems: "center", marginBottom: S.xs }}>
        <H2 style={{ fontSize: T.md }}>{p.name}</H2>
        <Badge state="plain">{p.connector}</Badge>
        <span style={{ flex: "1 1 auto" }} />
        <span style={{ position: "relative", display: "inline-flex", alignItems: "center", minHeight: 44, fontSize: T.sm }}>
          <Check on={!!p.own} />
          Own text
          {p.cursor}
        </span>
      </header>
      {p.own ? (
        <div>
          <Field area caret={p.ownCaret} focus={p.ownCaret}>
            {p.ownText}
          </Field>
          <div style={{ fontFamily: FONT_MONO, fontSize: T.xs, color: C.muted, minHeight: 18 }}>{p.counter}</div>
          {p.ownMedia !== undefined ? (
            <div style={{ display: "flex", gap: S.xs, margin: `${S.xs}px 0` }}>
              <Figure name="teaser.mp4" video appear={p.ownMedia} />
            </div>
          ) : null}
          <Upload small />
          {p.thread ? (
            <div style={{ marginTop: S.sm }}>
              <Button kind="secondary">Add thread part</Button>
            </div>
          ) : null}
        </div>
      ) : (
        <div style={{ fontFamily: FONT_MONO, fontSize: T.xs, color: C.muted, minHeight: 18 }}>{p.counter}</div>
      )}
      {p.inserts ? (
        <div style={{ display: "flex", flexWrap: "wrap", gap: S.xs, margin: `${S.xs}px 0` }}>
          <Button kind="secondary" small>Insert launch.png</Button>
          <Button kind="secondary" small>Use as cover</Button>
        </div>
      ) : null}
      <Preview text={p.previewText} attached={p.attached} />
    </div>
  </section>
);

// X counts weighted characters; these sample texts are plain ASCII, so the length is the count.
const count = (t: string, limit: number) => `${t.length} / ${limit}`;

export const Composer: React.FC = () => {
  const frame = useCurrentFrame();
  const { v } = useLayout();
  const st = useStage();

  const shared = typed(SHARED_TEXT, frame, F.typeShared, CHARS);
  const own = frame >= F.own;
  const ownText = typed(X_TEXT, frame, F.typeOwn, CHARS);
  const uploaded = interpolate(frame, [F.upload, F.upload + 8], [0, 1], clamp);
  const ownMedia = frame >= F.ownMedia ? interpolate(frame, [F.ownMedia, F.ownMedia + 8], [0, 1], clamp) : undefined;
  const flash = interpolate(frame, [F.schedule + 2, F.schedule + 8], [0, 1], clamp);

  // Scroll keyframes (CSS px of the page), tuned per format.
  const keys = v ? [0, 0, 150, 150, 900, 900, 1760] : [0, 0, 150, 150, 1010, 1010, 1820];
  const scrollY = interpolate(
    frame,
    [0, F.typeShared - 14, F.typeShared, F.upload + 12, F.own - 4, F.ownMedia + 14, F.schedule - 16],
    keys,
    { ...clamp, easing: ease },
  );
  const enter = interpolate(frame, [0, 12], [80, 0], { ...clamp, easing: Easing.bezier(0.16, 1, 0.3, 1) });

  const keyTicks: number[] = [];
  for (let f = F.typeShared; f < F.typeShared + SHARED_TEXT.length / CHARS; f += 3) keyTicks.push(f);
  for (let f = F.typeOwn; f < F.typeOwn + X_TEXT.length / CHARS; f += 3) keyTicks.push(f);

  const cardIn = (id: AccId) => interpolate(frame, [selectedAt(id) + 2, selectedAt(id) + 12], [0, 1], { ...clamp, easing: Easing.bezier(0.16, 1, 0.3, 1) });
  const valid = (id: AccId) => frame >= selectedAt(id) + 10 && (id !== "x" || !own || ownText.length > 0);

  return (
    <AbsoluteFill style={{ background: C.wafer }}>
      <Sequence from={F.group} layout="none"><Audio src={staticFile("sfx/click.wav")} /></Sequence>
      <Sequence from={F.group + 2} layout="none"><Audio src={staticFile("sfx/pop.wav")} volume={0.6} /></Sequence>
      <Sequence from={F.single} layout="none"><Audio src={staticFile("sfx/click.wav")} /></Sequence>
      <Sequence from={F.upload} layout="none"><Audio src={staticFile("sfx/pop.wav")} volume={0.7} /></Sequence>
      <Sequence from={F.own} layout="none"><Audio src={staticFile("sfx/click.wav")} /></Sequence>
      <Sequence from={F.ownMedia} layout="none"><Audio src={staticFile("sfx/pop.wav")} volume={0.7} /></Sequence>
      <Sequence from={F.schedule} layout="none"><Audio src={staticFile("sfx/click.wav")} /></Sequence>
      <Sequence from={F.schedule + 3} layout="none"><Audio src={staticFile("sfx/ding.wav")} volume={0.8} /></Sequence>
      {keyTicks.map((f) => (
        <Sequence key={f} from={f} layout="none"><Audio src={staticFile("sfx/key.wav")} volume={0.45} /></Sequence>
      ))}

      <Caption
        kicker="compose"
        lines={[
          { at: 0, text: "One click picks a whole group." },
          { at: F.single - 14, text: "Or pick accounts one by one." },
          { at: F.typeShared + 4, text: "Write once…" },
          { at: F.own - 8, text: "…or give each account its own text and media." },
          { at: F.schedule - 22, text: "Pick a time. Schedule." },
        ]}
      />

      <AppWindow
        page="compose"
        path="/compose"
        {...st}
        scrollY={scrollY}
        style={{ translate: `0 ${enter}px` }}
        overlay={frame >= F.schedule + 2 ? <Flash progress={flash}>Scheduled</Flash> : null}
      >
        <H1>Write a post</H1>
        <Sect lead>
          <SectHead>
            <H2>Accounts</H2>
          </SectHead>
          <div style={{ display: "flex", flexWrap: "wrap", gap: S.xs, margin: `0 0 ${S.xs}px` }}>
            {GROUPS.map((g, i) => (
              <span key={g.name} style={{ position: "relative" }}>
                <Chip group>
                  {g.name} ({g.members.length})
                </Chip>
                {i === 0 ? <Cursor from={4} clickAt={F.group} x="55%" y="60%" dx={300} dy={260} outAt={F.group + 6} /> : null}
              </span>
            ))}
          </div>
          <div style={{ display: "flex", flexWrap: "wrap", gap: S.xs, margin: `0 0 ${S.xs}px` }}>
            {ACCOUNTS.map((a) => (
              <span key={a.id} style={{ position: "relative" }}>
                <Chip on={frame >= selectedAt(a.id)}>
                  {a.name} · {a.connector}
                </Chip>
                {a.id === "nsx" ? <Cursor from={F.group + 14} clickAt={F.single} x="55%" y="60%" dx={-260} dy={120} outAt={F.single + 8} /> : null}
              </span>
            ))}
          </div>
        </Sect>

        <Sect>
          <Label style={{ margin: 0 }}>Text for every account</Label>
          <Field area minHeight={160} fontSize={T.lg} placeholder="What do you want to say?" caret={frame >= F.typeShared - 4 && frame < F.own} focus={frame >= F.typeShared - 4 && frame < F.own}>
            {shared}
          </Field>
          {frame >= F.upload ? (
            <div style={{ display: "flex", gap: S.xs, margin: `${S.xs}px 0` }}>
              <Figure name="launch.png" appear={uploaded} alt="The Sendcast logo" />
            </div>
          ) : null}
          <Upload />
        </Sect>

        {(["li", "x", "site", "nsx"] as AccId[]).map((id) => {
          const a = ACCOUNTS.find((x) => x.id === id)!;
          if (frame < selectedAt(id)) return null;
          const isX = id === "x" || id === "nsx";
          const limit = a.connector === "LinkedIn" ? 3000 : a.connector === "X" ? 280 : 1000000;
          const text = id === "x" && own ? ownText : shared;
          return (
            <Card
              key={id}
              name={a.name}
              connector={a.connector}
              appear={cardIn(id)}
              valid={valid(id)}
              counter={text.length ? count(text, limit) : ""}
              own={id === "x" && own}
              ownText={ownText}
              ownCaret={id === "x" && own && frame < F.ownMedia}
              ownMedia={id === "x" ? ownMedia : undefined}
              thread={isX}
              inserts={id === "site" && frame >= F.upload}
              previewText={text}
              attached={id === "x" && own ? (ownMedia !== undefined ? 1 : undefined) : frame >= F.upload ? 1 : undefined}
              cursor={id === "x" ? <Cursor from={F.own - 16} clickAt={F.own} x="9px" y="22px" dx={-240} dy={160} outAt={F.own + 6} /> : null}
            />
          );
        })}

        <Sect>
          <div style={{ display: "flex", flexWrap: "wrap", alignItems: "flex-end", gap: `${S.xs}px ${S.md}px` }}>
            <div style={{ flex: "0 1 288px", fontSize: T.sm, fontWeight: 500 }}>
              When
              <Field>
                <span style={{ fontVariantNumeric: "tabular-nums" }}>12/09/2026, 09:30</span>
              </Field>
            </div>
            <span style={{ paddingBottom: S.xs, fontSize: T.sm, color: C.muted, fontFamily: FONT_MONO }}>UTC</span>
          </div>
          <div style={{ display: "flex", flexWrap: "wrap", gap: S.xs, alignItems: "center", marginTop: S.md }}>
            <span style={{ position: "relative" }}>
              <Button kind="signal" pressed={frame >= F.schedule && frame < F.schedule + 4 ? 1 : 0} hover={frame >= F.schedule - 4 && frame < F.schedule + 10}>
                Schedule
              </Button>
              <Cursor from={F.schedule - 18} clickAt={F.schedule} x="60%" y="60%" dx={220} dy={120} />
            </span>
            <Button kind="secondary">Publish now</Button>
            <Button kind="secondary">Save draft</Button>
          </div>
        </Sect>
      </AppWindow>
    </AbsoluteFill>
  );
};

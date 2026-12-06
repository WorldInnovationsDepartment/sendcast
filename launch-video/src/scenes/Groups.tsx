// templates/groups.html: the new-group form, then one section per group with its rename and
// delete buttons and a checkbox per account.
import React from "react";
import { AbsoluteFill, interpolate, Sequence, staticFile, useCurrentFrame } from "remotion";
import { Audio } from "@remotion/media";
import { C } from "../brand/tokens";
import { AppWindow } from "../components/AppWindow";
import { Caption, useStage } from "../components/Caption";
import { Button, Check, Cursor, Field, H1, S, Sect, T } from "../components/ui";
import { ACCOUNTS, GROUPS } from "../screens/data";

const TICK_AT = [34, 46];

export const Groups: React.FC = () => {
  const frame = useCurrentFrame();
  const st = useStage();
  const enter = interpolate(frame, [0, 12], [80, 0], { extrapolateRight: "clamp", easing: (t) => 1 - Math.pow(1 - t, 3) });

  return (
    <AbsoluteFill style={{ background: C.wafer }}>
      {TICK_AT.map((f) => (
        <Sequence key={f} from={f} layout="none"><Audio src={staticFile("sfx/click.wav")} /></Sequence>
      ))}
      <Caption kicker="groups" lines={[{ at: 0, text: "Put accounts in groups." }, { at: 52, text: "“Personal”, “Music”, anything." }]} />
      <AppWindow page="groups" path="/groups" {...st} style={{ translate: `0 ${enter}px` }}>
        <H1>Groups</H1>
        <Sect lead>
          <div style={{ display: "flex", flexWrap: "wrap", gap: S.xs, alignItems: "center", maxWidth: 576 }}>
            <div style={{ flex: "1 1 224px" }}>
              <Field placeholder="New group, for example Music" style={{ marginTop: 0 }} />
            </div>
            <Button>Create</Button>
          </div>
        </Sect>
        {GROUPS.map((g) => (
          <Sect key={g.name}>
            <div style={{ display: "flex", flexWrap: "wrap", gap: S.xs, alignItems: "center", maxWidth: 576 }}>
              <div style={{ flex: "1 1 224px" }}>
                <Field style={{ marginTop: 0 }}>{g.name}</Field>
              </div>
              <Button kind="secondary">Rename</Button>
              <Button kind="danger">Delete</Button>
            </div>
            <ul style={{ listStyle: "none", padding: 0, margin: `${S.sm}px 0 0`, display: "flex", flexWrap: "wrap", gap: `0 ${S.lg}px` }}>
              {ACCOUNTS.map((a) => {
                const member = g.members.includes(a.id);
                const idx = g.name === "Music" ? g.members.indexOf(a.id) : -1;
                const on = member && (idx < 0 || frame >= TICK_AT[idx]);
                return (
                  <li key={a.id} style={{ position: "relative" }}>
                    <span style={{ display: "inline-flex", alignItems: "center", minHeight: 44, fontSize: T.md }}>
                      <Check on={on} />
                      {a.name}
                    </span>
                    {idx === 0 ? <Cursor from={12} clickAt={TICK_AT[0]} x="9px" y="22px" dx={260} dy={180} outAt={TICK_AT[0] + 2} /> : null}
                    {idx === 1 ? <Cursor from={TICK_AT[0] + 2} clickAt={TICK_AT[1]} x="9px" y="22px" dx={-140} dy={0} outAt={70} /> : null}
                  </li>
                );
              })}
            </ul>
          </Sect>
        ))}
      </AppWindow>
    </AbsoluteFill>
  );
};

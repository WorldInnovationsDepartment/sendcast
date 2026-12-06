// Bars 17–18: two groups, two sets of channels. On beat 2 of each bar the group is pressed,
// its channels light up on sixteenths, and on the next beat each one's grain leaves in Signal.
import React from "react";
import { AbsoluteFill, Easing, interpolate } from "remotion";
import { C, FONT_BODY, useLayout } from "../brand/tokens";
import { bar, beat } from "../beat";
import { Kicker, punch, useG } from "../components/Kinetic";
import { MUSIC, PERSONAL } from "../screens/platforms";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

const Lane: React.FC<{ g: number; group: { name: string; members: string[] }; appear: number; click: number; v: boolean }> = ({ g, group, appear, click, v }) => {
  const fs = v ? 38 : 40;
  const a = punch(g, appear, 5);
  const pressed = g >= click;
  const dip = interpolate(g, [click - 1, click + 1, click + 4], [1, 0.9, 1], clamp);
  const ring = interpolate(g, [click, click + 10], [0, 1], clamp);
  return (
    <div style={{ display: "flex", flexDirection: v ? "column" : "row", alignItems: v ? "flex-start" : "center", gap: v ? 34 : 50, opacity: g >= appear ? 1 : 0, translate: `${(1 - a) * -80}px 0` }}>
      <span style={{ position: "relative", flex: "none" }}>
        <span
          style={{
            display: "inline-flex",
            alignItems: "center",
            padding: `${fs * 0.42}px ${fs * 0.7}px`,
            border: `2px dashed ${pressed ? C.sand : C.edge}`,
            borderRadius: 3,
            background: pressed ? C.sand : "transparent",
            color: pressed ? C.wafer : C.sand,
            fontFamily: FONT_BODY,
            fontWeight: 600,
            fontSize: fs * 1.15,
            whiteSpace: "nowrap",
            scale: String(dip),
          }}
        >
          {group.name} ({group.members.length})
        </span>
        {g >= click && ring < 1 ? (
          <span style={{ position: "absolute", inset: -10, border: `3px solid ${C.sand}`, borderRadius: 6, opacity: 1 - ring, scale: String(1 + ring * 0.25) }} />
        ) : null}
      </span>
      {!v ? (
        <span style={{ flex: "none", width: 70, height: 2, background: pressed ? C.sand : C.dim }} />
      ) : null}
      <div style={{ display: "flex", flexWrap: "wrap", gap: v ? "14px 14px" : "16px 16px" }}>
        {group.members.map((m, i) => {
          const lit = g >= click + beat(0.25 * (i + 1));
          const leaveAt = click + beat(1) + beat(0.25 * i);
          const leave = interpolate(g, [leaveAt, leaveAt + 8], [0, 1], { ...clamp, easing: Easing.bezier(0.16, 1, 0.3, 1) });
          const sending = g >= leaveAt && leave < 1;
          const gs = fs * 0.34;
          const pop = lit ? punch(g, click + beat(0.25 * (i + 1)), 4) : 1;
          return (
            <span
              key={m}
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: fs * 0.42,
                padding: `${fs * 0.34}px ${fs * 0.55}px ${fs * 0.34}px ${fs * 0.42}px`,
                border: `2px solid ${lit ? C.sand : C.dim}`,
                borderRadius: 3,
                color: C.sand,
                fontFamily: FONT_BODY,
                fontSize: fs,
                lineHeight: 1,
                whiteSpace: "nowrap",
                scale: String(1.25 - 0.25 * pop),
              }}
            >
              <span style={{ position: "relative", width: gs, height: gs, display: "block", flex: "none" }}>
                <i
                  style={{
                    position: "absolute",
                    inset: 0,
                    borderRadius: 2,
                    background: !lit ? C.dim : sending ? C.signal : C.sand,
                    translate: g >= leaveAt ? `${gs * 1.25 * Math.min(1, leave / 0.75)}px ${-gs * 1.25 * Math.min(1, leave / 0.75)}px` : "0 0",
                    display: "block",
                  }}
                />
              </span>
              {m}
            </span>
          );
        })}
      </div>
    </div>
  );
};

export const Channels: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  return (
    <AbsoluteFill>
      <Kicker kicker="groups" start={start} lines={[{ at: bar(17), text: "One click. The whole group." }, { at: bar(18), text: "Another group. Other channels." }]} />
      <div style={{ position: "absolute", left: v ? 80 : 120, right: v ? 60 : 100, top: v ? 560 : 340, display: "flex", flexDirection: "column", gap: v ? 110 : 120 }}>
        <Lane g={g} v={v} group={PERSONAL} appear={bar(17)} click={beat(65)} />
        <Lane g={g} v={v} group={MUSIC} appear={beat(66)} click={beat(69)} />
      </div>
    </AbsoluteFill>
  );
};

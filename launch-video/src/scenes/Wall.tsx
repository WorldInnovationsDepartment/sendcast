// Bars 13–16, the drop: the 34 connector names slam in over six beats as grain chips while the
// counter ticks to 34; bar 15 pulses on every beat; bar 16 lights up two groups.
import React from "react";
import { AbsoluteFill } from "remotion";
import { C, FONT_BODY, FONT_MONO, useLayout } from "../brand/tokens";
import { bar, beat, hit } from "../beat";
import { Burst, punch, useG } from "../components/Kinetic";
import { MUSIC, PERSONAL, PLATFORMS } from "../screens/platforms";

const appearAt = (i: number) => beat(48 + (i * 6) / PLATFORMS.length);
const LAND = beat(54);

export const Wall: React.FC<{ start: number }> = ({ start }) => {
  const g = useG(start);
  const { v } = useLayout();
  const shown = PLATFORMS.filter((_, i) => g >= appearAt(i)).length;
  const land = punch(g, LAND, 6);
  const beatPulse = g >= bar(15) && g < bar(16) ? hit(g, 6) : 0;
  const groupsOn = g >= bar(16);
  const fs = v ? 44 : 38;

  const headline = g < bar(15) ? "platforms" : g < bar(16) ? "platforms. One post." : "platforms. Your groups.";

  return (
    <AbsoluteFill>
      <Burst start={start} at={bar(13)} x="50%" y="55%" count={50} spread={v ? 700 : 1000} size={v ? 24 : 22} />
      <Burst start={start} at={LAND} x={v ? "20%" : "12%"} y={v ? "12%" : "13%"} count={20} spread={260} size={14} />
      {/* counter */}
      <div style={{ position: "absolute", left: v ? 80 : 120, top: v ? 130 : 50, display: "flex", alignItems: "baseline", gap: v ? 24 : 30, flexWrap: "wrap" }}>
        <span style={{ fontFamily: FONT_MONO, fontWeight: 600, fontSize: v ? 190 : 170, lineHeight: 1, color: C.sand, letterSpacing: "-0.04em", scale: String(g >= LAND ? 1.25 - 0.25 * land : 1), transformOrigin: "0% 70%", display: "inline-block", minWidth: "1.25em" }}>
          {String(shown).padStart(2, "0")}
        </span>
        <span style={{ fontFamily: FONT_BODY, fontWeight: 600, fontSize: v ? 72 : 76, letterSpacing: "-0.025em", color: C.sand }}>{headline}</span>
      </div>
      {/* the wall */}
      <div
        style={{
          position: "absolute",
          left: v ? 60 : 110,
          right: v ? 60 : 110,
          top: v ? 470 : 300,
          display: "flex",
          flexWrap: "wrap",
          justifyContent: "center",
          alignContent: "flex-start",
          gap: v ? "22px 16px" : "18px 16px",
          scale: String(1 + 0.025 * beatPulse),
        }}
      >
        {PLATFORMS.map((name, i) => {
          const at = appearAt(i);
          if (g < at) return <span key={name} style={{ visibility: "hidden" }}><Chip name={name} fs={fs} /></span>;
          const p = punch(g, at, 4);
          const flash = g - at < 3;
          const personal = PERSONAL.members.includes(name);
          const music = MUSIC.members.includes(name);
          const lit = groupsOn && ((personal && g >= bar(16)) || (music && g >= beat(62)));
          const dimmed = groupsOn && !personal && !music;
          return (
            <span key={name} style={{ display: "inline-block", scale: String(1.4 - 0.4 * p), opacity: dimmed ? 0.22 : 1 }}>
              <Chip name={name} fs={fs} on={flash || lit} dashed={lit && music} />
            </span>
          );
        })}
      </div>
      {groupsOn ? (
        <div style={{ position: "absolute", left: v ? 80 : 120, right: v ? 80 : 120, bottom: v ? 120 : 50, display: "flex", gap: 30, justifyContent: "center", flexWrap: "wrap" }}>
          <GroupTag label={`${PERSONAL.name} (${PERSONAL.members.length})`} g={g} at={bar(16)} fs={v ? 44 : 40} />
          <GroupTag label={`${MUSIC.name} (${MUSIC.members.length})`} g={g} at={beat(62)} fs={v ? 44 : 40} />
        </div>
      ) : null}
    </AbsoluteFill>
  );
};

// A composer chip at video size: one grain, the platform's display name.
const Chip: React.FC<{ name: string; fs: number; on?: boolean; dashed?: boolean }> = ({ name, fs, on, dashed }) => (
  <span
    style={{
      display: "inline-flex",
      alignItems: "center",
      gap: fs * 0.4,
      padding: `${fs * 0.34}px ${fs * 0.55}px ${fs * 0.34}px ${fs * 0.42}px`,
      border: `2px ${dashed ? "dashed" : "solid"} ${on ? C.sand : C.dim}`,
      borderRadius: 3,
      background: on ? C.sand : C.wafer,
      color: on ? C.wafer : C.sand,
      fontFamily: FONT_BODY,
      fontSize: fs,
      lineHeight: 1,
      whiteSpace: "nowrap",
    }}
  >
    <i style={{ width: fs * 0.32, height: fs * 0.32, borderRadius: 2, background: on ? C.wafer : C.sand, display: "block", flex: "none" }} />
    {name}
  </span>
);

const GroupTag: React.FC<{ label: string; g: number; at: number; fs: number }> = ({ label, g, at, fs }) => {
  const p = punch(g, at, 4);
  return (
    <span
      style={{
        opacity: g >= at ? 1 : 0,
        scale: String(1.4 - 0.4 * p),
        padding: `${fs * 0.3}px ${fs * 0.6}px`,
        border: `2px dashed ${C.sand}`,
        borderRadius: 3,
        fontFamily: FONT_BODY,
        fontWeight: 600,
        fontSize: fs,
        color: C.sand,
      }}
    >
      {label}
    </span>
  );
};

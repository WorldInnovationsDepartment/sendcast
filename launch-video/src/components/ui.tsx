// React rebuilds of the web screens' parts, value for value from static/app.css (dark mode).
// Sizes are CSS px at the app's own scale (1rem = 16px); AppWindow scales the whole page.
import React from "react";
import { Easing, interpolate, useCurrentFrame } from "remotion";
import { C, FONT_BODY, FONT_MONO } from "../brand/tokens";

export const T = { xs: 12.64, sm: 14.22, md: 16, lg: 18, xl: 20.26, x2: 22.78 }; // --text-*
export const S = { x3s: 2, x2s: 4, xs: 8, sm: 12, md: 16, lg: 24, xl: 40, x2l: 64 }; // --space-*

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

export const H1: React.FC<{ children: React.ReactNode; style?: React.CSSProperties }> = ({ children, style }) => (
  <h1 style={{ margin: `0 0 ${S.lg}px`, fontFamily: FONT_BODY, fontWeight: 600, fontSize: T.x2, letterSpacing: "-0.01em", lineHeight: 1.2, ...style }}>{children}</h1>
);
export const H2: React.FC<{ children: React.ReactNode; style?: React.CSSProperties }> = ({ children, style }) => (
  <h2 style={{ margin: 0, fontFamily: FONT_BODY, fontWeight: 600, fontSize: T.lg, letterSpacing: "-0.01em", lineHeight: 1.2, ...style }}>{children}</h2>
);

// .sect: flat, divided by hairlines. `lead` drops the top rule (.lead-sect).
export const Sect: React.FC<{ children: React.ReactNode; lead?: boolean; style?: React.CSSProperties }> = ({ children, lead, style }) => (
  <section style={{ padding: lead ? `0 0 ${S.lg}px` : `${S.lg}px 0`, borderTop: lead ? "none" : `1px solid ${C.dim}`, minWidth: 0, ...style }}>{children}</section>
);
export const SectHead: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <div style={{ display: "flex", flexWrap: "wrap", alignItems: "baseline", gap: `${S.xs}px ${S.md}px`, marginBottom: S.sm }}>{children}</div>
);

type BtnKind = "primary" | "secondary" | "signal" | "danger";
export const Button: React.FC<{
  children: React.ReactNode;
  kind?: BtnKind;
  small?: boolean;
  pressed?: number; // 0..1, the :active nudge
  hover?: boolean;
  style?: React.CSSProperties;
}> = ({ children, kind = "primary", small, pressed = 0, hover, style }) => {
  const look: Record<BtnKind, React.CSSProperties> = {
    primary: { background: C.sand, borderColor: C.sand, color: C.wafer },
    secondary: { background: hover ? C.panel : "transparent", borderColor: hover ? C.sand : C.edge, color: C.sand },
    signal: { background: C.signal, borderColor: hover ? C.sand : C.signal, color: C.wafer },
    danger: { background: "transparent", borderColor: C.bad, color: C.bad },
  };
  return (
    <span
      style={{
        position: "relative",
        display: "inline-flex",
        alignItems: "center",
        justifyContent: "center",
        gap: S.xs,
        minHeight: small ? 32 : 36,
        padding: small ? `0 ${S.sm}px` : `0 ${S.md}px`,
        border: "1px solid",
        borderRadius: 2,
        fontFamily: FONT_BODY,
        fontSize: small ? T.xs : T.sm,
        fontWeight: 600,
        lineHeight: 1,
        whiteSpace: "nowrap",
        translate: `0 ${pressed}px`,
        ...look[kind],
        ...style,
      }}
    >
      {children}
    </span>
  );
};

export type GrainState = "queued" | "sent" | "failed" | "empty";

// .grain inside a .strip: 8px grains, 2px gap, a sent grain sits one pitch (10px) up and right.
// `leave` (0..1) plays the CSS `leave` keyframes: Signal on the grid, moves, then turns Sand.
export const Grain: React.FC<{ state: GrainState; leave?: number; onInk?: boolean }> = ({ state, leave, onInk }) => {
  const base: React.CSSProperties = { display: "block", flex: "none", width: 8, height: 8, borderRadius: 1, background: onInk ? C.wafer : C.sand };
  if (state === "empty") return <i style={{ ...base, background: C.dim }} />;
  if (state === "failed") return <i style={{ ...base, background: "transparent", boxShadow: `inset 0 0 0 2px ${C.bad}` }} />;
  if (state === "sent") {
    const l = leave ?? 1;
    const move = interpolate(l, [0, 0.75], [0, 1], { ...clamp, easing: Easing.bezier(0.16, 1, 0.3, 1) });
    const signal = leave !== undefined && l < 0.999;
    return <i style={{ ...base, translate: `${10 * move}px ${-10 * move}px`, background: signal ? C.signal : C.sand }} />;
  }
  return <i style={base} />;
};

export const Strip: React.FC<{ grains: GrainState[]; leaves?: (number | undefined)[]; style?: React.CSSProperties }> = ({ grains, leaves, style }) => (
  <span style={{ display: "inline-flex", gap: 2, padding: "10px 10px 0 0", verticalAlign: "middle", lineHeight: 0, ...style }}>
    {grains.map((g, i) => (
      <Grain key={i} state={g} leave={leaves?.[i]} />
    ))}
  </span>
);

// .chip: account and group buttons in the composer. Pressed chips go inverse.
export const Chip: React.FC<{ children: React.ReactNode; on?: boolean; group?: boolean; style?: React.CSSProperties }> = ({ children, on, group, style }) => (
  <span
    style={{
      position: "relative",
      display: "inline-flex",
      alignItems: "center",
      gap: S.xs,
      minHeight: 36,
      padding: group ? `0 ${S.sm}px` : `0 ${S.sm}px 0 ${S.xs}px`,
      border: `1px ${group ? "dashed" : "solid"} ${on ? C.sand : C.dim}`,
      borderRadius: 2,
      background: on ? C.sand : "transparent",
      color: on ? C.wafer : C.sand,
      fontFamily: FONT_BODY,
      fontSize: T.sm,
      fontWeight: 400,
      lineHeight: 1,
      whiteSpace: "nowrap",
      ...style,
    }}
  >
    {!group && (
      <span style={{ display: "inline-flex", lineHeight: 0 }}>
        {on ? <Grain state="queued" onInk /> : <Grain state="empty" />}
      </span>
    )}
    {children}
  </span>
);

export const Badge: React.FC<{ state: string; children?: React.ReactNode }> = ({ state, children }) => {
  const ink = ["ok", "published", "connected"].includes(state);
  const bad = ["failed", "needs_attention", "reconnect_required"].includes(state);
  const dashed = ["partial", "publishing", "processing", "reconnect_soon", "caution"].includes(state);
  return (
    <span
      style={{
        display: "inline-flex",
        alignItems: "center",
        minHeight: 22,
        padding: `0 ${S.x2s}px`,
        border: `1px ${dashed ? "dashed" : "solid"} ${bad ? C.bad : dashed ? C.edge : "transparent"}`,
        borderRadius: 2,
        fontFamily: FONT_MONO,
        fontSize: T.xs,
        lineHeight: 1,
        whiteSpace: "nowrap",
        color: bad ? C.bad : ink || dashed ? C.sand : C.muted,
      }}
    >
      {children ?? state.replace(/_/g, " ")}
    </span>
  );
};

// input[type=checkbox]: 18px, Sand fill with a 3px well-coloured inset when checked.
export const Check: React.FC<{ on: boolean }> = ({ on }) => (
  <span
    style={{
      display: "inline-block",
      flex: "none",
      width: 18,
      height: 18,
      marginRight: S.xs,
      border: `1px solid ${on ? C.sand : C.edge}`,
      borderRadius: 2,
      background: on ? C.sand : C.well,
      boxShadow: on ? `inset 0 0 0 3px ${C.well}` : "none",
      verticalAlign: -3,
    }}
  />
);

export const Label: React.FC<{ children: React.ReactNode; style?: React.CSSProperties }> = ({ children, style }) => (
  <div style={{ display: "block", margin: `0 0 ${S.md}px`, fontSize: T.sm, fontWeight: 500, ...style }}>{children}</div>
);

// input / textarea: 1px Edge border on the well, 2px radius.
export const Field: React.FC<{
  children?: React.ReactNode;
  placeholder?: string;
  area?: boolean;
  minHeight?: number;
  fontSize?: number;
  caret?: boolean;
  focus?: boolean;
  style?: React.CSSProperties;
}> = ({ children, placeholder, area, minHeight, fontSize = T.md, caret, focus, style }) => {
  const frame = useCurrentFrame();
  const empty = children === undefined || children === "";
  return (
    <div
      style={{
        display: "block",
        width: "100%",
        minHeight: minHeight ?? (area ? 96 : 36),
        marginTop: S.x2s,
        padding: `${S.xs}px ${S.sm}px`,
        border: `1px solid ${C.edge}`,
        outline: focus ? `2px solid ${C.sand}` : "none",
        outlineOffset: -1,
        borderRadius: 2,
        background: C.well,
        fontFamily: FONT_BODY,
        fontSize,
        fontWeight: 400,
        lineHeight: area ? 1.5 : 1.25,
        color: empty ? C.muted : C.sand,
        whiteSpace: "pre-wrap",
        overflowWrap: "anywhere",
        ...style,
      }}
    >
      {empty ? placeholder : children}
      {caret && Math.floor(frame / 8) % 2 === 0 ? <span style={{ display: "inline-block", width: 2, height: "1.1em", background: C.sand, verticalAlign: "-0.15em", marginLeft: 1 }} /> : null}
    </div>
  );
};

export const Muted: React.FC<{ children: React.ReactNode; small?: boolean; style?: React.CSSProperties }> = ({ children, small, style }) => (
  <span style={{ color: C.muted, fontSize: small ? T.sm : undefined, ...style }}>{children}</span>
);
export const Mono: React.FC<{ children: React.ReactNode; style?: React.CSSProperties }> = ({ children, style }) => (
  <span style={{ fontFamily: FONT_MONO, fontVariantNumeric: "tabular-nums", ...style }}>{children}</span>
);

// Typewriter helper: how much of `text` is typed at `frame`.
export const typed = (text: string, frame: number, start: number, charsPerFrame = 1.6) =>
  text.slice(0, Math.max(0, Math.min(text.length, Math.floor((frame - start) * charsPerFrame))));

// A pointer that glides in from an offset to its parent's anchor point, and presses at `clickAt`.
export const Cursor: React.FC<{ from: number; clickAt: number; dx?: number; dy?: number; x?: string; y?: string; outAt?: number }> = ({
  from,
  clickAt,
  dx = 220,
  dy = 160,
  x = "60%",
  y = "60%",
  outAt,
}) => {
  const frame = useCurrentFrame();
  if (frame < from) return null;
  const t = interpolate(frame, [from, clickAt - 3], [0, 1], { ...clamp, easing: Easing.bezier(0.33, 0, 0.2, 1) });
  const press = interpolate(frame, [clickAt - 2, clickAt, clickAt + 4], [1, 0.82, 1], clamp);
  const ring = interpolate(frame, [clickAt, clickAt + 10], [0, 1], clamp);
  const fade = outAt !== undefined ? interpolate(frame, [outAt, outAt + 6], [1, 0], clamp) : 1;
  const appear = interpolate(frame, [from, from + 4], [0, 1], clamp);
  return (
    <div style={{ position: "absolute", left: x, top: y, width: 0, height: 0, zIndex: 50, opacity: fade * appear, pointerEvents: "none" }}>
      {frame >= clickAt && ring < 1 ? (
        <div
          style={{
            position: "absolute",
            left: -18,
            top: -18,
            width: 36,
            height: 36,
            borderRadius: "50%",
            border: `2px solid ${C.sand}`,
            opacity: 1 - ring,
            scale: String(0.4 + ring),
          }}
        />
      ) : null}
      <svg
        width={22}
        height={28}
        viewBox="0 0 22 28"
        style={{ position: "absolute", left: -2, top: -2, translate: `${dx * (1 - t)}px ${dy * (1 - t)}px`, scale: String(press), transformOrigin: "2px 2px", filter: "drop-shadow(0 2px 3px rgba(0,0,0,0.5))" }}
      >
        <path d="M2 2 L2 22 L7.5 17 L11 25.5 L14.5 24 L11 15.8 L18.5 15.8 Z" fill={C.sand} stroke={C.wafer} strokeWidth={1.6} strokeLinejoin="round" />
      </svg>
    </div>
  );
};

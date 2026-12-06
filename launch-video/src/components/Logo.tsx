import React from "react";
import { Easing, interpolate, random, useCurrentFrame } from "remotion";
import { C } from "../brand/tokens";
import { LOGO } from "../brand/logo-data";

type Kind = keyof typeof LOGO;

// The logo drawn from the master files' own grain positions. With `assembleAt` the grains fly in
// onto the grid, then the leaving grain leaves: one pitch up and right, in Signal. At rest it is
// exactly the -dark master.
export const Logo: React.FC<{
  kind: Kind;
  width: number;
  assembleAt?: number;
  spread?: number; // frames over which the grains start
  dur?: number; // frames each grain takes to land
  leaveAfter?: number; // frames from assembleAt until the leaving grain leaves
  style?: React.CSSProperties;
}> = ({ kind, width, assembleAt, spread = 18, dur = 12, leaveAfter = 30, style }) => {
  const frame = useCurrentFrame();
  const d = LOGO[kind];
  const pitch = d.grain * 1.25;
  const anim = assembleAt !== undefined;
  const leaveStart = (assembleAt ?? 0) + leaveAfter;

  return (
    <svg viewBox={`0 0 ${d.w} ${d.h}`} width={width} height={(width * d.h) / d.w} style={{ overflow: "visible", ...style }}>
      {d.rects.map(([x, y, lead], i) => {
        if (lead) {
          const t = anim
            ? interpolate(frame, [leaveStart, leaveStart + 8], [0, 1], {
                extrapolateLeft: "clamp",
                extrapolateRight: "clamp",
                easing: Easing.bezier(0.16, 1, 0.3, 1),
              })
            : 1;
          const op = anim ? interpolate(frame, [Math.min(leaveStart - 2, (assembleAt ?? 0) + spread), leaveStart - 1], [0, 1], { extrapolateLeft: "clamp", extrapolateRight: "clamp" }) : 1;
          return (
            <rect key={i} x={x - pitch * (1 - t)} y={y + pitch * (1 - t)} width={d.grain} height={d.grain} rx={d.rx} fill={C.signal} opacity={op} />
          );
        }
        const delay = (assembleAt ?? 0) + Math.floor(random(`d${i}`) * spread);
        const p = anim
          ? interpolate(frame, [delay, delay + dur], [0, 1], {
              extrapolateLeft: "clamp",
              extrapolateRight: "clamp",
              easing: Easing.bezier(0.16, 1, 0.3, 1),
            })
          : 1;
        const ox = (random(`x${i}`) - 0.5) * d.w * 0.6 * (1 - p);
        const oy = (random(`y${i}`) - 0.5) * d.h * 2.4 * (1 - p);
        return <rect key={i} x={x + ox} y={y + oy} width={d.grain} height={d.grain} rx={d.rx} fill={C.sand} opacity={p} />;
      })}
    </svg>
  );
};

// The 24 px symbol used as the "home" link in the app's top bar (templates/symbol.html).
export const Symbol: React.FC<{ size: number }> = ({ size }) => {
  const d = LOGO.symbol;
  return (
    <svg viewBox="0 0 256 256" width={size} height={size}>
      {d.rects.map(([x, y, lead], i) => (
        <rect key={i} x={x} y={y} width={32} height={32} rx={3.84} fill={lead ? C.signal : C.sand} />
      ))}
    </svg>
  );
};

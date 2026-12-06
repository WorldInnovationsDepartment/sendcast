// templates/accounts.html: the connected accounts as .rows, then "Connect an account" with one
// row per connector.
import React from "react";
import { AbsoluteFill, Easing, interpolate, Sequence, staticFile, useCurrentFrame } from "remotion";
import { Audio } from "@remotion/media";
import { C, useLayout } from "../brand/tokens";
import { AppWindow } from "../components/AppWindow";
import { Caption, useStage } from "../components/Caption";
import { Badge, Button, H1, H2, Muted, S, Sect, SectHead, T } from "../components/ui";
import { ACCOUNTS, CONNECTORS } from "../screens/data";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const HL = [40, 56, 72]; // LinkedIn, X, Site light up

const Row: React.FC<{ phone: boolean; first?: boolean; children: React.ReactNode; style?: React.CSSProperties }> = ({ phone, first, children, style }) => (
  <li
    style={{
      display: "grid",
      gridTemplateColumns: phone ? "minmax(0, 1fr)" : "208px minmax(0, 1fr) auto",
      gap: `${S.xs}px ${S.md}px`,
      alignItems: "center",
      padding: `${S.sm}px 0`,
      borderTop: first ? "none" : `1px solid ${C.dim}`,
      ...style,
    }}
  >
    {children}
  </li>
);

export const Accounts: React.FC = () => {
  const frame = useCurrentFrame();
  const { v } = useLayout();
  const st = useStage();
  const phone = st.logicalWidth < 700 + 1;
  const scrollY = interpolate(frame, [22, 38], [0, v ? 540 : 330], { ...clamp, easing: Easing.bezier(0.45, 0, 0.2, 1) });
  const enter = interpolate(frame, [0, 12], [80, 0], { ...clamp, easing: Easing.bezier(0.16, 1, 0.3, 1) });

  return (
    <AbsoluteFill style={{ background: C.wafer }}>
      {HL.map((f) => (
        <Sequence key={f} from={f} layout="none"><Audio src={staticFile("sfx/pop.wav")} volume={0.7} /></Sequence>
      ))}
      <Caption
        kicker="connectors"
        lines={[
          { at: 0, text: "Posts where you post." },
          { at: HL[0] - 4, text: "LinkedIn." },
          { at: HL[1] - 4, text: "LinkedIn. X." },
          { at: HL[2] - 4, text: "LinkedIn. X. Your own site, via git." },
        ]}
      />
      <AppWindow page="accounts" path="/accounts" {...st} scrollY={scrollY} style={{ translate: `0 ${enter}px` }}>
        <H1>Accounts</H1>
        <Sect lead>
          <SectHead>
            <H2>Connected</H2>
          </SectHead>
          <ul style={{ listStyle: "none", margin: 0, padding: 0 }}>
            {ACCOUNTS.map((a, i) => (
              <Row key={a.id} phone={phone} first={i === 0}>
                <span>
                  <Badge state="ok" />
                </span>
                <span style={{ minWidth: 0 }}>
                  <span style={{ fontWeight: 600 }}>{a.name}</span> <Muted>{a.connector}</Muted>
                  <span style={{ display: "block", fontSize: T.sm, color: C.muted }}>Groups: {a.groups}</span>
                </span>
                <span style={{ display: "flex", flexWrap: "wrap", gap: S.xs, justifyContent: phone ? "flex-start" : "flex-end" }}>
                  <Button kind="secondary">Check</Button>
                  <Button kind="danger">Disconnect</Button>
                </span>
              </Row>
            ))}
          </ul>
        </Sect>
        <Sect>
          <SectHead>
            <H2>Connect an account</H2>
          </SectHead>
          <ul style={{ listStyle: "none", margin: 0, padding: 0 }}>
            {CONNECTORS.map((c, i) => {
              const p = interpolate(frame, [HL[i], HL[i] + 6, HL[i] + 16], [0, 1, 0.45], clamp);
              return (
                <Row
                  key={c.name}
                  phone={phone}
                  first={i === 0}
                  style={{
                    gridTemplateColumns: phone ? "minmax(0, 1fr)" : "minmax(0, 1fr) auto",
                    outline: p > 0 ? `2px solid rgba(232,220,194,${p})` : "none",
                    outlineOffset: -1,
                    borderRadius: 2,
                    background: `rgba(28,33,40,${p})`,
                    
                  }}
                >
                  <span style={{ minWidth: 0, paddingLeft: S.xs }}>
                    <span style={{ fontWeight: 600, fontSize: T.md }}>{c.name}</span>
                    <span style={{ display: "block", fontSize: T.sm, color: C.muted }}>{c.summary}</span>
                  </span>
                  <span style={{ display: "flex", justifyContent: phone ? "flex-start" : "flex-end", paddingLeft: phone ? S.xs : 0, paddingRight: S.xs }}>
                    <Button kind="secondary">Connect</Button>
                  </span>
                </Row>
              );
            })}
          </ul>
        </Sect>
      </AppWindow>
    </AbsoluteFill>
  );
};

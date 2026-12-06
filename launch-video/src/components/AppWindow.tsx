// The app shell from templates/base.html: a top bar (the symbol home link, five lowercase mono
// links, Sign out), <main> at the 64rem container, and the one-line mono footer. Wrapped in a
// plain browser frame showing the instance's own address.
import React from "react";
import { C, FONT_BODY, FONT_MONO } from "../brand/tokens";
import { Symbol } from "./Logo";
import { Button, S, T } from "./ui";

export type Page = "compose" | "calendar" | "accounts" | "groups" | "settings";

const TAB_TITLE: Record<Page, string> = { compose: "Write", calendar: "Calendar", accounts: "Accounts", groups: "Groups", settings: "Settings" };
const NAV: [Page, string][] = [
  ["compose", "write"],
  ["calendar", "calendar"],
  ["accounts", "accounts"],
  ["groups", "groups"],
  ["settings", "settings"],
];

export const AppWindow: React.FC<{
  page: Page;
  path: string;
  left: number;
  top: number;
  width: number; // on-screen px
  height: number; // on-screen px
  logicalWidth: number; // CSS px of the page
  scrollY?: number; // CSS px
  footer?: boolean;
  overlay?: React.ReactNode; // the sticky #flash, pinned to the top of the viewport
  children: React.ReactNode;
  style?: React.CSSProperties;
}> = ({ page, path, left, top, width, height, logicalWidth, scrollY = 0, footer, overlay, children, style }) => {
  const s = width / logicalWidth;
  const chrome = 40; // browser bar, CSS px
  const logicalHeight = height / s;
  const phone = logicalWidth < 960; // the app's 60rem breakpoint
  const gutter = phone ? S.md : S.lg;

  return (
    <div
      style={{
        position: "absolute",
        left,
        top,
        width,
        height,
        borderRadius: 14,
        overflow: "hidden",
        border: `2px solid ${C.dim}`,
        boxShadow: "0 40px 120px rgba(0,0,0,0.55)",
        background: C.wafer,
        ...style,
      }}
    >
      <div style={{ width: logicalWidth, height: logicalHeight, scale: String(s), transformOrigin: "0 0", position: "relative", color: C.sand, fontFamily: FONT_BODY, fontSize: T.md, lineHeight: 1.5 }}>
        {/* browser bar */}
        <div style={{ height: chrome, display: "flex", alignItems: "center", gap: 10, padding: "0 14px", background: "#0b0d10", borderBottom: `1px solid ${C.dim}` }}>
          <span style={{ display: "flex", gap: 6 }}>
            {[0, 1, 2].map((i) => (
              <i key={i} style={{ width: 10, height: 10, borderRadius: 5, background: C.dim, display: "block" }} />
            ))}
          </span>
          <span style={{ display: "inline-flex", alignItems: "center", gap: 8, marginLeft: 8, padding: "0 12px", height: 26, borderRadius: 6, background: C.panel, fontSize: 12.5, color: C.sand }}>
            <Symbol size={13} />
            {TAB_TITLE[page]} · Sendcast
          </span>
          <span style={{ flex: 1, height: 24, display: "flex", alignItems: "center", padding: "0 12px", borderRadius: 6, background: C.well, fontFamily: FONT_MONO, fontSize: 12, color: C.muted, overflow: "hidden", whiteSpace: "nowrap" }}>
            127.0.0.1:8484{path}
          </span>
        </div>
        <div style={{ position: "absolute", top: chrome, left: 0, right: 0, bottom: 0, overflow: "hidden" }}>
          <div style={{ translate: `0 ${-scrollY}px` }}>
            {/* header.top */}
            <header
              style={{
                display: "flex",
                flexWrap: "wrap",
                alignItems: "center",
                gap: phone ? `0 ${S.md}px` : `${S.x2s}px ${S.lg}px`,
                padding: `${S.x2s}px ${Math.max(gutter, (logicalWidth - 1024) / 2 + gutter)}px`,
                background: C.panel,
                borderBottom: `1px solid ${C.dim}`,
              }}
            >
              <span style={{ display: "inline-flex", alignItems: "center", minHeight: 44 }}>
                <Symbol size={24} />
              </span>
              <nav style={{ display: "flex", flexWrap: "wrap", gap: phone ? `0 ${S.xs}px` : `0 ${S.md}px`, marginRight: phone ? 0 : "auto", order: phone ? 3 : 0, flexBasis: phone ? "100%" : "auto" }}>
                {NAV.map(([id, label]) => (
                  <span
                    key={id}
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      minHeight: 44,
                      fontFamily: FONT_MONO,
                      fontSize: T.sm,
                      color: id === page ? C.sand : C.muted,
                      textDecoration: id === page ? "underline" : "none",
                      textDecorationThickness: 2,
                      textUnderlineOffset: "0.4em",
                    }}
                  >
                    {label}
                  </span>
                ))}
              </nav>
              <span style={{ marginLeft: phone ? "auto" : 0 }}>
                <Button kind="secondary">Sign out</Button>
              </span>
            </header>
            <main style={{ width: "100%", maxWidth: 1024, margin: "0 auto", padding: `${S.lg}px ${gutter}px ${S.x2l}px` }}>{children}</main>
            {footer ? (
              <footer
                style={{
                  padding: `${S.md}px ${Math.max(gutter, (logicalWidth - 1024) / 2 + gutter)}px`,
                  borderTop: `1px solid ${C.dim}`,
                  fontFamily: FONT_MONO,
                  fontSize: T.xs,
                  color: C.muted,
                  display: "flex",
                  gap: `0 ${S.lg}px`,
                }}
              >
                <span>sendcast 0.1.0</span>
                <span>up 12 min</span>
                <span>6 MB</span>
              </footer>
            ) : null}
          </div>
          {overlay ? (
            <div style={{ position: "absolute", top: Math.max(0, (phone ? 97 : 53) + S.lg - scrollY), left: 0, right: 0, zIndex: 40 }}>
              <div style={{ maxWidth: 1024, margin: "0 auto", padding: `0 ${gutter}px` }}>{overlay}</div>
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
};

// #flash: the sticky status line at the top of <main>.
export const Flash: React.FC<{ children: React.ReactNode; progress: number }> = ({ children, progress }) => (
  <div
    style={{
      margin: `0 0 ${S.md}px`,
      padding: `${S.sm}px ${S.md}px`,
      border: `1px solid ${C.edge}`,
      borderRadius: 2,
      background: C.panel,
      color: C.sand,
      opacity: progress,
      translate: `0 ${(1 - progress) * -10}px`,
    }}
  >
    {children}
  </div>
);

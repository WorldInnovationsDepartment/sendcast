import { loadFont } from "@remotion/fonts";
import { staticFile, useVideoConfig } from "remotion";

// The palette and roles from static/app.css (dark mode, the app's default ground).
export const C = {
  wafer: "#14181d", // --ground
  panel: "#1c2128", // --panel (wafer-2)
  well: "#0f1216", // --field (wafer-well)
  sand: "#e8dcc2", // --ink
  muted: "#a8a08f", // --muted (sand-muted)
  edge: "#7d7768", // --edge (sand-edge)
  dim: "#2a3038", // --hairline (dim)
  signal: "#ff6a2b", // the leaving grain, the one primary action
  bad: "#ff7a86", // --bad (red-dark)
  paper: "#f3f0e8",
} as const;

export const FONT_BODY = 'system-ui, -apple-system, "Segoe UI", Roboto, sans-serif';
export const FONT_MONO = '"JetBrains Mono", ui-monospace, "SF Mono", Menlo, monospace';

// The two weights the app embeds (static/fonts/).
loadFont({ family: "JetBrains Mono", url: staticFile("fonts/jetbrains-mono-400.woff2"), weight: "400" });
loadFont({ family: "JetBrains Mono", url: staticFile("fonts/jetbrains-mono-600.woff2"), weight: "600" });

export const useLayout = () => {
  const { width, height, fps } = useVideoConfig();
  return { v: height > width, W: width, H: height, fps };
};

export const EASE_OUT = [0.16, 1, 0.3, 1] as const; // --ease-out

// The music grid: 124 BPM, 4/4, 24 bars = 46.452 s = 1394 frames at 30 fps.
export const FPS = 30;
export const BPM = 124;
export const BEAT = (60 / BPM) * FPS; // 14.516 frames
export const BAR = BEAT * 4; // 58.06 frames
export const BARS = 24;
export const TOTAL = Math.round(BARS * BAR); // 1394

// Frame of a beat (0-based, may be fractional: 0.5 = an eighth after) on the global timeline.
export const beat = (n: number) => Math.round(n * BEAT);
// Frame of a bar's downbeat, bars counted from 1 like the music.
export const bar = (k: number) => beat((k - 1) * 4);

// Frames since the most recent beat, and the decay of a hit on it (1 on the beat, 0 after `len`).
export const sinceBeat = (frame: number) => {
  const n = Math.floor(frame / BEAT + 1e-6);
  return frame - beat(n);
};
export const hit = (frame: number, len = 6) => Math.max(0, 1 - sinceBeat(frame) / len);
export const sinceBar = (frame: number) => {
  const k = Math.floor(frame / BAR + 1e-6);
  return frame - Math.round(k * BAR);
};

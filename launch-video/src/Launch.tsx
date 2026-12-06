import React from "react";
import { AbsoluteFill } from "remotion";
import { linearTiming, TransitionSeries } from "@remotion/transitions";
import { fade } from "@remotion/transitions/fade";
import { slide } from "@remotion/transitions/slide";
import { C } from "./brand/tokens";
import { Hook } from "./scenes/Hook";
import { Contrast } from "./scenes/Contrast";
import { Reveal } from "./scenes/Reveal";
import { Groups } from "./scenes/Groups";
import { Composer } from "./scenes/Composer";
import { Accounts } from "./scenes/Accounts";
import { Schedule } from "./scenes/Schedule";
import { Pi } from "./scenes/Pi";
import { Cta } from "./scenes/Cta";

const T = 8; // transition length in frames

// Scene lengths; the composition's duration is their sum minus the eight transition overlaps.
export const SCENES = { hook: 126, contrast: 150, reveal: 115, groups: 90, composer: 330, accounts: 120, schedule: 120, pi: 135, cta: 150 };
export const DURATION = Object.values(SCENES).reduce((a, b) => a + b, 0) - 8 * T;

export const Launch: React.FC = () => (
  <AbsoluteFill style={{ background: C.wafer }}>
    <TransitionSeries>
      <TransitionSeries.Sequence name="Hook: 4 GB?!" durationInFrames={SCENES.hook}>
        <Hook />
      </TransitionSeries.Sequence>
      <TransitionSeries.Transition presentation={slide({ direction: "from-bottom" })} timing={linearTiming({ durationInFrames: T })} />
      <TransitionSeries.Sequence name="Contrast: grains" durationInFrames={SCENES.contrast}>
        <Contrast />
      </TransitionSeries.Sequence>
      <TransitionSeries.Transition presentation={fade()} timing={linearTiming({ durationInFrames: T })} />
      <TransitionSeries.Sequence name="Logo + one binary" durationInFrames={SCENES.reveal}>
        <Reveal />
      </TransitionSeries.Sequence>
      <TransitionSeries.Transition presentation={slide({ direction: "from-right" })} timing={linearTiming({ durationInFrames: T })} />
      <TransitionSeries.Sequence name="Groups screen" durationInFrames={SCENES.groups}>
        <Groups />
      </TransitionSeries.Sequence>
      <TransitionSeries.Transition presentation={slide({ direction: "from-right" })} timing={linearTiming({ durationInFrames: T })} />
      <TransitionSeries.Sequence name="Composer" durationInFrames={SCENES.composer}>
        <Composer />
      </TransitionSeries.Sequence>
      <TransitionSeries.Transition presentation={slide({ direction: "from-right" })} timing={linearTiming({ durationInFrames: T })} />
      <TransitionSeries.Sequence name="Accounts: connectors" durationInFrames={SCENES.accounts}>
        <Accounts />
      </TransitionSeries.Sequence>
      <TransitionSeries.Transition presentation={slide({ direction: "from-right" })} timing={linearTiming({ durationInFrames: T })} />
      <TransitionSeries.Sequence name="Calendar list: sent" durationInFrames={SCENES.schedule}>
        <Schedule />
      </TransitionSeries.Sequence>
      <TransitionSeries.Transition presentation={slide({ direction: "from-bottom" })} timing={linearTiming({ durationInFrames: T })} />
      <TransitionSeries.Sequence name="Raspberry Pi" durationInFrames={SCENES.pi}>
        <Pi />
      </TransitionSeries.Sequence>
      <TransitionSeries.Transition presentation={fade()} timing={linearTiming({ durationInFrames: T })} />
      <TransitionSeries.Sequence name="CTA" durationInFrames={SCENES.cta}>
        <Cta />
      </TransitionSeries.Sequence>
    </TransitionSeries>
  </AbsoluteFill>
);

import React from "react";
import { Composition } from "remotion";
import { DURATION, Launch } from "./Launch";

export const RemotionRoot: React.FC = () => {
  return (
    <>
      <Composition id="SendcastLaunch" component={Launch} durationInFrames={DURATION} fps={30} width={1920} height={1080} />
      <Composition id="SendcastLaunchVertical" component={Launch} durationInFrames={DURATION} fps={30} width={1080} height={1920} />
    </>
  );
};

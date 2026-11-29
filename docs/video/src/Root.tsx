import React from 'react';
import {Composition} from 'remotion';
import {Demo, TOTAL} from './Demo';

const FPS = 30;

export const RemotionRoot: React.FC = () => (
  <Composition
    id="Demo"
    component={Demo}
    durationInFrames={Math.round(TOTAL * FPS)}
    fps={FPS}
    width={1280}
    height={800}
  />
);

import React from 'react';
import {
  AbsoluteFill,
  Audio,
  Img,
  interpolate,
  staticFile,
  useCurrentFrame,
  useVideoConfig,
} from 'remotion';

const BG = '#05070A';
const INK = '#EAF1F2';
const MUTED = '#8EA2A6';
const ACCENT = '#7BE3C7';
const PANEL = {x: 70, y: 22, w: 1140, h: 712};
const TOTAL = 199;

const CLAMP = {extrapolateLeft: 'clamp', extrapolateRight: 'clamp'} as const;

type Shot = {
  src: string;
  start: number;
  end: number;
  zoom?: [number, number];
  px?: [number, number];
  py?: [number, number];
};

type Scene = {
  n: string;
  title: string;
  metric: string;
  start: number;
  end: number;
};

/**
 * Scene boundaries are the measured narration onsets (see docs/DEMO_TRANSCRIPT.md).
 * Shots overlap by 0.6 s so each screen change reads as a dissolve, never a cut.
 */
const SCENES: Scene[] = [
  {n: '01', title: 'Why this exists', metric: 'any agent · one window', start: 0, end: 48.64},
  {n: '02', title: 'Adding an agent', metric: 'python · node.js · verified on connect', start: 48.64, end: 82.4},
  {n: '03', title: 'A real message', metric: 'verdict PASS · 7 ms round trip', start: 82.4, end: 105.74},
  {n: '04', title: 'Stopping an attack', metric: 'instruction neutralised · key redacted', start: 105.74, end: 138.02},
  {n: '05', title: 'One agent acting for another', metric: 'read-only · one hop · 1 h · valid hash chain', start: 138.02, end: 164.84},
  {n: '06', title: 'The numbers', metric: '14/14 · 16/16 · FPR 0% · p50 0.021 ms', start: 164.84, end: 199},
];

// Zoom stays under 1.03: the app's own left rail starts at x=26, so a harder
// push-in would crop the sidebar labels the narration is pointing at.
const SHOTS: Shot[] = [
  {src: 'home.png', start: 0, end: 30.6, zoom: [1.0, 1.015], py: [0, -3]},
  {src: 'agents.png', start: 30.0, end: 49.24, zoom: [1.0, 1.015], py: [-1, -4]},
  {src: 'agents2.png', start: 48.64, end: 66.0, zoom: [1.0, 1.02], px: [0, -3]},
  {src: 'agents3.png', start: 65.4, end: 82.4, zoom: [1.005, 1.02], px: [-3, 0]},
  {src: 'compose.png', start: 82.4, end: 96.6, zoom: [1.005, 1.02], py: [-3, 1]},
  {src: 'reply.png', start: 96.0, end: 105.74, zoom: [1.01, 1.03], px: [-6, 0]},
  {src: 'attack.png', start: 105.74, end: 122.0, zoom: [1.005, 1.02], px: [0, -4]},
  {src: 'sanitized.png', start: 121.4, end: 138.02, zoom: [1.01, 1.03], px: [-4, 0]},
  {src: 'delegation.png', start: 138.02, end: 151.6, zoom: [1.005, 1.02], py: [-3, 2]},
  {src: 'chain.png', start: 151.0, end: 164.84, zoom: [1.01, 1.03], px: [0, -3]},
  {src: 'numbers.png', start: 164.84, end: 184.0, zoom: [1.0, 1.015], py: [-2, 3]},
  {src: 'numbers2.png', start: 183.4, end: 190.5, zoom: [1.01, 1.03]},
];

const ShotLayer: React.FC<{shot: Shot; t: number}> = ({shot, t}) => {
  const span = shot.end - shot.start;
  const p = Math.min(1, Math.max(0, (t - shot.start) / span));
  const zoom = interpolate(p, [0, 1], shot.zoom ?? [1.02, 1.07]);
  const x = interpolate(p, [0, 1], shot.px ?? [0, 0]);
  const y = interpolate(p, [0, 1], shot.py ?? [0, 0]);
  const fadeIn = shot.start <= 0 ? 1 : interpolate(t, [shot.start, shot.start + 0.6], [0, 1], CLAMP);
  const fadeOut = interpolate(t, [shot.end - 0.6, shot.end], [1, 0], CLAMP);
  const opacity = Math.min(fadeIn, fadeOut);

  if (opacity <= 0.001) return null;

  return (
    <AbsoluteFill style={{opacity}}>
      <Img
        src={staticFile(`stills/${shot.src}`)}
        style={{
          width: '100%',
          height: '100%',
          objectFit: 'cover',
          transform: `scale(${zoom}) translate(${x}px, ${y}px)`,
        }}
      />
    </AbsoluteFill>
  );
};

const TitleCard: React.FC<{t: number}> = ({t}) => {
  if (t > 7.3) return null;
  const rise = interpolate(t, [0.15, 1.0], [16, 0], CLAMP);
  const opacity = interpolate(t, [0.15, 1.0], [0, 1], CLAMP);
  const subRise = interpolate(t, [0.55, 1.4], [12, 0], CLAMP);
  const subOpacity = interpolate(t, [0.55, 1.4], [0, 1], CLAMP);
  const out = interpolate(t, [6.35, 7.2], [1, 0], CLAMP);

  return (
    <AbsoluteFill
      style={{
        opacity: out,
        background: 'linear-gradient(180deg, #04060A 0%, #06090C 55%, #04060A 100%)',
        alignItems: 'center',
        justifyContent: 'center',
      }}
    >
      <div style={{opacity, transform: `translateY(${rise}px)`, textAlign: 'center'}}>
        <div
          style={{
            fontSize: 16,
            letterSpacing: 7,
            color: ACCENT,
            fontWeight: 600,
            marginBottom: 22,
          }}
        >
          A SAFETY LAYER FOR AI AGENTS
        </div>
        <div style={{fontSize: 82, fontWeight: 700, letterSpacing: 14, color: INK, lineHeight: 1}}>
          ALFRED
        </div>
        <div
          style={{
            width: 96,
            height: 2,
            background: ACCENT,
            margin: '30px auto 26px',
            opacity: 0.8,
          }}
        />
      </div>
      <div style={{opacity: subOpacity, transform: `translateY(${subRise}px)`, textAlign: 'center'}}>
        <div style={{fontSize: 26, color: INK, fontWeight: 400, letterSpacing: 0.4}}>
          One client for every AI agent
        </div>
        <div style={{fontSize: 15, color: MUTED, marginTop: 14, letterSpacing: 2.4}}>
          EVERY MESSAGE CHECKED · RECORDED LIVE
        </div>
      </div>
    </AbsoluteFill>
  );
};

const EndCard: React.FC<{t: number}> = ({t}) => {
  if (t < 190.2) return null;
  const opacity = interpolate(t, [190.2, 191.1], [0, 1], CLAMP);
  const rise = interpolate(t, [190.2, 191.4], [14, 0], CLAMP);

  return (
    <AbsoluteFill
      style={{
        opacity,
        background: 'radial-gradient(120% 90% at 50% 12%, #0C1A18 0%, #05070A 62%)',
        alignItems: 'center',
        justifyContent: 'center',
      }}
    >
      <div style={{transform: `translateY(${rise}px)`, textAlign: 'center'}}>
        <div style={{fontSize: 46, fontWeight: 700, letterSpacing: 12, color: INK}}>ALFRED</div>
        <div style={{fontSize: 21, color: ACCENT, marginTop: 26, letterSpacing: 0.6}}>
          github.com/AmanurRahman101/ALFRED
        </div>
        <div style={{fontSize: 15, color: MUTED, marginTop: 14, letterSpacing: 1.2}}>
          MIT licensed · paper, benchmark results and demo script in <span style={{color: INK}}>docs/</span>
        </div>
        <div style={{fontSize: 13, color: '#5E7175', marginTop: 26, letterSpacing: 3}}>
          NDSS SAFEOSE '27 · FOCUS AREA 01
        </div>
      </div>
    </AbsoluteFill>
  );
};

const Footer: React.FC<{t: number; scene: Scene}> = ({t, scene}) => {
  const since = t - scene.start;
  const appear = interpolate(since, [0, 0.5], [0, 1], CLAMP);
  const slide = interpolate(since, [0, 0.5], [10, 0], CLAMP);
  const progress = Math.min(1, Math.max(0, t / TOTAL));

  return (
    <>
      <div
        style={{
          position: 'absolute',
          left: PANEL.x,
          top: 742,
          width: PANEL.w,
          display: 'flex',
          alignItems: 'center',
          gap: 18,
        }}
      >
        <div style={{fontSize: 14, fontWeight: 700, letterSpacing: 5, color: INK, opacity: 0.85}}>
          ALFRED
        </div>
        <div style={{width: 1, height: 16, background: 'rgba(255,255,255,0.14)'}} />
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: 10,
            opacity: appear,
            transform: `translateX(${slide}px)`,
          }}
        >
          <span style={{fontSize: 12, fontWeight: 700, color: ACCENT, letterSpacing: 1.6}}>
            {scene.n}
          </span>
          <span style={{fontSize: 16, color: INK, fontWeight: 500, letterSpacing: 0.2}}>
            {scene.title}
          </span>
        </div>
        <div style={{flex: 1}} />
        <div
          style={{
            fontSize: 13,
            color: MUTED,
            letterSpacing: 0.6,
            opacity: appear,
            transform: `translateX(${-slide}px)`,
          }}
        >
          {scene.metric}
        </div>
      </div>
      <div
        style={{
          position: 'absolute',
          left: PANEL.x,
          top: 786,
          width: PANEL.w,
          height: 2,
          background: 'rgba(255,255,255,0.08)',
          borderRadius: 2,
        }}
      >
        <div
          style={{
            width: `${progress * 100}%`,
            height: '100%',
            background: ACCENT,
            opacity: 0.75,
            borderRadius: 2,
          }}
        />
      </div>
      {SCENES.slice(1).map((s) => (
        <div
          key={s.n}
          style={{
            position: 'absolute',
            left: PANEL.x + (s.start / TOTAL) * PANEL.w,
            top: 783,
            width: 1,
            height: 8,
            background: 'rgba(5,7,10,0.9)',
          }}
        />
      ))}
    </>
  );
};

export const Demo: React.FC = () => {
  const frame = useCurrentFrame();
  const {fps} = useVideoConfig();
  const t = frame / fps;
  const scene = SCENES.find((s) => t >= s.start && t < s.end) ?? SCENES[SCENES.length - 1];

  return (
    <AbsoluteFill style={{backgroundColor: BG, fontFamily: "'Segoe UI', system-ui, sans-serif"}}>
      <div
        style={{
          position: 'absolute',
          inset: 0,
          background: 'radial-gradient(90% 70% at 50% 0%, rgba(123,227,199,0.07) 0%, rgba(5,7,10,0) 60%)',
        }}
      />

      <div
        style={{
          position: 'absolute',
          left: PANEL.x,
          top: PANEL.y,
          width: PANEL.w,
          height: PANEL.h,
          borderRadius: 12,
          overflow: 'hidden',
          border: '1px solid rgba(255,255,255,0.10)',
          boxShadow: '0 40px 90px rgba(0,0,0,0.65), 0 0 0 1px rgba(0,0,0,0.4) inset',
          background: '#0B0E10',
        }}
      >
        {SHOTS.map((shot) => (
          <ShotLayer key={shot.src} shot={shot} t={t} />
        ))}
        <div
          style={{
            position: 'absolute',
            inset: 0,
            background: 'linear-gradient(180deg, rgba(0,0,0,0.18) 0%, rgba(0,0,0,0) 14%, rgba(0,0,0,0) 86%, rgba(0,0,0,0.22) 100%)',
          }}
        />
      </div>

      <Footer t={t} scene={scene} />
      <TitleCard t={t} />
      <EndCard t={t} />

      <Audio src={staticFile('narration.m4a')} />
    </AbsoluteFill>
  );
};

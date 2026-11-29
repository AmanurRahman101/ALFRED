import React from 'react';
import {
  AbsoluteFill,
  Audio,
  Img,
  OffthreadVideo,
  Sequence,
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

const CLAMP = {extrapolateLeft: 'clamp', extrapolateRight: 'clamp'} as const;

/**
 * Every chapter below is a screen recording of the live workbench at
 * 127.0.0.1:4173 with a clean ALFRED_HOME: one take per section, cut to the
 * window (`in`/`out`, seconds into the raw clip) where that section's action
 * happens. Speech durations are the measured lengths of the narration files the
 * film plays, so a chapter is always as long as its sentence plus breathing room.
 */
type Chapter = {
  n: string;
  title: string;
  metric: string;
  clip: string;
  in: number;
  out: number;
  speech: number;
};

const LEAD = 0.8; // action starts just after the chapter opens
const TAIL = 2.6; // hold after the last word
const TITLE = 7.2; // title card covers the opening of chapter one
const END_CARD = 8; // full-frame end card after the last chapter

const CHAPTERS: Chapter[] = [
  {
    n: '01',
    title: 'Why this exists',
    metric: 'any agent · one window',
    clip: 'ch1.mp4',
    in: 2.7,
    out: 33.2,
    speech: 42.82,
  },
  {
    n: '02',
    title: 'Adding an agent',
    metric: 'python + node.js · verified on connect',
    clip: 'ch2.mp4',
    in: 11.0,
    out: 36.0,
    speech: 24.07,
  },
  {
    n: '03',
    title: 'A real message',
    metric: 'verdict PASS · 17 ms round trip',
    clip: 'ch3.mp4',
    in: 8.4,
    out: 24.0,
    speech: 16.7,
  },
  {
    n: '04',
    title: 'Stopping an attack',
    metric: 'directive + key redacted · 90 chars',
    clip: 'ch4.mp4',
    in: 4.6,
    out: 28.2,
    speech: 30.46,
  },
  {
    n: '05',
    title: 'One agent acting for another',
    metric: 'read-only · 1 hop · valid 4-record chain',
    clip: 'ch5.mp4',
    in: 2.0,
    out: 17.6,
    speech: 19.15,
  },
  {
    n: '06',
    title: 'The numbers',
    metric: '14/14 · 16/16 · FPR 0% · p50 0.047 ms',
    clip: 'ch6.mp4',
    in: 8.6,
    out: 26.0,
    speech: 22.8,
  },
];

const AUDIO = [
  'audio/s1_problem.m4a',
  'audio/s2_connect.m4a',
  'audio/s3_roundtrip.m4a',
  'audio/s4_attack.m4a',
  'audio/s5_delegation.m4a',
  'audio/s6_results.m4a',
];

const durationOf = (c: Chapter) => LEAD + c.speech + TAIL;

const STARTS = CHAPTERS.reduce<number[]>((acc, c, i) => {
  acc.push(i === 0 ? 0 : acc[i - 1] + durationOf(CHAPTERS[i - 1]));
  return acc;
}, []);

export const TOTAL = STARTS[STARTS.length - 1] + durationOf(CHAPTERS[CHAPTERS.length - 1]) + END_CARD;

const ChapterLayer: React.FC<{c: Chapter; index: number}> = ({c, index}) => {
  const frame = useCurrentFrame();
  const {fps} = useVideoConfig();
  const local = frame / fps;
  const chapterDur = durationOf(c);
  const videoStart = index === 0 ? TITLE : LEAD;
  const available = chapterDur - videoStart;
  const clipLen = c.out - c.in;

  // Never fast-forward real interaction: slow it down a little if the sentence
  // is longer than the footage, then hold the last frame for the rest.
  const rate = Math.min(1, Math.max(0.85, clipLen / available));
  const shown = clipLen / rate;
  const fade = interpolate(local, [0, 0.45], [0, 1], CLAMP);
  const push = interpolate(local / chapterDur, [0, 1], [0, 0.035]);
  const x = Math.sin((local / chapterDur) * Math.PI) * (index % 2 === 0 ? -4 : 4);

  if (local < videoStart) return null;

  return (
    <AbsoluteFill style={{opacity: fade}}>
      <AbsoluteFill
        style={{
          transform: `scale(${1 + push}) translate(${x}px, 0px)`,
        }}
      >
        <Img
          src={staticFile(`clips/${c.clip.replace('.mp4', '.last.png')}`)}
          style={{width: '100%', height: '100%', objectFit: 'cover'}}
        />
        {local < videoStart + shown && (
          <OffthreadVideo
            src={staticFile(`clips/${c.clip}`)}
            startFrom={Math.round(c.in * fps)}
            endAt={Math.round(c.out * fps)}
            playbackRate={rate}
            muted
            style={{position: 'absolute', inset: 0, width: '100%', height: '100%'}}
          />
        )}
      </AbsoluteFill>
    </AbsoluteFill>
  );
};

const TitleCard: React.FC<{t: number}> = ({t}) => {
  if (t > TITLE) return null;
  const rise = interpolate(t, [0.15, 1.0], [16, 0], CLAMP);
  const opacity = interpolate(t, [0.15, 1.0], [0, 1], CLAMP);
  const subRise = interpolate(t, [0.55, 1.4], [12, 0], CLAMP);
  const subOpacity = interpolate(t, [0.55, 1.4], [0, 1], CLAMP);
  const out = interpolate(t, [TITLE - 0.85, TITLE - 0.05], [1, 0], CLAMP);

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
          RECORDED LIVE · NOTHING ON SCREEN IS A MOCK-UP
        </div>
      </div>
    </AbsoluteFill>
  );
};

const EndCard: React.FC<{t: number}> = ({t}) => {
  const from = TOTAL - END_CARD;
  if (t < from) return null;
  const opacity = interpolate(t, [from, from + 0.9], [0, 1], CLAMP);
  const rise = interpolate(t, [from, from + 1.2], [14, 0], CLAMP);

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

const Footer: React.FC<{t: number; c: Chapter; start: number}> = ({t, c, start}) => {
  const since = t - start;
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
            {c.n}
          </span>
          <span style={{fontSize: 16, color: INK, fontWeight: 500, letterSpacing: 0.2}}>
            {c.title}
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
          {c.metric}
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
      {STARTS.slice(1).map((s, i) => (
        <div
          key={i}
          style={{
            position: 'absolute',
            left: PANEL.x + (s / TOTAL) * PANEL.w,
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
  const index = Math.max(
    0,
    STARTS.findIndex((s, i) => t >= s && (i === STARTS.length - 1 || t < STARTS[i + 1])),
  );
  const chapter = CHAPTERS[index];

  return (
    <AbsoluteFill style={{backgroundColor: BG, fontFamily: "'Segoe UI', system-ui, sans-serif"}}>
      <div
        style={{
          position: 'absolute',
          inset: 0,
          background:
            'radial-gradient(90% 70% at 50% 0%, rgba(123,227,199,0.07) 0%, rgba(5,7,10,0) 60%)',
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
        {CHAPTERS.map((c, i) => (
          <Sequence
            key={c.n}
            from={Math.round(STARTS[i] * fps)}
            durationInFrames={Math.round(durationOf(c) * fps)}
          >
            <ChapterLayer c={c} index={i} />
          </Sequence>
        ))}
        <div
          style={{
            position: 'absolute',
            inset: 0,
            background:
              'linear-gradient(180deg, rgba(0,0,0,0.18) 0%, rgba(0,0,0,0) 14%, rgba(0,0,0,0) 86%, rgba(0,0,0,0.22) 100%)',
          }}
        />
      </div>

      <Footer t={t} c={chapter} start={STARTS[index]} />
      <TitleCard t={t} />
      <EndCard t={t} />

      {CHAPTERS.map((c, i) => (
        <Sequence
          key={AUDIO[i]}
          from={Math.round((STARTS[i] + LEAD) * fps)}
          durationInFrames={Math.round(c.speech * fps)}
        >
          <Audio src={staticFile(AUDIO[i])} />
        </Sequence>
      ))}
    </AbsoluteFill>
  );
};

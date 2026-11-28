# Demo video source (Remotion)

`../DEMO_ALFRED_SAFEOSE27.mp4` — the 3 min 19 s pitch-and-demo cut — is rendered from
this directory with [Remotion](https://www.remotion.dev).

- `src/Demo.tsx` — the film: scene timing, push-ins, chapter footer, title card, end card.
- `public/stills/*.png` — frames taken from a live session on 28 November 2026
  (`127.0.0.1:4180`, clean `ALFRED_HOME`). Every envelope, pass and hash shown is from
  that run; nothing is a mock-up.
- `public/narration.m4a` — the placeholder voice-over. The CFP asks for the authors'
  voices, so re-record from [`../DEMO_TRANSCRIPT.md`](../DEMO_TRANSCRIPT.md) and swap the
  track with ffmpeg instead of re-rendering.

Scene boundaries in `src/Demo.tsx` are the measured narration onsets, so if you re-record,
keep the same spoken lengths (or edit `SCENES`/`SHOTS` to match).

```bash
npm install
npm run render        # writes out/DEMO_ALFRED_SAFEOSE27.mp4
npm run studio        # live editor at http://localhost:3000
```

The first render downloads a Chrome Headless Shell (~130 MB) for Remotion.

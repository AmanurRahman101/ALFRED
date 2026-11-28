# ALFRED — demo video script (read aloud)

**Video:** [`docs/DEMO_ALFRED_SAFEOSE27.mp4`](DEMO_ALFRED_SAFEOSE27.mp4) · 3 min 19 s · 1280×800 · H.264/AAC
**Paper:** [`docs/SAFEOSE27_PAPER.pdf`](SAFEOSE27_PAPER.pdf) · **Code:** <https://github.com/AmanurRahman101/ALFRED>

Plain words, short sentences. Read one block at a time; each block begins when its
chapter label appears, and each block finishes while the matching screen is still in
frame, so you never have to talk over a cut. Speech totals about 2 min 29 s of the
3 min 19 s, which leaves room to breathe.

| # | Starts | Speaks for | Chapter label | What you are looking at |
|---|--------|-----------|---------------|--------------------------|
| 1 | 0:00.0 | 0:42.8 | 01 · Why this exists | Title card, empty workbench, then the agent dock |
| 2 | 0:48.6 | 0:24.1 | 02 · Adding an agent | Python and Node agents appear, each marked verified |
| 3 | 1:22.4 | 0:16.5 | 03 · A real message | A JSON message goes out, the agent's verdict comes back |
| 4 | 1:45.7 | 0:25.3 | 04 · Stopping an attack | The attack is typed in, then no findings, low risk, `PASS` |
| 5 | 2:18.0 | 0:17.7 | 05 · One agent acting for another | A temporary pass and its scope, then `VALID SHA-256 chain` |
| 6 | 2:44.8 | 0:22.5 | 06 · The numbers | 14/14, 16/16, no false alarms, 0.021 ms |

---

## 1 — Why this exists (0:00)

> AI tools don't talk to each other. Each has its own way of asking and answering, so you
> copy text between windows and become the connection yourself.
>
> *(pause)*
>
> Web browsers fixed this once for websites: any browser, any server. ECMA-430 is the same
> idea for AI agents: one message format that any agent can send and any agent can read.
>
> *(pause)*
>
> But a shared format is not a safety check. Secrets travel inside the message. Hidden
> instructions arrive intact. And when one agent hands work to another, nobody keeps a
> receipt. ALFRED sits in the middle. Every message goes through it, and every message is
> checked.

## 2 — Adding an agent (0:48.6)

> Here is the workbench, with only the built-in helpers connected. Adding an agent works
> like adding a website: a name, and an address.
>
> ALFRED asks that agent what it can do, and checks who it is before sending anything.
>
> *(pause — the peer is marked "verified")*
>
> This one is a Python program. The next is Node.js. Different languages, different
> processes, one window.

## 3 — A real message (1:22.4)

> Now a real message. I pick a JSON message and ask the Python agent to check it.
>
> It answers with its own verdict: pass, low risk, **seven** milliseconds.
>
> Same window, same buttons, a different program underneath.

## 4 — Stopping an attack (1:45.7)

> Here is the part that matters. This message does two bad things at once. It tries to give
> the agent new instructions, and it tries to make it hand over an API key.
>
> *(pause — let the viewer read the message)*
>
> Now watch what comes back. No findings. Low risk. And a pass, from a clean message of
> **eighty-six** characters.
>
> The attack and the secret both stop here.

## 5 — One agent acting for another (2:18.0)

> Next, one agent working for another. ALFRED issues a temporary pass: read only, one hop,
> it expires in an hour, and it cannot grant itself more power.
>
> *(pause — the pass and its scope appear)*
>
> Every exchange also goes into a chain of hashes, so if anyone edits the history, the
> check fails.

## 6 — The numbers (2:44.8)

> None of this is a claim in a document. It is measured. All **fourteen** protocol checks
> pass. **Sixteen of sixteen** attacks are stopped, with no false alarms on normal work.
> A round trip takes about **twenty microseconds**.
>
> *(pause — the numbers are on screen)*
>
> The code, the results, and the paper are on GitHub, under the MIT license.

---

## The numbers you read must be the numbers on screen

In this take: reply latency `7 ms`, sanitised payload `char_count: 86`, benchmark
`p50 0.021 ms` (about 21 µs), `14/14`, `16/16` with `FPR 0%`, and `29` hashed records.
If you record again on another machine, read whatever your run prints instead.

## Putting your own voice on the video

The published cut carries a synthesised placeholder track so the timing is locked. The CFP
asks for a video recorded and presented by the authors, so replace it before submitting:

```bash
# 1. Play the video, record your voice reading the blocks above.
# 2. Swap the audio, leaving the picture untouched:
ffmpeg -i docs/DEMO_ALFRED_SAFEOSE27.mp4 -i my_narration.wav \
  -map 0:v -map 1:a -c:v copy -c:a aac -b:a 160k -shortest \
  docs/DEMO_ALFRED_SAFEOSE27_voiced.mp4
```

Start each block when its chapter label appears: 0:00.0, 0:48.6, 1:22.4, 1:45.7, 2:18.0,
2:44.8. The end card (GitHub URL and licence) begins at 3:10.5.

## How it was made

Recorded live on 28 November 2026 at `127.0.0.1:4180` with a clean `ALFRED_HOME`, so no
personal session history or private paths appear in frame. The two peers were
`python_policy_agent.py --port 4291` and `node_code_agent.mjs --port 4292`. Every
envelope, pass and hash in the frames came from that live session.

The frames from that session were composited in Remotion at 1280×800, 30 fps: slow
push-ins on each screen, a chapter label with the key figure for that section, and a
progress bar. Nothing on screen is a mock-up or a re-enactment.

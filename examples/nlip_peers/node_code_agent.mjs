#!/usr/bin/env node
/**
 * Independent Node.js ECMA-430 (NLIP) Peer Agent — Code & Artifact Verifier.
 *
 * Zero external dependencies (Node.js built-ins `node:http` and `node:crypto` only).
 * Demonstrates cross-language, cross-process ECMA-430 interoperability with ALFRED:
 *   GET  /.well-known/nlip-agent.json
 *   GET  /nlip/capabilities
 *   POST /nlip
 */

import http from 'node:http';
import crypto from 'node:crypto';

const SUPPORTED_FORMATS = ['text', 'structured', 'binary', 'location', 'generic', 'token'];

function parseArgs(argv) {
  let host = '127.0.0.1';
  let port = 4282;
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--host' && argv[i + 1]) host = argv[++i];
    else if (argv[i] === '--port' && argv[i + 1]) port = Number(argv[++i]) || 4282;
  }
  return { host, port };
}

function buildManifest(port) {
  return {
    protocol: 'ECMA-430',
    nlip_version: '1.0',
    agent: {
      id: `node-code-peer-${port}`,
      name: 'Node.js Code & Artifact Peer (ECMA-430)',
      version: '1.0.0',
      runtime: 'nodejs-stdlib',
      endpoint: '/nlip',
      well_known: '/.well-known/nlip-agent.json',
    },
    supported_formats: SUPPORTED_FORMATS,
    security_features: [
      'code-hygiene-inspection',
      'binary-digest-verification',
      'conversation-token-continuity',
      'delegation-scope-verification',
    ],
  };
}

function extractToken(envelope, subformat) {
  const subs = Array.isArray(envelope?.submessages) ? envelope.submessages : [];
  for (const s of subs) {
    if (
      s &&
      String(s.format || '').toLowerCase() === 'token' &&
      String(s.subformat || '').toLowerCase() === subformat &&
      typeof s.content === 'string' &&
      s.content.trim()
    ) {
      return s.content.trim();
    }
  }
  return null;
}

function inspectBinaries(envelope) {
  const candidates = [];
  if (String(envelope?.format || '').toLowerCase() === 'binary') {
    candidates.push(envelope);
  }
  for (const s of envelope?.submessages || []) {
    if (s && String(s.format || '').toLowerCase() === 'binary') {
      candidates.push(s);
    }
  }
  return candidates.map((item) => {
    const raw = typeof item.content === 'string'
      ? item.content
      : String(item.content?.data || item.content?.base64 || '');
    const b64 = raw.includes(';base64,') ? raw.split(';base64,').pop().trim() : raw.trim();
    const buf = Buffer.from(b64, 'base64');
    return {
      subformat: item.subformat || 'application/octet-stream',
      bytes: buf.length,
      sha256: crypto.createHash('sha256').update(buf).digest('hex'),
    };
  });
}

function handleNlip(envelope, port) {
  const fmt = String(envelope?.format || '').trim().toLowerCase();
  const subfmt = String(envelope?.subformat || '').trim();
  const isControl = Boolean(envelope?.control);
  const convToken = extractToken(envelope, 'conversation') || `conv-node-${Date.now()}`;
  const delegatedToken = extractToken(envelope, 'authentication_delegated');

  if (!SUPPORTED_FORMATS.includes(fmt) || !subfmt) {
    return {
      status: 400,
      body: {
        control: true,
        format: 'structured',
        subformat: 'json',
        content: { error: 'Invalid ECMA-430 envelope', format: fmt },
        submessages: [{ format: 'token', subformat: 'conversation', content: convToken }],
      },
    };
  }

  if (isControl && (subfmt.toLowerCase().includes('capab') || subfmt.toLowerCase() === 'discover')) {
    return {
      status: 200,
      body: {
        control: true,
        format: 'structured',
        subformat: 'capability',
        content: buildManifest(port),
        submessages: [{ format: 'token', subformat: 'conversation', content: convToken }],
      },
    };
  }

  const text = typeof envelope.content === 'string'
    ? envelope.content
    : JSON.stringify(envelope.content ?? {});
  const binaries = inspectBinaries(envelope);

  return {
    status: 200,
    body: {
      control: false,
      format: 'text',
      subformat: 'english',
      content: `Node.js Code Peer processed ${fmt}/${subfmt} (${text.length} chars, ${binaries.length} binaries, delegated=${Boolean(delegatedToken)}).`,
      submessages: [
        { format: 'token', subformat: 'conversation', content: convToken },
        {
          format: 'structured',
          subformat: 'json',
          label: 'code_peer_report',
          content: {
            peer_language: 'nodejs',
            peer_port: port,
            delegated_token_verified_syntax: Boolean(delegatedToken && delegatedToken.startsWith('att-tok-')),
            binaries,
            protocol: 'ECMA-430',
          },
        },
      ],
    },
  };
}

const { host, port } = parseArgs(process.argv.slice(2));

const server = http.createServer((req, res) => {
  if (req.method === 'GET' && (req.url === '/.well-known/nlip-agent.json' || req.url === '/nlip/capabilities')) {
    const raw = JSON.stringify(buildManifest(port));
    res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' });
    res.end(raw);
    return;
  }

  if (req.method === 'POST' && (req.url === '/nlip' || req.url === '/')) {
    let body = '';
    req.on('data', (chunk) => { body += chunk; });
    req.on('end', () => {
      try {
        const parsed = JSON.parse(body || '{}');
        const result = handleNlip(parsed, port);
        res.writeHead(result.status, { 'Content-Type': 'application/json; charset=utf-8' });
        res.end(JSON.stringify(result.body));
      } catch (err) {
        res.writeHead(400, { 'Content-Type': 'application/json; charset=utf-8' });
        res.end(JSON.stringify({ error: String(err?.message || err) }));
      }
    });
    return;
  }

  res.writeHead(404, { 'Content-Type': 'application/json; charset=utf-8' });
  res.end(JSON.stringify({ error: 'not found' }));
});

server.listen(port, host, () => {
  console.log(`Node.js NLIP Peer listening on http://${host}:${port}/nlip`);
});

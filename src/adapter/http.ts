import http from 'node:http';
import type { Adapter, Envelope, LoomManifest } from '../core/types.js';

/**
 * Minimal HTTP adapter for cross-machine loom handoff.
 *
 * Each loom serves three endpoints:
 *   GET  /records/:type          → Envelope[]  (poll — "what have you produced?")
 *   POST /records                → { id }       (submit — "here's my output")
 *   GET  /.well-known/loom.json  → LoomManifest (discovery)
 *
 * The adapter wraps a store (in-memory Map for now) and exposes it over HTTP.
 * In production, the store is SQLite or similar — the HTTP layer doesn't change.
 */

export interface HttpAdapterOptions {
  port: number;
  manifest: LoomManifest;
}

export function createHttpAdapter(opts: HttpAdapterOptions): Adapter & { close: () => Promise<void> } {
  // ---- Store (in-memory, replace with SQLite for durability) ----
  const store = new Map<string, Envelope[]>(); // keyed by record type

  function getOrCreate(type: string): Envelope[] {
    if (!store.has(type)) store.set(type, []);
    return store.get(type)!;
  }

  // ---- Apply (write side) ----
  async function apply(name: string, params: unknown): Promise<string | undefined> {
    switch (name) {
      case 'ingest_envelope': {
        const env = params as Envelope;
        const records = getOrCreate(env.type);
        // Idempotent: skip if already ingested
        if (!records.some(r => r.id === env.id)) {
          records.push(env);
        }
        return undefined;
      }
      case 'write_record': {
        const env = params as Envelope;
        const records = getOrCreate(env.type);
        const idx = records.findIndex(r => r.id === env.id);
        if (idx >= 0) {
          records[idx] = env; // update
        } else {
          records.push(env);  // insert
        }
        return undefined;
      }
      default:
        return `unknown effect: ${name}`;
    }
  }

  // ---- Poll (read side — called by downstream looms) ----
  async function poll(upstreamUrl: string, type: string, since: number): Promise<Envelope[]> {
    const url = `${upstreamUrl}/records/${type}?since=${since}`;
    const resp = await fetch(url);
    if (!resp.ok) throw new Error(`poll ${upstreamUrl} ${type}: ${resp.status}`);
    return resp.json() as Promise<Envelope[]>;
  }

  // ---- HTTP server ----
  let server: http.Server | null = null;

  async function serve(port: number): Promise<void> {
    server = http.createServer(async (req, res) => {
      const url = new URL(req.url ?? '/', `http://localhost:${port}`);

      try {
        // Manifest
        if (req.method === 'GET' && url.pathname === '/.well-known/loom.json') {
          res.writeHead(200, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify(opts.manifest));
          return;
        }

        // Poll: GET /records/:type?since=<timestamp>
        const recordsMatch = url.pathname.match(/^\/records\/(.+)$/);
        if (req.method === 'GET' && recordsMatch) {
          const type = decodeURIComponent(recordsMatch[1]);
          const since = parseInt(url.searchParams.get('since') ?? '0', 10);
          const all = getOrCreate(type);
          const filtered = all.filter(r => r.producedAt > since);
          res.writeHead(200, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify(filtered));
          return;
        }

        // Submit: POST /records
        if (req.method === 'POST' && url.pathname === '/records') {
          const body = await readBody(req);
          const env: Envelope = JSON.parse(body);
          await apply('ingest_envelope', env);
          res.writeHead(201, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ id: env.id }));
          return;
        }

        res.writeHead(404);
        res.end('not found');
      } catch (err) {
        res.writeHead(500);
        res.end(String(err));
      }
    });

    await new Promise<void>((resolve) => server!.listen(port, resolve));
  }

  async function close(): Promise<void> {
    if (server) {
      await new Promise<void>((resolve) => server!.close(() => resolve()));
    }
  }

  return { apply, poll, serve, close };
}

function readBody(req: http.IncomingMessage): Promise<string> {
  return new Promise((resolve, reject) => {
    let body = '';
    req.on('data', (chunk: Buffer) => { body += chunk.toString(); });
    req.on('end', () => resolve(body));
    req.on('error', reject);
  });
}

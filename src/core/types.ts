// Core types for loom2. Every loom shares these; no domain knowledge here.

// ---------------------------------------------------------------------------
// The three pieces
// ---------------------------------------------------------------------------
//   walk()   — rules:  "is this move legal?"       (pure)
//   decide() — strategy: "what moves should I try?"  (pure)
//   adapter  — mechanism: "make it durable."         (dirty, IO)

// ---- Transition tables ----

/** A guard is a pure predicate. Returns undefined → pass; returns a string → refused with reason. */
export type Guard<R, P = unknown> = (record: R, params: P) => string | undefined;

/** One row in a DFA table. Scanned in array order; first match wins. */
export interface Transition<R extends { state: string }, P = unknown> {
  from: string;            // state name, or '*' for catch-all
  event: string;           // event name, or '*' for catch-all
  guard?: Guard<R, P>;
  to: string | undefined;  // undefined → refuse (catch-all row)
  effects?: string[];      // effect names the adapter must handle
  recovery?: boolean;      // true → retry/recovery path, not happy-path
}

// ---- walk() ----

export type WalkOk<R> = { ok: true;  record: R; effects: string[] };
export type WalkRefusal =  { ok: false; refusal: string; record: { state: string } };
export type WalkResult<R> = WalkOk<R> | WalkRefusal;

// ---- Adapter ----

/** The IO boundary. One method for writes, domain-specific methods for reads. */
export interface Adapter {
  /** Execute a named effect. Returns undefined → durable. Returns string → refused (don't retry). Throws → unavailable (caller retries whole pass). */
  apply(name: string, params: unknown): Promise<string | undefined>;
  /** Start serving the HTTP endpoint. Called once at startup. */
  serve?(port: number): Promise<void>;
  /** Poll an upstream loom for records of a given type since a cursor. */
  poll?(upstreamUrl: string, type: string, since: number): Promise<Envelope<unknown>[]>;
}

// ---- Domain assembly ----

/** One domain = one table + one decide + one adapter. */
export interface Domain<V = any> {
  name: string;
  table: Transition<any, any>[];
  adapter: Adapter;
  decide: (view: V, now: number) => Event[];
  buildView: (adapter: Adapter) => Promise<V>;
}

/** An event that decide() emits — "try this move." */
export interface Event {
  recordId: string;
  kind: string;    // event name, must match a row in the table
  params: unknown; // passed to guards and effects
}

// ---------------------------------------------------------------------------
// Cross-machine: the envelope and manifest
// ---------------------------------------------------------------------------

/** Every record that moves between looms is wrapped in an envelope. */
export interface Envelope<R = unknown> {
  id: string;            // unique record ID (UUID or similar)
  type: string;          // record type for routing: "work-item", "candidate", "finding"
  schemaVersion: number; // for schema evolution
  producedBy: string;    // loom ID that produced it
  producedAt: number;    // Unix ms — cursor for polling
  dependsOn: string[];   // envelope IDs this record depends on (for invalidation chains)
  record: R;             // domain payload
}

/** A loom's public declaration — served at /.well-known/loom.json */
export interface LoomManifest {
  name: string;
  id: string;            // unique instance ID, e.g. "dev-loom::dawn-macbook"
  consumes: string[];    // record types this loom reads
  produces: string[];    // record types this loom writes
  gate: string;          // human-readable description of the gate
  endpoint: string;      // URL where this loom is reachable
  publicKey?: string;    // for future signature verification
}

// ---------------------------------------------------------------------------
// Guard combinators
// ---------------------------------------------------------------------------

/** Returns a guard that passes only when all guards pass. */
export function all<R, P>(...guards: Guard<R, P>[]): Guard<R, P> {
  return (record, params) => {
    for (const g of guards) {
      const refusal = g(record, params);
      if (refusal !== undefined) return refusal;
    }
    return undefined;
  };
}

/** Returns a guard that passes when any guard passes. */
export function any<R, P>(...guards: Guard<R, P>[]): Guard<R, P> {
  return (record, params) => {
    for (const g of guards) {
      if (g(record, params) === undefined) return undefined;
    }
    return 'no guard passed';
  };
}

/** A guard that always passes. Use directly as a guard value. */
export const none: Guard<any, any> = () => undefined;

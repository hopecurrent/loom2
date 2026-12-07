import type { Adapter, Domain, Event } from './types.js';
import { walk } from './walk.js';

/** Upstream config: where to poll for what record types. */
export interface Upstream {
  url: string;
  types: string[]; // record types to poll from this upstream
}

/** Run one pass of the main loop for a domain. */
export async function runOnce(domain: Domain<any>, now: number): Promise<{ ran: boolean }> {
  // 1. Build the view (adapter reads → snapshot)
  const view = await domain.buildView(domain.adapter);

  // 2. Decide what moves to try (pure strategy)
  const events = domain.decide(view, now);

  if (events.length === 0) return { ran: true };

  // 3. For each event: walk the table → apply effects
  for (const event of events) {
    const record = findRecord(view, event.recordId);
    if (!record) continue; // stale event — record gone

    const result = walk(domain.table, record, event.kind, event.params);

    if (!result.ok) continue; // guard refused — stale or wrong event

    // 4. Apply each effect through the adapter
    for (const effectName of result.effects) {
      // Pass the result record (with new state) as params, merged with event params.
      // The adapter needs the full record to write; event params carry extra context.
      const params = { ...(event.params as Record<string, unknown>), ...result.record };
      const refusal = await domain.adapter.apply(effectName, params);
      if (refusal !== undefined) break; // adapter refused — stop this transition
    }
  }

  return { ran: true };
}

/** Poll upstream looms, merge their records into the adapter, then run one pass. */
export async function runOnceWithPolling(
  domain: Domain<any>,
  upstreams: Upstream[],
  now: number,
): Promise<{ ran: boolean }> {
  if (!domain.adapter.poll) {
    return runOnce(domain, now);
  }

  // Poll upstreams for new records
  for (const up of upstreams) {
    for (const type of up.types) {
      const since = await getLastCursor(domain.adapter, up.url, type);
      const envelopes = await domain.adapter.poll(up.url, type, since);
      for (const env of envelopes) {
        await domain.adapter.apply('ingest_envelope', env);
      }
    }
  }

  return runOnce(domain, now);
}

// ---- Internal helpers ----

function findRecord(view: unknown, recordId: string): { state: string } | undefined {
  // Walk the view object looking for an array that contains a record with this id.
  // This is intentionally generic — the view is domain-specific but records
  // always carry an `id` field.
  if (view === null || view === undefined) return undefined;
  if (Array.isArray(view)) {
    for (const item of view) {
      if (item && typeof item === 'object' && (item as any).id === recordId && 'state' in item) {
        return item as { state: string };
      }
    }
  }
  if (typeof view === 'object') {
    for (const value of Object.values(view as Record<string, unknown>)) {
      const found = findRecord(value, recordId);
      if (found) return found;
    }
  }
  return undefined;
}

async function getLastCursor(adapter: Adapter, upstreamUrl: string, type: string): Promise<number> {
  // The adapter stores cursors per (upstreamUrl, type). We call a synthetic read.
  // For now, return 0 — the adapter can track cursors in its apply() for 'ingest_envelope'.
  // This is a shortcut: cursor tracking belongs in the adapter.
  return 0;
}

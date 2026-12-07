// Dev loom domain: work items → candidates.
//
// A work item is a task with red tests. The dev loom processes it through
// the DFA: claim → start → finish → candidate. The gate is: tests go green
// and only allowed paths changed.

import type { Transition, Event, Adapter, Envelope, Domain } from '../core/types.js';
import { none } from '../core/types.js';

// ---- Record type ----

export type WorkItemState = 'queued' | 'leased' | 'running' | 'candidate' | 'done' | 'lost';

export interface WorkItem {
  id: string;
  state: WorkItemState;
  kind: string;           // 'fix' | 'refactor' | 'test'
  redTests: string[];     // tests that must go from red to green
  allowedPaths: string[]; // only these paths may be modified (e.g. ['src/'])
  fence?: number;         // lease timestamp (ms)
  branch?: string;        // git branch name
  head?: string;          // commit SHA
  testedOn?: string;      // base commit this was tested against
  greenTests?: string[];  // tests that passed
  changedFiles?: string[];// files modified
  failureReason?: string; // why it was rejected
}

// ---- Table ----

export const WORK_TABLE: Transition<WorkItem, WorkParams>[] = [
  { from: 'queued',    event: 'claim',   guard: none,                to: 'leased',    effects: ['write_item'] },
  { from: 'leased',    event: 'start',   guard: none,                to: 'running',   effects: ['write_item'] },
  { from: 'running',   event: 'finish',  guard: finishGuard,         to: 'candidate', effects: ['write_item'] },
  { from: 'candidate', event: 'accept',  guard: none,                to: 'done',      effects: ['write_item'] },
  { from: 'candidate', event: 'reject',  guard: none,                to: 'queued',    effects: ['write_item'] },
  { from: 'leased',    event: 'timeout', guard: none,                to: 'lost',      effects: ['write_item'] },
  { from: 'lost',      event: 'reclaim', guard: none,                to: 'queued',    effects: ['write_item'] },
  { from: '*',         event: '*',       guard: none,                to: undefined,   effects: [] },
];

// ---- Work params (passed through events to guards/effects) ----

export interface WorkParams {
  greenTests?: string[];
  changedFiles?: string[];
  testedOn?: string;
  failureReason?: string;
}

// ---- Guards ----

function finishGuard(record: WorkItem, params: WorkParams): string | undefined {
  if (!params.greenTests) return 'missing greenTests';
  if (!params.changedFiles) return 'missing changedFiles';

  // Gate: every red test must be green
  const greenSet = new Set(params.greenTests);
  const stillRed = record.redTests.filter(t => !greenSet.has(t));
  if (stillRed.length > 0) {
    return `tests still red: ${stillRed.join(', ')}`;
  }

  // Gate: only allowed paths changed
  const outside = params.changedFiles.filter(f =>
    !record.allowedPaths.some(p => f.startsWith(p))
  );
  if (outside.length > 0) {
    return `changed files outside allowed paths: ${outside.join(', ')}`;
  }

  return undefined; // pass
}

// ---- View ----

export interface DevView {
  items: WorkItem[];
  budget: { spentTodayUsd: number; capUsd: number };
  workers: { id: string; status: 'alive' | 'dead' }[];
}

// ---- Decide ----

export function decideDev(view: DevView, now: number): Event[] {
  const events: Event[] = [];
  const activeWorker = view.workers.find(w => w.status === 'alive');

  for (const item of view.items) {
    switch (item.state) {
      case 'queued': {
        // Claim one item if a worker is alive and budget remains
        if (activeWorker && view.budget.spentTodayUsd < view.budget.capUsd) {
          events.push({
            recordId: item.id,
            kind: 'claim',
            params: { fence: now + 300_000 }, // 5 minute lease
          });
          return events; // one at a time
        }
        break;
      }
      case 'leased': {
        // Timeout: if lease expired, reclaim
        if (item.fence && now > item.fence) {
          events.push({ recordId: item.id, kind: 'timeout', params: {} });
        }
        // Otherwise: start it
        else if (activeWorker) {
          events.push({ recordId: item.id, kind: 'start', params: {} });
        }
        break;
      }
      case 'lost': {
        // Reclaim lost items
        events.push({ recordId: item.id, kind: 'reclaim', params: {} });
        break;
      }
      // running → finish is triggered externally (worker reports results)
      // candidate → accept/reject comes from CI loom polling back
    }
  }

  return events;
}

// ---- Adapter ----

export function createDevAdapter(): Adapter & { items: () => WorkItem[] } {
  const items = new Map<string, WorkItem>();

  // Seed with a sample work item for testing
  const seedId = 'work-001';
  items.set(seedId, {
    id: seedId,
    state: 'queued',
    kind: 'fix',
    redTests: ['test_login_fails', 'test_signup_fails'],
    allowedPaths: ['src/'],
  });

  return {
    apply: async (name, params) => {
      switch (name) {
        case 'write_item': {
          const item = params as WorkItem;
          items.set(item.id, item);
          return undefined;
        }
        case 'ingest_envelope': {
          const env = params as Envelope;
          // If CI loom sent back a rejection or acceptance
          if (env.type === 'candidate-result') {
            const result = env.record as { workItemId: string; accepted: boolean; reason?: string };
            const item = items.get(result.workItemId);
            if (item && item.state === 'candidate') {
              if (result.accepted) {
                item.state = 'done';
              } else {
                item.state = 'queued';
                item.failureReason = result.reason;
              }
            }
          }
          return undefined;
        }
        default:
          return `dev adapter: unknown effect: ${name}`;
      }
    },
    items: () => [...items.values()],
  };
}

// ---- Domain assembly ----

export function createDevDomain(): Domain<any> {
  const adapter = createDevAdapter();

  return {
    name: 'dev-loom',
    table: WORK_TABLE,
    adapter,
    decide: decideDev,
    buildView: async (adapter) => ({
      items: (adapter as ReturnType<typeof createDevAdapter>).items(),
      budget: { spentTodayUsd: 0, capUsd: 100 },
      workers: [{ id: 'worker-1', status: 'alive' }],
    }),
  };
}

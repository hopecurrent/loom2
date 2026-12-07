// CI loom domain: candidates → admissions.
//
// The CI loom polls the dev loom for candidate records, runs the full test
// suite against them, and either admits (merge to main) or rejects (back to
// dev with failure reason).

import type { Transition, Event, Adapter, Envelope, Domain } from '../core/types.js';
import { none } from '../core/types.js';

// ---- Record type ----

export type CandidateState = 'queued' | 'testing' | 'admitted' | 'rejected';

export interface Candidate {
  id: string;
  state: CandidateState;
  workItemId: string;     // the dev loom work item this came from
  branch: string;
  head: string;           // commit SHA
  testedOn: string;       // base commit this was tested against
  greenTests: string[];   // tests that passed
  changedFiles: string[]; // files modified
  allowedPaths: string[]; // paths the work item permits
  kind: string;           // 'fix' | 'refactor' | 'test'
  failureReason?: string; // why CI rejected
}

// ---- Table ----

export const CI_TABLE: Transition<Candidate, CiParams>[] = [
  { from: 'queued',   event: 'test',   guard: none,              to: 'testing',  effects: ['write_candidate'] },
  { from: 'testing',  event: 'admit',  guard: ciGateGuard,       to: 'admitted', effects: ['write_candidate'] },
  { from: 'testing',  event: 'reject', guard: none,              to: 'rejected', effects: ['write_candidate'] },
  { from: 'rejected', event: 'retry',  guard: none,              to: 'queued',   effects: ['write_candidate'] },
  { from: '*',        event: '*',      guard: none,              to: undefined,  effects: [] },
];

// ---- Params ----

export interface CiParams {
  greenTests?: string[];
  changedFiles?: string[];
  failureReason?: string;
}

// ---- Guards ----

function ciGateGuard(record: Candidate, params: CiParams): string | undefined {
  if (!params.greenTests) return 'missing greenTests';
  if (!params.changedFiles) return 'missing changedFiles';

  // Re-verify: all tests must pass
  // In real CI, this runs the actual test suite. Here we check params.
  if (params.greenTests.length === 0) {
    return 'no tests passed';
  }

  // Re-verify: only allowed paths changed
  const outside = params.changedFiles.filter(f =>
    !record.allowedPaths.some(p => f.startsWith(p))
  );
  if (outside.length > 0) {
    return `changed files outside allowed paths: ${outside.join(', ')}`;
  }

  return undefined;
}

// ---- View ----

export interface CiView {
  candidates: Candidate[];
  mainBranchHead: string; // current main branch commit
}

// ---- Decide ----

export function decideCI(view: CiView, now: number): Event[] {
  const events: Event[] = [];

  for (const c of view.candidates) {
    switch (c.state) {
      case 'queued': {
        // Start testing
        events.push({ recordId: c.id, kind: 'test', params: {} });
        break;
      }
      case 'testing': {
        // Simulate: test against current main
        // In real CI, this would run the actual test suite.
        // Here: the test always passes (the dev loom already ran them).
        // CI re-runs to verify against current main (not the branch base).
        events.push({
          recordId: c.id,
          kind: 'admit',
          params: {
            greenTests: c.greenTests,
            changedFiles: c.changedFiles,
          },
        });
        break;
      }
      case 'rejected': {
        // Retry after some time
        events.push({ recordId: c.id, kind: 'retry', params: {} });
        break;
      }
    }
  }

  return events;
}

// ---- Adapter ----

export function createCiAdapter(): Adapter & { candidates: () => Candidate[] } {
  const candidates = new Map<string, Candidate>();

  return {
    apply: async (name, params) => {
      switch (name) {
        case 'write_candidate': {
          const c = params as Candidate;
          candidates.set(c.id, c);
          return undefined;
        }
        case 'ingest_envelope': {
          const env = params as Envelope;
          // Dev loom produced a candidate
          if (env.type === 'candidate') {
            const rec = env.record as Candidate;
            if (!candidates.has(rec.id)) {
              candidates.set(rec.id, rec);
            }
          }
          return undefined;
        }
        default:
          return `ci adapter: unknown effect: ${name}`;
      }
    },
    candidates: () => [...candidates.values()],
  };
}

// ---- Domain assembly ----

export function createCiDomain(): Domain<any> {
  const adapter = createCiAdapter();

  return {
    name: 'ci-loom',
    table: CI_TABLE,
    adapter,
    decide: decideCI,
    buildView: async (adapter) => ({
      candidates: (adapter as ReturnType<typeof createCiAdapter>).candidates(),
      mainBranchHead: 'abc1234', // placeholder
    }),
  };
}

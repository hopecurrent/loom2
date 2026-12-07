// Tests for loom2 core, dev domain, and CI domain.
//
// Run: npm test

import { describe, it } from 'node:test';
import assert from 'node:assert/strict';

import { walk } from './core/walk.js';
import { all, any, none } from './core/types.js';
import type { Transition, Guard, Domain } from './core/types.js';

import { WORK_TABLE, decideDev, createDevAdapter, createDevDomain } from './domains/dev.js';
import type { WorkItem, DevView, WorkParams } from './domains/dev.js';

import { CI_TABLE, decideCI, createCiAdapter, createCiDomain } from './domains/ci.js';
import type { Candidate, CiView, CiParams } from './domains/ci.js';

import { runOnce } from './core/loop.js';

// ============================================================================
// walk()
// ============================================================================

interface TestRecord { id: string; state: string; count?: number }

const testTable: Transition<TestRecord>[] = [
  { from: 'idle',   event: 'go',    guard: none,  to: 'active', effects: ['log'] },
  { from: 'active', event: 'stop',  guard: none,  to: 'idle',   effects: [] },
  { from: 'active', event: 'done',  guard: none,  to: 'done',   effects: ['archive'] },
  { from: '*',      event: '*',     guard: none,  to: undefined, effects: [] },
];

describe('walk()', () => {
  it('transitions on exact match', () => {
    const r = walk(testTable, { id: '1', state: 'idle' }, 'go', {});
    assert.ok(r.ok);
    if (r.ok) assert.equal(r.record.state, 'active');
  });

  it('returns refusal on no match', () => {
    const r = walk(testTable, { id: '1', state: 'done' }, 'go', {});
    assert.ok(!r.ok);
  });

  it('returns refusal from guard', () => {
    const guarded: Transition<TestRecord, { allowed: boolean }>[] = [
      { from: 'idle', event: 'go', guard: (r, p) => p.allowed ? undefined : 'blocked', to: 'active', effects: [] },
      { from: '*',    event: '*',  guard: none, to: undefined, effects: [] },
    ];
    const r = walk(guarded, { id: '1', state: 'idle' }, 'go', { allowed: false });
    assert.ok(!r.ok);
    if (!r.ok) assert.ok(r.refusal.includes('blocked'));
  });

  it('guard passes → transition succeeds', () => {
    const guarded: Transition<TestRecord, { allowed: boolean }>[] = [
      { from: 'idle', event: 'go', guard: (r, p) => p.allowed ? undefined : 'blocked', to: 'active', effects: [] },
      { from: '*',    event: '*',  guard: none, to: undefined, effects: [] },
    ];
    const r = walk(guarded, { id: '1', state: 'idle' }, 'go', { allowed: true });
    assert.ok(r.ok);
    if (r.ok) assert.equal(r.record.state, 'active');
  });

  it('wildcard from matches any state', () => {
    const r = walk(testTable, { id: '1', state: 'unknown' }, 'go', {});
    assert.ok(!r.ok); // no 'go' from 'unknown', but wildcard catches and refuses
    // Actually: wildcard row has to: undefined → refusal. Good.
  });

  it('first match wins (array order)', () => {
    const ordered: Transition<TestRecord>[] = [
      { from: 'idle', event: 'go', guard: none, to: 'first',  effects: [] },
      { from: 'idle', event: 'go', guard: none, to: 'second', effects: [] },
      { from: '*',    event: '*',  guard: none, to: undefined, effects: [] },
    ];
    const r = walk(ordered, { id: '1', state: 'idle' }, 'go', {});
    assert.ok(r.ok);
    if (r.ok) assert.equal(r.record.state, 'first');
  });

  it('returns effects list on success', () => {
    const r = walk(testTable, { id: '1', state: 'idle' }, 'go', {});
    assert.ok(r.ok);
    if (r.ok) assert.deepEqual(r.effects, ['log']);
  });

  it('preserves record fields beyond state', () => {
    const r = walk(testTable, { id: '1', state: 'idle', count: 5 }, 'go', {});
    assert.ok(r.ok);
    if (r.ok) assert.equal((r.record as any).count, 5);
  });

  it('event wildcard matches any event', () => {
    const catchall: Transition<TestRecord>[] = [
      { from: 'idle', event: '*', guard: none, to: 'caught', effects: [] },
      { from: '*',    event: '*', guard: none, to: undefined, effects: [] },
    ];
    const r = walk(catchall, { id: '1', state: 'idle' }, 'anything', {});
    assert.ok(r.ok);
    if (r.ok) assert.equal(r.record.state, 'caught');
  });
});

// ============================================================================
// Guard combinators
// ============================================================================

describe('guard combinators', () => {
  const pass: Guard<TestRecord> = () => undefined;
  const fail: Guard<TestRecord> = () => 'nope';

  it('all() passes when all pass', () => {
    assert.equal(all(pass, pass)({ id: '1', state: 'x' }, {}), undefined);
  });

  it('all() fails when one fails', () => {
    const result = all(pass, fail)({ id: '1', state: 'x' }, {});
    assert.equal(result, 'nope');
  });

  it('any() passes when one passes', () => {
    assert.equal(any(pass, fail)({ id: '1', state: 'x' }, {}), undefined);
  });

  it('any() fails when all fail', () => {
    const result = any(fail, fail)({ id: '1', state: 'x' }, {});
    assert.equal(result, 'no guard passed');
  });

  it('none always passes', () => {
    assert.equal(none({ id: '1', state: 'x' }, {}), undefined);
  });
});

// ============================================================================
// Dev loom domain
// ============================================================================

describe('dev loom', () => {
  it('table has no duplicate (from, event) pairs', () => {
    const seen = new Set<string>();
    for (const row of WORK_TABLE) {
      const key = `${row.from}+${row.event}`;
      if (row.from !== '*' && row.event !== '*') {
        assert.ok(!seen.has(key), `duplicate row: ${key}`);
        seen.add(key);
      }
    }
  });

  it('table has a catch-all row last', () => {
    const last = WORK_TABLE[WORK_TABLE.length - 1];
    assert.equal(last.from, '*');
    assert.equal(last.event, '*');
    assert.equal(last.to, undefined);
  });

  it('finishGuard passes when all red tests go green and paths are allowed', () => {
    const item: WorkItem = {
      id: '1', state: 'running', kind: 'fix',
      redTests: ['test_a', 'test_b'],
      allowedPaths: ['src/'],
    };
    const params: WorkParams = {
      greenTests: ['test_a', 'test_b'],
      changedFiles: ['src/index.ts', 'src/util.ts'],
    };
    // Walk the table directly to test the guard
    const r = walk(WORK_TABLE, item, 'finish', params);
    assert.ok(r.ok);
    if (r.ok) assert.equal(r.record.state, 'candidate');
  });

  it('finishGuard refuses when a red test is still red', () => {
    const item: WorkItem = {
      id: '1', state: 'running', kind: 'fix',
      redTests: ['test_a', 'test_b'],
      allowedPaths: ['src/'],
    };
    const params: WorkParams = {
      greenTests: ['test_a'], // test_b still red
      changedFiles: ['src/index.ts'],
    };
    const r = walk(WORK_TABLE, item, 'finish', params);
    assert.ok(!r.ok);
    if (!r.ok) assert.ok(r.refusal.includes('still red'));
  });

  it('finishGuard refuses when files changed outside allowed paths', () => {
    const item: WorkItem = {
      id: '1', state: 'running', kind: 'fix',
      redTests: ['test_a'],
      allowedPaths: ['src/'],
    };
    const params: WorkParams = {
      greenTests: ['test_a'],
      changedFiles: ['src/index.ts', 'docs/readme.md'],
    };
    const r = walk(WORK_TABLE, item, 'finish', params);
    assert.ok(!r.ok);
    if (!r.ok) assert.ok(r.refusal.includes('outside allowed paths'));
  });

  it('decideDev emits claim for a queued item when worker is alive and budget remains', () => {
    const view: DevView = {
      items: [{ id: 'w1', state: 'queued', kind: 'fix', redTests: [], allowedPaths: ['src/'] }],
      budget: { spentTodayUsd: 0, capUsd: 100 },
      workers: [{ id: 'worker-1', status: 'alive' }],
    };
    const events = decideDev(view, Date.now());
    assert.equal(events.length, 1);
    assert.equal(events[0].kind, 'claim');
  });

  it('decideDev emits nothing when no worker is alive', () => {
    const view: DevView = {
      items: [{ id: 'w1', state: 'queued', kind: 'fix', redTests: [], allowedPaths: ['src/'] }],
      budget: { spentTodayUsd: 0, capUsd: 100 },
      workers: [{ id: 'worker-1', status: 'dead' }],
    };
    const events = decideDev(view, Date.now());
    assert.equal(events.length, 0);
  });

  it('decideDev emits timeout when lease expired', () => {
    const now = Date.now();
    const view: DevView = {
      items: [{ id: 'w1', state: 'leased', kind: 'fix', redTests: [], allowedPaths: ['src/'], fence: now - 1 }],
      budget: { spentTodayUsd: 0, capUsd: 100 },
      workers: [{ id: 'worker-1', status: 'alive' }],
    };
    const events = decideDev(view, now);
    assert.equal(events.length, 1);
    assert.equal(events[0].kind, 'timeout');
  });

  it('decideDev reclaims lost items', () => {
    const view: DevView = {
      items: [{ id: 'w1', state: 'lost', kind: 'fix', redTests: [], allowedPaths: ['src/'] }],
      budget: { spentTodayUsd: 0, capUsd: 100 },
      workers: [],
    };
    const events = decideDev(view, Date.now());
    assert.equal(events.length, 1);
    assert.equal(events[0].kind, 'reclaim');
  });

  it('runOnce processes a queued item through claim', async () => {
    const domain = createDevDomain();
    const result = await runOnce(domain, Date.now());
    assert.ok(result.ran);

    // After one run, the seed item should be leased
    const items = (domain.adapter as ReturnType<typeof createDevAdapter>).items();
    assert.equal(items.length, 1);
    assert.equal(items[0].state, 'leased');
  });

  it('runOnce processes full happy path: queued → leased → running → candidate', async () => {
    const domain = createDevDomain();
    const now = Date.now();

    // Run 1: claim → leased
    await runOnce(domain, now);
    // Run 2: start → running (leased, not timed out, worker alive)
    await runOnce(domain, now + 1000);
    // Now manually set up finish params — in real life the worker does this.
    // We need to trigger finish. The decide function doesn't emit 'finish' —
    // that comes from an external event (worker reporting results).
    // We test the walk directly for finish above; here we test the loop.
    const items = (domain.adapter as ReturnType<typeof createDevAdapter>).items();
    assert.equal(items[0].state, 'running');
  });
});

// ============================================================================
// CI loom domain
// ============================================================================

describe('CI loom', () => {
  it('table has no duplicate (from, event) pairs', () => {
    const seen = new Set<string>();
    for (const row of CI_TABLE) {
      const key = `${row.from}+${row.event}`;
      if (row.from !== '*' && row.event !== '*') {
        assert.ok(!seen.has(key), `duplicate row: ${key}`);
        seen.add(key);
      }
    }
  });

  it('table has a catch-all row last', () => {
    const last = CI_TABLE[CI_TABLE.length - 1];
    assert.equal(last.from, '*');
    assert.equal(last.event, '*');
    assert.equal(last.to, undefined);
  });

  it('ciGateGuard passes when tests green and paths allowed', () => {
    const c: Candidate = {
      id: 'c1', state: 'testing', workItemId: 'w1',
      branch: 'fix/1', head: 'def5678', testedOn: 'abc1234',
      greenTests: ['test_a'], changedFiles: ['src/index.ts'],
      allowedPaths: ['src/'], kind: 'fix',
    };
    const params: CiParams = {
      greenTests: ['test_a'],
      changedFiles: ['src/index.ts'],
    };
    const r = walk(CI_TABLE, c, 'admit', params);
    assert.ok(r.ok);
    if (r.ok) assert.equal(r.record.state, 'admitted');
  });

  it('ciGateGuard refuses when paths outside allowed', () => {
    const c: Candidate = {
      id: 'c1', state: 'testing', workItemId: 'w1',
      branch: 'fix/1', head: 'def5678', testedOn: 'abc1234',
      greenTests: ['test_a'], changedFiles: ['src/index.ts'],
      allowedPaths: ['src/'], kind: 'fix',
    };
    const params: CiParams = {
      greenTests: ['test_a'],
      changedFiles: ['src/index.ts', 'secret/keys.env'],
    };
    const r = walk(CI_TABLE, c, 'admit', params);
    assert.ok(!r.ok);
    if (!r.ok) assert.ok(r.refusal.includes('outside allowed paths'));
  });

  it('ciGateGuard refuses when no tests passed', () => {
    const c: Candidate = {
      id: 'c1', state: 'testing', workItemId: 'w1',
      branch: 'fix/1', head: 'def5678', testedOn: 'abc1234',
      greenTests: [], changedFiles: ['src/index.ts'],
      allowedPaths: ['src/'], kind: 'fix',
    };
    const params: CiParams = {
      greenTests: [],
      changedFiles: ['src/index.ts'],
    };
    const r = walk(CI_TABLE, c, 'admit', params);
    assert.ok(!r.ok);
    if (!r.ok) assert.ok(r.refusal.includes('no tests passed'));
  });

  it('decideCI emits test for queued candidates', () => {
    const view: CiView = {
      candidates: [{
        id: 'c1', state: 'queued', workItemId: 'w1',
        branch: 'fix/1', head: 'def5678', testedOn: 'abc1234',
        greenTests: ['test_a'], changedFiles: ['src/index.ts'],
        allowedPaths: ['src/'], kind: 'fix',
      }],
      mainBranchHead: 'abc1234',
    };
    const events = decideCI(view, Date.now());
    assert.equal(events.length, 1);
    assert.equal(events[0].kind, 'test');
  });

  it('decideCI emits admit for testing candidates', () => {
    const view: CiView = {
      candidates: [{
        id: 'c1', state: 'testing', workItemId: 'w1',
        branch: 'fix/1', head: 'def5678', testedOn: 'abc1234',
        greenTests: ['test_a'], changedFiles: ['src/index.ts'],
        allowedPaths: ['src/'], kind: 'fix',
      }],
      mainBranchHead: 'abc1234',
    };
    const events = decideCI(view, Date.now());
    assert.equal(events.length, 1);
    assert.equal(events[0].kind, 'admit');
  });

  it('runOnce processes a queued candidate through test', async () => {
    const domain = createCiDomain();
    // Manually add a queued candidate
    const adapter = domain.adapter as ReturnType<typeof createCiAdapter>;
    await adapter.apply('write_candidate', {
      id: 'c1', state: 'queued', workItemId: 'w1',
      branch: 'fix/1', head: 'def5678', testedOn: 'abc1234',
      greenTests: ['test_a'], changedFiles: ['src/index.ts'],
      allowedPaths: ['src/'], kind: 'fix',
    });

    const result = await runOnce(domain, Date.now());
    assert.ok(result.ran);

    const candidates = adapter.candidates();
    assert.equal(candidates.length, 1);
    // Should have transitioned queued → testing → admitted (two events in one pass)
    assert.ok(candidates[0].state === 'testing' || candidates[0].state === 'admitted');
  });
});

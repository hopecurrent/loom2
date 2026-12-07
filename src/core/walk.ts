import type { Transition, WalkResult } from './types.js';

/**
 * Walk the DFA table for one (record, event, params) triple.
 *
 * Scans the table in array order. The first row whose `from` matches the
 * record's state (exact or '*') AND whose `event` matches the given event
 * (exact or '*') is used. `'*'` rows must appear after all concrete rows.
 *
 * If no row matches: refusal.
 * If a guard returns a string: refusal with that reason.
 * If guard passes and `to` is undefined: refusal (catch-all row).
 * If guard passes and `to` is defined: ok, with new state and effects.
 */
export function walk<R extends { state: string }, P = unknown>(
  table: Transition<R, P>[],
  record: R,
  event: string,
  params: P,
): WalkResult<R> {
  for (const row of table) {
    const fromMatches = row.from === '*' || row.from === record.state;
    const eventMatches = row.event === '*' || row.event === event;
    if (!fromMatches || !eventMatches) continue;

    // Guard check
    if (row.guard) {
      const refusal = row.guard(record, params);
      if (refusal !== undefined) {
        return { ok: false, refusal, record };
      }
    }

    // If `to` is undefined, this row refuses (catch-all)
    if (row.to === undefined) {
      return { ok: false, refusal: `no transition: ${record.state} + ${event}`, record };
    }

    // Success — transition to new state
    const effects = row.effects ?? [];
    return {
      ok: true,
      record: { ...record, state: row.to },
      effects,
    };
  }

  // No row matched
  return {
    ok: false,
    refusal: `no transition: ${record.state} + ${event}`,
    record,
  };
}

export interface CircuitResultEvent {
  eventId: string;
  sequence: number;
  type: 'result';
  playerId: string;
  points: number;
}

export interface CircuitCorrectionEvent {
  eventId: string;
  sequence: number;
  type: 'correction';
  resultEventId: string;
  points: number;
}

export interface CircuitWithdrawalEvent {
  eventId: string;
  sequence: number;
  type: 'withdrawal';
  resultEventId: string;
}

export type CircuitHistoryEvent =
  | CircuitResultEvent
  | CircuitCorrectionEvent
  | CircuitWithdrawalEvent;

export interface CircuitStanding {
  playerId: string;
  points: number;
  rank: number;
}

interface EffectiveResult {
  playerId: string;
  sequence: number;
  points: number;
  withdrawn: boolean;
}

function assertPoints(points: number): void {
  if (!Number.isSafeInteger(points) || points < 0) {
    throw new Error('Circuit points must be a non-negative safe integer');
  }
}

function eventFingerprint(event: CircuitHistoryEvent): string {
  switch (event.type) {
    case 'result':
      return JSON.stringify([event.type, event.eventId, event.sequence, event.playerId, event.points]);
    case 'correction':
      return JSON.stringify([
        event.type,
        event.eventId,
        event.sequence,
        event.resultEventId,
        event.points,
      ]);
    case 'withdrawal':
      return JSON.stringify([event.type, event.eventId, event.sequence, event.resultEventId]);
  }
}

function compareStableId(left: string, right: string): number {
  return left < right ? -1 : left > right ? 1 : 0;
}

/**
 * Replay the canonical event history into circuit totals. Exact duplicate
 * deliveries are ignored; conflicting event IDs and invalid references fail
 * explicitly rather than producing a plausible but incorrect ranking.
 */
export function calculateCircuitStandings(events: readonly CircuitHistoryEvent[]): CircuitStanding[] {
  const uniqueEvents = new Map<string, CircuitHistoryEvent>();
  const fingerprints = new Map<string, string>();

  for (const event of events) {
    if (
      typeof event.eventId !== 'string' ||
      !event.eventId.trim() ||
      !Number.isSafeInteger(event.sequence) ||
      event.sequence < 0
    ) {
      throw new Error('Circuit events require a non-empty ID and non-negative sequence');
    }
    if (event.type === 'result') {
      if (typeof event.playerId !== 'string' || !event.playerId.trim()) {
        throw new Error('Result events require a player ID');
      }
      assertPoints(event.points);
    } else if (event.type === 'correction' || event.type === 'withdrawal') {
      if (typeof event.resultEventId !== 'string' || !event.resultEventId.trim()) {
        throw new Error('Circuit adjustments require a result event ID');
      }
      if (event.type === 'correction') assertPoints(event.points);
    } else {
      throw new Error('Invalid circuit history event type');
    }

    const fingerprint = eventFingerprint(event);
    const previousFingerprint = fingerprints.get(event.eventId);
    if (previousFingerprint !== undefined) {
      if (previousFingerprint !== fingerprint) {
        throw new Error(`Conflicting duplicate circuit event: ${event.eventId}`);
      }
      continue;
    }
    fingerprints.set(event.eventId, fingerprint);
    uniqueEvents.set(event.eventId, event);
  }

  const orderedEvents = [...uniqueEvents.values()].sort(
    (left, right) => left.sequence - right.sequence || compareStableId(left.eventId, right.eventId),
  );
  const results = new Map<string, EffectiveResult>();

  for (const event of orderedEvents) {
    if (event.type === 'result') {
      results.set(event.eventId, {
        playerId: event.playerId,
        sequence: event.sequence,
        points: event.points,
        withdrawn: false,
      });
      continue;
    }

    const result = results.get(event.resultEventId);
    if (!result || event.sequence <= result.sequence) {
      throw new Error(`Circuit adjustment ${event.eventId} references an unavailable result`);
    }
    if (event.type === 'correction') {
      result.points = event.points;
    } else {
      result.withdrawn = true;
    }
  }

  const totals = new Map<string, number>();
  for (const result of results.values()) {
    if (result.withdrawn) continue;
    const total = (totals.get(result.playerId) ?? 0) + result.points;
    if (!Number.isSafeInteger(total)) {
      throw new Error(`Circuit points overflow for player ${result.playerId}`);
    }
    totals.set(result.playerId, total);
  }

  const ranked = [...totals.entries()]
    .map(([playerId, points]) => ({ playerId, points, rank: 0 }))
    .sort((left, right) => right.points - left.points || compareStableId(left.playerId, right.playerId));

  let rank = 0;
  ranked.forEach((standing, index) => {
    if (index === 0 || standing.points !== ranked[index - 1].points) {
      rank = index + 1;
    }
    standing.rank = rank;
  });
  return ranked;
}

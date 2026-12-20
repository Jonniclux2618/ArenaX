const test = require('node:test');
const assert = require('node:assert/strict');
const fc = require('fast-check');
const { calculateCircuitStandings } = require('../dist/services/tournament-circuit.service.js');

const generatedHistories = fc
  .array(
    fc.record({
      player: fc.integer({ min: 0, max: 5 }),
      points: fc.integer({ min: 0, max: 1000 }),
      correction: fc.option(fc.integer({ min: 0, max: 1000 }), { nil: null }),
      withdrawn: fc.boolean(),
    }),
    { maxLength: 20 },
  )
  .map((entries) =>
    entries.flatMap((entry, index) => {
      const resultEventId = `result-${index}`;
      const history = [{
        eventId: resultEventId,
        sequence: index * 3,
        type: 'result',
        playerId: `player-${entry.player}`,
        points: entry.points,
      }];
      if (entry.correction !== null) {
        history.push({
          eventId: `correction-${index}`,
          sequence: index * 3 + 1,
          type: 'correction',
          resultEventId,
          points: entry.correction,
        });
      }
      if (entry.withdrawn) {
        history.push({
          eventId: `withdrawal-${index}`,
          sequence: index * 3 + 2,
          type: 'withdrawal',
          resultEventId,
        });
      }
      return history;
    }),
  );

test('generated event histories replay identically across reorder and duplicate delivery', () => {
  fc.assert(
    fc.property(generatedHistories, (history) => {
      const expected = calculateCircuitStandings(history);
      const replayed = calculateCircuitStandings([...history].reverse().concat(history));
      assert.deepStrictEqual(replayed, expected);
    }),
    { numRuns: 250, seed: 356359 },
  );
});

test('generated corrections and withdrawals determine totals and shared qualification ranks', () => {
  fc.assert(
    fc.property(generatedHistories, (history) => {
      const expectedTotals = new Map();
      const effectiveResults = new Map();
      for (const event of history) {
        if (event.type === 'result') {
          effectiveResults.set(event.eventId, {
            playerId: event.playerId,
            points: event.points,
            withdrawn: false,
          });
        } else if (event.type === 'correction') {
          effectiveResults.get(event.resultEventId).points = event.points;
        } else {
          effectiveResults.get(event.resultEventId).withdrawn = true;
        }
      }
      for (const result of effectiveResults.values()) {
        if (!result.withdrawn) {
          expectedTotals.set(
            result.playerId,
            (expectedTotals.get(result.playerId) ?? 0) + result.points,
          );
        }
      }

      const expectedByPoints = [...expectedTotals.entries()]
        .map(([playerId, points]) => ({ playerId, points, rank: 0 }))
        .sort((left, right) => right.points - left.points || left.playerId.localeCompare(right.playerId));
      expectedByPoints.forEach((standing, index) => {
        standing.rank =
          index > 0 && standing.points === expectedByPoints[index - 1].points
            ? expectedByPoints[index - 1].rank
            : index + 1;
      });
      assert.deepStrictEqual(calculateCircuitStandings(history), expectedByPoints);
    }),
    { numRuns: 250, seed: 356358 },
  );
});

test('corrections, ties, withdrawals, and repeated delivery produce stable standings', () => {
  const history = [
    { eventId: 'a-result', sequence: 1, type: 'result', playerId: 'a', points: 10 },
    { eventId: 'a-correction', sequence: 2, type: 'correction', resultEventId: 'a-result', points: 15 },
    { eventId: 'b-result', sequence: 3, type: 'result', playerId: 'b', points: 15 },
    { eventId: 'c-result', sequence: 4, type: 'result', playerId: 'c', points: 100 },
    { eventId: 'c-withdrawal', sequence: 5, type: 'withdrawal', resultEventId: 'c-result' },
  ];

  assert.deepStrictEqual(calculateCircuitStandings([...history, ...history]), [
    { playerId: 'a', points: 15, rank: 1 },
    { playerId: 'b', points: 15, rank: 1 },
  ]);
});

test('conflicting duplicate IDs and corrections without an earlier result are rejected', () => {
  const result = {
    eventId: 'result',
    sequence: 1,
    type: 'result',
    playerId: 'player',
    points: 10,
  };
  assert.throws(
    () => calculateCircuitStandings([result, { ...result, points: 11 }]),
    /Conflicting duplicate circuit event/,
  );
  assert.throws(
    () =>
      calculateCircuitStandings([
        { eventId: 'correction', sequence: 2, type: 'correction', resultEventId: 'missing', points: 5 },
      ]),
    /references an unavailable result/,
  );
});

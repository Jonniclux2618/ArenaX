import test from 'node:test';
import assert from 'node:assert/strict';

test('evaluateDivisionPromotion splits promoted, retained, and relegated players', async () => {
  const { evaluateDivisionPromotion } = await import('../dist/services/division-promotion.service.js');
  const outcome = evaluateDivisionPromotion(
    [
      { playerId: 'p1', points: 10 },
      { playerId: 'p2', points: 30 },
      { playerId: 'p3', points: 20 },
      { playerId: 'p4', points: 5 },
    ],
    1,
    1,
  );
  assert.deepEqual(outcome, {
    promoted: ['p2'],
    retained: ['p3', 'p1'],
    relegated: ['p4'],
  });
});

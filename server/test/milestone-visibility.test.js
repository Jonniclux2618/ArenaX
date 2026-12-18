import test from 'node:test';
import assert from 'node:assert';

test('milestone visibility enforces owner, friend, and public access rules', async () => {
  const { filterVisibleMilestones } = await import('../dist/services/milestone-visibility.service.js');
  const milestones = [
    { id: 'm1', ownerId: 'p1', title: 'First Win', achievedAt: '2026-01-01T00:00:00Z' },
    { id: 'm2', ownerId: 'p1', title: 'Rank S', achievedAt: '2026-01-02T00:00:00Z' },
    { id: 'm3', ownerId: 'p1', title: 'Secret Title', achievedAt: '2026-01-03T00:00:00Z' },
  ];
  const prefs = {
    defaultVisibility: 'public',
    overrides: { m2: 'friends', m3: 'private' },
  };

  assert.deepStrictEqual(
    filterVisibleMilestones(milestones, prefs, { viewerId: null, isFriend: false }).map((m) => m.id),
    ['m1'],
  );
  assert.deepStrictEqual(
    filterVisibleMilestones(milestones, prefs, { viewerId: 'p2', isFriend: true }).map((m) => m.id),
    ['m1', 'm2'],
  );
  assert.deepStrictEqual(
    filterVisibleMilestones(milestones, prefs, { viewerId: 'p1', isFriend: false }).map((m) => m.id),
    ['m1', 'm2', 'm3'],
  );
});

import test from 'node:test';
import assert from 'node:assert';

test('VersionedWebhookRegistry validates HTTPS URLs and filters by event and schema version', async () => {
  const { VersionedWebhookRegistry } = await import('../dist/services/webhook-registry.service.js');
  const registry = new VersionedWebhookRegistry();

  assert.throws(() =>
    registry.register({
      id: 'bad',
      clientId: 'c1',
      targetUrl: 'http://insecure.example.com/hook',
      events: ['match.settled'],
      schemaVersion: 'v1',
    }),
  );

  registry.register({
    id: 'sub-1',
    clientId: 'c1',
    targetUrl: 'https://partner.example.com/v1',
    events: ['match.settled', 'order.filled'],
    schemaVersion: 'v1',
  });
  registry.register({
    id: 'sub-2',
    clientId: 'c2',
    targetUrl: 'https://partner.example.com/v2',
    events: ['match.settled'],
    schemaVersion: 'v2',
  });

  assert.strictEqual(registry.findMatching('match.settled').length, 2);
  assert.strictEqual(registry.findMatching('match.settled', 'v2').length, 1);
  registry.deactivate('sub-2');
  assert.strictEqual(registry.findMatching('match.settled', 'v2').length, 0);
});

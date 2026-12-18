import test from 'node:test';
import assert from 'node:assert';

test('ClientConsentRegistry enforces granular scope checks, expiry, and revocation', async () => {
  const { ClientConsentRegistry } = await import('../dist/services/client-consent.service.js');
  const registry = new ClientConsentRegistry();

  registry.grant('u1', 'app-1', ['profile:read', 'matches:read'], 1_000, 10_000);
  assert.strictEqual(registry.hasScopes('u1', 'app-1', ['profile:read'], 2_000), true);
  assert.strictEqual(registry.hasScopes('u1', 'app-1', ['wallet:write'], 2_000), false);
  assert.strictEqual(registry.hasScopes('u1', 'app-1', ['profile:read'], 10_000), false);

  registry.revokeScopes('u1', 'app-1', ['matches:read']);
  assert.strictEqual(registry.hasScopes('u1', 'app-1', ['matches:read'], 2_000), false);
  assert.strictEqual(registry.hasScopes('u1', 'app-1', ['profile:read'], 2_000), true);
});

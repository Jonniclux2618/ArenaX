export type WorkerRole =
  | 'payout_reconciler'
  | 'export_processor'
  | 'webhook_dispatcher'
  | 'cache_warmer';

export interface WorkerServiceIdentity {
  readonly workerId: string;
  readonly role: WorkerRole;
  readonly allowedScopes: ReadonlySet<string>;
}

const ROLE_SCOPES: Record<WorkerRole, readonly string[]> = {
  payout_reconciler: ['ledger:read', 'payout:reconcile'],
  export_processor: ['export:read', 'export:write_artifact'],
  webhook_dispatcher: ['webhook:read', 'webhook:deliver'],
  cache_warmer: ['catalog:read', 'cache:write'],
};

export function createWorkerIdentity(workerId: string, role: WorkerRole): WorkerServiceIdentity {
  if (!workerId.trim()) {
    throw new Error('workerId must be non-empty');
  }
  return Object.freeze({
    workerId: workerId.trim(),
    role,
    allowedScopes: new Set(ROLE_SCOPES[role]),
  });
}

export function authorizeWorkerScope(identity: WorkerServiceIdentity, requiredScope: string): boolean {
  if (requiredScope === '*' || requiredScope.startsWith('admin:')) {
    return false;
  }
  return identity.allowedScopes.has(requiredScope);
}

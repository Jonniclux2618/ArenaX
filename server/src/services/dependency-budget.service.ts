export interface DependencyTimeoutPolicy {
  dependency: string;
  defaultTimeoutMs: number;
  maxTimeoutMs: number;
  minViableBudgetMs: number;
  maxRetries: number;
}

export interface BudgetAllocation {
  allowed: boolean;
  effectiveTimeoutMs: number;
  allowedRetries: number;
  reason: string;
}

export function allocateDependencyBudget(
  policy: DependencyTimeoutPolicy,
  remainingRequestBudgetMs: number,
  requestedTimeoutMs?: number,
): BudgetAllocation {
  if (remainingRequestBudgetMs < policy.minViableBudgetMs) {
    return {
      allowed: false,
      effectiveTimeoutMs: 0,
      allowedRetries: 0,
      reason: `Remaining budget (${remainingRequestBudgetMs}ms) is below minimum viable threshold (${policy.minViableBudgetMs}ms) for ${policy.dependency}.`,
    };
  }

  const desired = requestedTimeoutMs ?? policy.defaultTimeoutMs;
  const clamped = Math.min(desired, policy.maxTimeoutMs, remainingRequestBudgetMs);
  const maxAttemptsByBudget = Math.max(1, Math.floor(remainingRequestBudgetMs / Math.max(1, clamped)));
  const allowedRetries = Math.min(policy.maxRetries, Math.max(0, maxAttemptsByBudget - 1));

  return {
    allowed: true,
    effectiveTimeoutMs: clamped,
    allowedRetries,
    reason: 'Allocated within request and dependency timeout budgets.',
  };
}

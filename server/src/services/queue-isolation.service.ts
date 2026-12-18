export type QueueCriticality = 'critical' | 'standard' | 'bulk';

export interface IsolatedJob {
  id: string;
  tenantId: string;
  criticality: QueueCriticality;
  payload: unknown;
}

export class FairIsolatedQueue {
  private readonly lanes: Record<QueueCriticality, IsolatedJob[]> = {
    critical: [],
    standard: [],
    bulk: [],
  };
  private readonly tenantPending = new Map<string, number>();

  constructor(private readonly maxPendingPerTenant: number) {}

  enqueue(job: IsolatedJob): boolean {
    const count = this.tenantPending.get(job.tenantId) ?? 0;
    if (count >= this.maxPendingPerTenant) {
      return false;
    }
    this.lanes[job.criticality].push(job);
    this.tenantPending.set(job.tenantId, count + 1);
    return true;
  }

  dequeueNext(): IsolatedJob | undefined {
    const order: QueueCriticality[] = ['critical', 'standard', 'bulk'];
    for (const lane of order) {
      const next = this.lanes[lane].shift();
      if (next) {
        const prev = this.tenantPending.get(next.tenantId) ?? 1;
        this.tenantPending.set(next.tenantId, Math.max(0, prev - 1));
        return next;
      }
    }
    return undefined;
  }
}

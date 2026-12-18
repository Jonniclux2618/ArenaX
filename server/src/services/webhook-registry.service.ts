export type WebhookSchemaVersion = 'v1' | 'v2';

export interface WebhookSubscriptionInput {
  id: string;
  clientId: string;
  targetUrl: string;
  events: string[];
  schemaVersion: WebhookSchemaVersion;
}

export interface WebhookSubscription extends WebhookSubscriptionInput {
  active: boolean;
  createdAtMs: number;
}

export class VersionedWebhookRegistry {
  private readonly subscriptions = new Map<string, WebhookSubscription>();

  register(input: WebhookSubscriptionInput, nowMs = Date.now()): WebhookSubscription {
    const parsed = new URL(input.targetUrl);
    if (parsed.protocol !== 'https:') {
      throw new Error('Webhook targetUrl must use HTTPS');
    }
    const uniqueEvents = Array.from(new Set(input.events.map((e) => e.trim()).filter(Boolean)));
    if (uniqueEvents.length === 0) {
      throw new Error('Webhook subscription must specify at least one event');
    }
    const record: WebhookSubscription = {
      ...input,
      events: uniqueEvents,
      active: true,
      createdAtMs: nowMs,
    };
    this.subscriptions.set(input.id, record);
    return record;
  }

  deactivate(id: string): boolean {
    const sub = this.subscriptions.get(id);
    if (!sub) return false;
    sub.active = false;
    return true;
  }

  findMatching(eventType: string, schemaVersion?: WebhookSchemaVersion): WebhookSubscription[] {
    return Array.from(this.subscriptions.values()).filter(
      (s) =>
        s.active &&
        s.events.includes(eventType) &&
        (schemaVersion === undefined || s.schemaVersion === schemaVersion),
    );
  }
}

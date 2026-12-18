export type RefundReasonCode =
  | 'DELIVERY_FAILED'
  | 'FRAUD_REVERSAL'
  | 'DUPLICATE_CHARGE'
  | 'DISPUTE_UPHELD';

export interface MarketplaceOrderForRefund {
  orderId: string;
  buyerId: string;
  amount: bigint;
  settledAtMs: number;
  refunded: boolean;
}

export interface RefundRequest {
  order: MarketplaceOrderForRefund;
  actorId: string;
  reasonCode: RefundReasonCode;
  maxRefundWindowMs: number;
  nowMs?: number;
}

export interface RefundAuditRecord {
  readonly orderId: string;
  readonly buyerId: string;
  readonly actorId: string;
  readonly reasonCode: RefundReasonCode;
  readonly refundedAmount: bigint;
  readonly recordedAtMs: number;
}

export interface RefundDecision {
  approved: boolean;
  code: 'APPROVED' | 'ALREADY_REFUNDED' | 'WINDOW_EXPIRED' | 'INVALID_ACTOR';
  auditRecord?: RefundAuditRecord;
}

export function evaluateMarketplaceRefund(req: RefundRequest): RefundDecision {
  const nowMs = req.nowMs ?? Date.now();
  if (!req.actorId.trim()) {
    return { approved: false, code: 'INVALID_ACTOR' };
  }
  if (req.order.refunded) {
    return { approved: false, code: 'ALREADY_REFUNDED' };
  }
  if (
    req.reasonCode !== 'FRAUD_REVERSAL' &&
    nowMs - req.order.settledAtMs > req.maxRefundWindowMs
  ) {
    return { approved: false, code: 'WINDOW_EXPIRED' };
  }
  return {
    approved: true,
    code: 'APPROVED',
    auditRecord: Object.freeze({
      orderId: req.order.orderId,
      buyerId: req.order.buyerId,
      actorId: req.actorId.trim(),
      reasonCode: req.reasonCode,
      refundedAmount: req.order.amount,
      recordedAtMs: nowMs,
    }),
  };
}

export type ItemBindingState = 'tradable' | 'account_bound' | 'cooldown_locked' | 'escrowed';

export interface TransferableItem {
  itemId: string;
  ownerId: string;
  bindingState: ItemBindingState;
  transferableAfterMs?: number;
}

export interface TransferEvaluation {
  allowed: boolean;
  code:
    | 'OK'
    | 'NOT_OWNER'
    | 'SELF_TRANSFER'
    | 'ACCOUNT_BOUND'
    | 'ESCROW_LOCKED'
    | 'COOLDOWN_ACTIVE';
  message: string;
}

export function evaluateItemTransfer(
  item: TransferableItem,
  fromAccountId: string,
  toAccountId: string,
  nowMs = Date.now(),
): TransferEvaluation {
  if (item.ownerId !== fromAccountId) {
    return { allowed: false, code: 'NOT_OWNER', message: 'Caller does not own this item.' };
  }
  if (fromAccountId === toAccountId) {
    return { allowed: false, code: 'SELF_TRANSFER', message: 'Cannot transfer an item to the same account.' };
  }
  if (item.bindingState === 'account_bound') {
    return { allowed: false, code: 'ACCOUNT_BOUND', message: 'Item is permanently account-bound.' };
  }
  if (item.bindingState === 'escrowed') {
    return { allowed: false, code: 'ESCROW_LOCKED', message: 'Item is currently locked in active escrow.' };
  }
  if (
    item.bindingState === 'cooldown_locked' ||
    (item.transferableAfterMs !== undefined && nowMs < item.transferableAfterMs)
  ) {
    return { allowed: false, code: 'COOLDOWN_ACTIVE', message: 'Item transfer cooldown has not expired.' };
  }
  return { allowed: true, code: 'OK', message: 'Item is eligible for transfer.' };
}

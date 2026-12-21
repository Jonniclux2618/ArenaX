"use client";

import { useCallback } from "react";
import { api, type WalletTransactionRecord } from "@/lib/api";
import { useCursorHistory } from "@/hooks/useCursorHistory";

/**
 * Server-backed wallet transaction history (issue #447).
 *
 * Replaces the localStorage-only history as the source of truth for past
 * transactions: pages arrive through the cursor-paginated
 * `GET /api/wallet/transactions` endpoint, so long histories resume exactly
 * where the user left off even when rows are inserted or deleted. The local
 * pending-transaction store remains for in-flight flows only.
 */
export function useWalletTransactionHistory() {
  const fetchPage = useCallback(
    async (cursor: string | undefined) => {
      const page = await api.getWalletTransactionsPage({
        cursor,
        limit: 20,
      });
      return { items: page.data, nextCursor: page.nextCursor };
    },
    [],
  );

  const history = useCursorHistory<WalletTransactionRecord>({
    fetchPage,
    idOf: (record) => record.id,
  });

  return history;
}

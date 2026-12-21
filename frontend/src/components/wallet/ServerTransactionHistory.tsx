"use client";

import { RefreshCw, Receipt, AlertCircle } from "lucide-react";
import { Button } from "@/components/ui/Button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/Card";
import { EmptyState } from "@/components/common/EmptyState";
import { StatusAnnouncer } from "@/components/common/AriaLiveRegion";
import { useWalletTransactionHistory } from "@/hooks/useWalletTransactionHistory";
import { cn } from "@/lib/utils";

/**
 * Server-backed transaction history with resumable cursor paging (#447).
 *
 * Renders the authoritative wallet transaction list, an explicit retry affordance
 * whenever a page fails, and a Load-more control while `nextCursor` says more
 * rows exist. Rows are keyed by server id, so duplicates cannot render even if
 * a boundary row is re-delivered.
 */
export function ServerTransactionHistory() {
  const { items, loading, error, hasMore, loadMore, retry } =
    useWalletTransactionHistory();

  const statusMessage = error
    ? "Failed to load transaction history."
    : loading && items.length === 0
      ? "Loading transaction history."
      : "";

  return (
    <Card>
      <CardHeader className="flex flex-row items-start justify-between gap-3">
        <div>
          <CardTitle>Full Transaction History</CardTitle>
          <CardDescription>
            Complete deposit and withdrawal history from your account, loaded in
            stable pages that resume where you left off.
          </CardDescription>
        </div>
        <Receipt className="h-5 w-5 text-muted-foreground" aria-hidden="true" />
      </CardHeader>
      <CardContent className="space-y-4">
        {items.length === 0 && !loading && !error ? (
          <EmptyState
            icon={Receipt}
            title="No transactions yet"
            description="Deposits and withdrawals will appear here."
          />
        ) : (
          <ul className="divide-y" aria-label="Server transaction history">
            {items.map((record) => (
              <li
                key={record.id}
                className="flex items-center justify-between gap-4 py-3"
              >
                <div className="min-w-0">
                  <p className="truncate text-sm font-medium capitalize">
                    {record.transaction_type.replace("_", " ")}
                  </p>
                  <p className="text-xs text-muted-foreground">
                    {new Date(record.created_at).toLocaleString()} ·{" "}
                    {record.reference}
                  </p>
                </div>
                <div className="text-right shrink-0">
                  <p className="text-sm font-semibold tabular-nums">
                    {record.amount} {record.currency}
                  </p>
                  <p
                    className={cn(
                      "text-xs font-medium",
                      record.status === "completed"
                        ? "text-success"
                        : record.status === "failed"
                          ? "text-destructive"
                          : "text-muted-foreground",
                    )}
                  >
                    {record.status}
                  </p>
                </div>
              </li>
            ))}
          </ul>
        )}

        {error && (
          <div
            role="alert"
            className="flex flex-col gap-3 rounded-lg border border-destructive/40 bg-destructive/5 p-4"
          >
            <div className="flex items-center gap-2 text-sm text-destructive">
              <AlertCircle className="h-4 w-4" aria-hidden="true" />
              <span>
                Failed to load transaction history: {error.message}. Your place in
                the list is preserved.
              </span>
            </div>
            <Button variant="outline" size="sm" onClick={() => void retry()}>
              <RefreshCw className="h-4 w-4 mr-2" aria-hidden="true" />
              Retry loading history
            </Button>
          </div>
        )}

        {hasMore && !error && (
          <Button
            variant="outline"
            size="sm"
            onClick={() => void loadMore()}
            disabled={loading}
            aria-busy={loading}
          >
            <RefreshCw
              className={cn("h-4 w-4 mr-2", loading && "animate-spin")}
              aria-hidden="true"
            />
            {loading ? "Loading…" : "Load more transactions"}
          </Button>
        )}

        <StatusAnnouncer message={statusMessage} />
      </CardContent>
    </Card>
  );
}

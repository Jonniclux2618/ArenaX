"use client";

/**
 * TournamentChangePreviewModal
 *
 * Shows a before/after diff of proposed tournament edits (schedule, rules,
 * and capacity) so organizers can review exactly what participants will see
 * before the change goes live.
 *
 * When registered players exist and participant-visible fields change, the
 * modal requires the organizer to tick an explicit acknowledgement checkbox
 * before the "Apply changes" button becomes active — satisfying the
 * acceptance criterion that edits affecting registered players need explicit
 * confirmation, and that the published version is preserved as a snapshot.
 */

import React, { useId, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ChevronRight,
  Clock,
  Users,
  FileText,
  DollarSign,
  Loader2,
  XCircle,
} from 'lucide-react';
import { Button } from '@/components/ui/Button';
import type { FieldDiff, TournamentChangePreview } from '@/types/tournament';
import type { PreviewState } from '@/hooks/useTournamentChangePreview';

// ── Category metadata ─────────────────────────────────────────────────────────

const CATEGORY_META: Record<
  string,
  { label: string; Icon: React.ComponentType<{ className?: string }> }
> = {
  schedule: { label: 'Schedule', Icon: Clock },
  rules: { label: 'Rules', Icon: FileText },
  capacity: { label: 'Capacity', Icon: Users },
  fees: { label: 'Fees', Icon: DollarSign },
};

function categoryMeta(category: string) {
  return CATEGORY_META[category] ?? { label: category, Icon: ChevronRight };
}

// ── DiffRow ───────────────────────────────────────────────────────────────────

function DiffRow({ diff }: { diff: FieldDiff }) {
  const { label, Icon } = categoryMeta(diff.category);
  const fieldLabel = diff.field
    .replace(/_/g, ' ')
    .replace(/\b\w/g, (c) => c.toUpperCase());

  return (
    <div
      className="grid grid-cols-[1fr_auto_1fr] items-start gap-3 rounded-lg border border-border bg-card p-4"
      data-testid={`diff-row-${diff.field}`}
    >
      {/* Before */}
      <div className="min-w-0">
        <p className="mb-1 text-xs font-medium uppercase tracking-wider text-muted-foreground">
          Before
        </p>
        <p className="break-words text-sm text-foreground line-through decoration-destructive/60">
          {diff.before || <span className="italic text-muted-foreground">empty</span>}
        </p>
      </div>

      {/* Arrow + field label */}
      <div className="flex flex-col items-center gap-1 pt-5">
        <Icon className="h-4 w-4 text-muted-foreground" aria-hidden="true" />
        <ChevronRight className="h-4 w-4 text-muted-foreground" aria-hidden="true" />
        <span className="text-[10px] font-semibold uppercase tracking-widest text-muted-foreground">
          {label}
        </span>
        <span className="text-[10px] text-muted-foreground">{fieldLabel}</span>
      </div>

      {/* After */}
      <div className="min-w-0">
        <p className="mb-1 text-xs font-medium uppercase tracking-wider text-muted-foreground">
          After
        </p>
        <p className="break-words text-sm font-medium text-foreground">
          {diff.after || <span className="italic text-muted-foreground">empty</span>}
        </p>
      </div>
    </div>
  );
}

// ── Main modal ────────────────────────────────────────────────────────────────

export interface TournamentChangePreviewModalProps {
  /** State from useTournamentChangePreview hook. */
  previewState: PreviewState;
  /** Called when the organizer clicks "Apply changes" after any required confirmation. */
  onConfirm: () => void;
  /** Called when the organizer dismisses the modal without applying. */
  onCancel: () => void;
  /** Whether the apply action is in-flight (shows spinner on button). */
  applying?: boolean;
}

export function TournamentChangePreviewModal({
  previewState,
  onConfirm,
  onCancel,
  applying = false,
}: TournamentChangePreviewModalProps) {
  const [confirmed, setConfirmed] = useState(false);
  const checkboxId = useId();

  // ── Loading ───────────────────────────────────────────────────────────────
  if (previewState.status === 'loading') {
    return (
      <ModalShell onCancel={onCancel} title="Previewing changes…">
        <div
          className="flex flex-col items-center justify-center gap-3 py-16 text-muted-foreground"
          aria-live="polite"
          aria-busy="true"
        >
          <Loader2 className="h-8 w-8 animate-spin" aria-hidden="true" />
          <p className="text-sm">Computing diff…</p>
        </div>
      </ModalShell>
    );
  }

  // ── Error ─────────────────────────────────────────────────────────────────
  if (previewState.status === 'error') {
    return (
      <ModalShell onCancel={onCancel} title="Preview unavailable">
        <div
          className="flex flex-col items-center gap-4 rounded-lg border border-destructive/30 bg-destructive/5 p-6 text-center"
          role="alert"
        >
          <XCircle className="h-8 w-8 text-destructive" aria-hidden="true" />
          <p className="text-sm text-destructive">{previewState.message}</p>
          <Button variant="outline" onClick={onCancel}>
            Close
          </Button>
        </div>
      </ModalShell>
    );
  }

  // ── Idle (no preview requested yet) ──────────────────────────────────────
  if (previewState.status === 'idle') {
    return null;
  }

  const preview: TournamentChangePreview = previewState.data;

  const hasChanges = preview.diff.length > 0;
  const canApply = preview.valid && (!preview.requiresConfirmation || confirmed);

  return (
    <ModalShell onCancel={onCancel} title="Preview changes">
      {/* Validation errors */}
      {preview.validationErrors.length > 0 && (
        <div
          className="mb-4 rounded-lg border border-destructive/30 bg-destructive/5 p-4"
          role="alert"
          aria-label="Validation errors"
        >
          <div className="flex items-start gap-2">
            <XCircle className="mt-0.5 h-4 w-4 flex-shrink-0 text-destructive" aria-hidden="true" />
            <div>
              <p className="text-sm font-medium text-destructive">
                This configuration is invalid and cannot be applied.
              </p>
              <ul className="mt-2 list-disc pl-4 text-sm text-destructive/80">
                {preview.validationErrors.map((err, i) => (
                  <li key={i}>{err}</li>
                ))}
              </ul>
            </div>
          </div>
        </div>
      )}

      {/* No changes */}
      {!hasChanges && preview.valid && (
        <div
          className="flex items-center gap-3 rounded-lg border border-border bg-muted/40 p-4"
          aria-label="No changes"
        >
          <CheckCircle2 className="h-5 w-5 flex-shrink-0 text-success" aria-hidden="true" />
          <p className="text-sm text-muted-foreground">
            No fields were changed from the published version.
          </p>
        </div>
      )}

      {/* Diff table */}
      {hasChanges && (
        <section aria-label="Field changes">
          <div className="mb-3 flex items-center justify-between">
            <h3 className="text-sm font-semibold text-foreground">
              {preview.diff.length} field{preview.diff.length !== 1 ? 's' : ''} changed
            </h3>
            {preview.affectedCategories.length > 0 && (
              <div className="flex gap-1.5" aria-label="Affected categories">
                {preview.affectedCategories.map((cat) => {
                  const { label, Icon } = categoryMeta(cat);
                  return (
                    <span
                      key={cat}
                      className="inline-flex items-center gap-1 rounded-full border border-border px-2 py-0.5 text-[10px] font-semibold uppercase tracking-wider text-muted-foreground"
                    >
                      <Icon className="h-3 w-3" aria-hidden="true" />
                      {label}
                    </span>
                  );
                })}
              </div>
            )}
          </div>
          <div className="space-y-3">
            {preview.diff.map((d) => (
              <DiffRow key={d.field} diff={d} />
            ))}
          </div>
        </section>
      )}

      {/* Registered player warning + confirmation gate */}
      {preview.requiresConfirmation && (
        <div
          className="mt-4 rounded-lg border border-amber-300/60 bg-amber-50 p-4 dark:border-amber-700/50 dark:bg-amber-950/30"
          role="region"
          aria-label="Confirmation required"
          data-testid="confirmation-gate"
        >
          <div className="flex items-start gap-3">
            <AlertTriangle
              className="mt-0.5 h-5 w-5 flex-shrink-0 text-amber-600 dark:text-amber-400"
              aria-hidden="true"
            />
            <div className="flex-1 space-y-3">
              <div>
                <p className="text-sm font-semibold text-amber-900 dark:text-amber-200">
                  {preview.registeredPlayerCount} registered player
                  {preview.registeredPlayerCount !== 1 ? 's' : ''} will see these changes
                </p>
                <p className="mt-1 text-xs text-amber-800 dark:text-amber-300">
                  Changing{' '}
                  {preview.affectedCategories.join(', ')}{' '}
                  after players have registered may affect their expectations.
                  The published snapshot is preserved for settlement.
                </p>
              </div>

              <label
                htmlFor={checkboxId}
                className="flex cursor-pointer items-start gap-2"
                data-testid="confirm-label"
              >
                <input
                  id={checkboxId}
                  type="checkbox"
                  className="mt-0.5 h-4 w-4 cursor-pointer rounded border-amber-400 accent-amber-600"
                  checked={confirmed}
                  onChange={(e) => setConfirmed(e.target.checked)}
                  aria-label="I understand these changes affect registered players and want to proceed"
                  data-testid="confirm-checkbox"
                />
                <span className="text-xs text-amber-900 dark:text-amber-200">
                  I understand these changes affect registered players and want to proceed.
                  The published version is preserved as a snapshot for existing participant
                  agreements.
                </span>
              </label>
            </div>
          </div>
        </div>
      )}

      {/* Snapshot hash reference */}
      {preview.publishedSnapshotHash && (
        <p className="mt-3 text-[10px] font-mono text-muted-foreground">
          Published snapshot:{' '}
          <span title="SHA-256 of the published rules snapshot">
            {preview.publishedSnapshotHash.slice(0, 16)}…
          </span>
        </p>
      )}

      {/* Actions */}
      <div className="mt-6 flex justify-end gap-3">
        <Button variant="ghost" onClick={onCancel} disabled={applying}>
          Cancel
        </Button>
        <Button
          variant="primary"
          onClick={onConfirm}
          disabled={!canApply || applying || !hasChanges}
          loading={applying}
          aria-label={
            preview.requiresConfirmation && !confirmed
              ? 'Confirm the acknowledgement above to apply changes'
              : 'Apply changes'
          }
          data-testid="apply-button"
        >
          Apply changes
        </Button>
      </div>
    </ModalShell>
  );
}

// ── Shell ─────────────────────────────────────────────────────────────────────

function ModalShell({
  title,
  onCancel,
  children,
}: {
  title: string;
  onCancel: () => void;
  children: React.ReactNode;
}) {
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-label={title}
    >
      <div className="flex max-h-[90vh] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-border bg-background shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b p-6">
          <h2 className="text-xl font-bold text-foreground">{title}</h2>
          <button
            type="button"
            onClick={onCancel}
            aria-label="Close preview"
            className="rounded-md p-1 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            <XCircle className="h-5 w-5" aria-hidden="true" />
          </button>
        </div>

        {/* Body — scrollable */}
        <div className="flex-1 overflow-y-auto p-6 space-y-4">{children}</div>
      </div>
    </div>
  );
}

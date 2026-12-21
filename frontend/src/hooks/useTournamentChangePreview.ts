/**
 * useTournamentChangePreview
 *
 * Calls POST /api/tournaments/{id}/preview-changes and surfaces the
 * before/after diff, registered player count, and whether explicit
 * confirmation is required before the edit can be applied.
 *
 * The hook is debounced: it waits 400 ms after the last request call before
 * issuing a network request, so it can be driven directly from form `onChange`
 * handlers without flooding the server.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { api } from '@/lib/api';
import type {
  TournamentChangePreview,
  TournamentChangePreviewRequest,
} from '@/types/tournament';

export type PreviewState =
  | { status: 'idle' }
  | { status: 'loading' }
  | { status: 'ok'; data: TournamentChangePreview }
  | { status: 'error'; message: string };

interface UseTournamentChangePreviewOptions {
  /** Debounce delay in ms (default: 400). */
  debounceMs?: number;
}

export function useTournamentChangePreview(
  tournamentId: string | null | undefined,
  options: UseTournamentChangePreviewOptions = {},
) {
  const { debounceMs = 400 } = options;
  const [state, setState] = useState<PreviewState>({ status: 'idle' });
  const abortRef = useRef<AbortController | null>(null);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  /**
   * Request a preview for the given proposed changes.
   * Calling this again before the debounce fires cancels the previous call.
   */
  const requestPreview = useCallback(
    (request: TournamentChangePreviewRequest) => {
      if (!tournamentId) {
        setState({ status: 'idle' });
        return;
      }

      // Cancel any pending debounce and in-flight request.
      if (timerRef.current != null) {
        clearTimeout(timerRef.current);
      }
      if (abortRef.current) {
        abortRef.current.abort();
      }

      setState({ status: 'loading' });

      timerRef.current = setTimeout(async () => {
        const controller = new AbortController();
        abortRef.current = controller;

        try {
          const data = await api.previewTournamentChanges(tournamentId, request);
          if (!controller.signal.aborted) {
            setState({ status: 'ok', data });
          }
        } catch (err) {
          if (!controller.signal.aborted) {
            setState({
              status: 'error',
              message:
                err instanceof Error
                  ? err.message
                  : 'Failed to load change preview.',
            });
          }
        }
      }, debounceMs);
    },
    [tournamentId, debounceMs],
  );

  /** Reset to idle state (e.g. when the edit form is closed). */
  const reset = useCallback(() => {
    if (timerRef.current != null) {
      clearTimeout(timerRef.current);
    }
    if (abortRef.current) {
      abortRef.current.abort();
      abortRef.current = null;
    }
    setState({ status: 'idle' });
  }, []);

  // Clean up on unmount.
  useEffect(() => {
    return () => {
      if (timerRef.current != null) clearTimeout(timerRef.current);
      if (abortRef.current) abortRef.current.abort();
    };
  }, []);

  return { state, requestPreview, reset };
}

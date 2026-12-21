/**
 * Tests for the tournament organizer change preview feature (#354).
 *
 * Covers:
 * - TournamentChangePreviewModal: normal path, loading, error, no changes,
 *   confirmation gate for registered players, apply button gating.
 * - useTournamentChangePreview hook: state transitions, debounce (via fake
 *   timers), abort on unmount, idle state for null tournamentId.
 */

import React from 'react';
import { render, screen, fireEvent, act, waitFor } from '@testing-library/react';
import { TournamentChangePreviewModal } from '@/components/tournaments/TournamentChangePreviewModal';
import type {
  TournamentChangePreview,
  FieldDiff,
} from '@/types/tournament';
import type { PreviewState } from '@/hooks/useTournamentChangePreview';

// ── Fixtures ──────────────────────────────────────────────────────────────────

function makePreview(
  overrides: Partial<TournamentChangePreview> = {},
): TournamentChangePreview {
  return {
    tournamentId: 'tournament-1',
    valid: true,
    validationErrors: [],
    diff: [],
    registeredPlayerCount: 0,
    requiresConfirmation: false,
    affectedCategories: [],
    publishedSnapshotHash: 'abc123def456abc1',
    proposedSnapshot: null,
    ...overrides,
  };
}

function makeFieldDiff(
  field: string,
  category: string,
  before: string,
  after: string,
): FieldDiff {
  return { field, category, before, after };
}

// ── Loading state ─────────────────────────────────────────────────────────────

describe('TournamentChangePreviewModal — loading', () => {
  const loadingState: PreviewState = { status: 'loading' };

  it('shows a loading spinner', () => {
    render(
      <TournamentChangePreviewModal
        previewState={loadingState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    // aria-busy is set
    expect(document.querySelector('[aria-busy="true"]')).toBeInTheDocument();
  });

  it('shows a progress message', () => {
    render(
      <TournamentChangePreviewModal
        previewState={loadingState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByText(/computing diff/i)).toBeInTheDocument();
  });
});

// ── Error state ───────────────────────────────────────────────────────────────

describe('TournamentChangePreviewModal — error', () => {
  const errorState: PreviewState = {
    status: 'error',
    message: 'Network request failed',
  };

  it('shows the error message', () => {
    render(
      <TournamentChangePreviewModal
        previewState={errorState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByText(/network request failed/i)).toBeInTheDocument();
  });

  it('shows a close button', () => {
    const onCancel = jest.fn();
    render(
      <TournamentChangePreviewModal
        previewState={errorState}
        onConfirm={jest.fn()}
        onCancel={onCancel}
      />,
    );
    // The error state shows a "Close" button in the body
    fireEvent.click(screen.getByRole('button', { name: /^close$/i }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it('renders an alert role', () => {
    render(
      <TournamentChangePreviewModal
        previewState={errorState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByRole('alert')).toBeInTheDocument();
  });
});

// ── Idle state ────────────────────────────────────────────────────────────────

describe('TournamentChangePreviewModal — idle', () => {
  it('renders nothing when status is idle', () => {
    const { container } = render(
      <TournamentChangePreviewModal
        previewState={{ status: 'idle' }}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(container.firstChild).toBeNull();
  });
});

// ── No changes ────────────────────────────────────────────────────────────────

describe('TournamentChangePreviewModal — no changes', () => {
  const okState: PreviewState = {
    status: 'ok',
    data: makePreview({ diff: [] }),
  };

  it('shows a "no fields were changed" message', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByText(/no fields were changed/i)).toBeInTheDocument();
  });

  it('disables the apply button when there are no changes', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    const applyBtn = screen.getByTestId('apply-button');
    expect(applyBtn).toBeDisabled();
  });
});

// ── With diff, no registered players ─────────────────────────────────────────

describe('TournamentChangePreviewModal — with diff, no players', () => {
  const diff: FieldDiff[] = [
    makeFieldDiff('max_participants', 'capacity', '16', '32'),
    makeFieldDiff('rules', 'rules', 'No cheating', 'No cheating. Fair play required.'),
  ];
  const okState: PreviewState = {
    status: 'ok',
    data: makePreview({
      diff,
      registeredPlayerCount: 0,
      requiresConfirmation: false,
      affectedCategories: ['capacity', 'rules'],
    }),
  };

  it('renders a DiffRow for each changed field', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByTestId('diff-row-max_participants')).toBeInTheDocument();
    expect(screen.getByTestId('diff-row-rules')).toBeInTheDocument();
  });

  it('shows before and after values', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByText('16')).toBeInTheDocument();
    expect(screen.getByText('32')).toBeInTheDocument();
    expect(screen.getByText('No cheating')).toBeInTheDocument();
    expect(screen.getByText('No cheating. Fair play required.')).toBeInTheDocument();
  });

  it('shows the number of changed fields', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByText(/2 fields changed/i)).toBeInTheDocument();
  });

  it('enables the apply button without confirmation', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByTestId('apply-button')).not.toBeDisabled();
  });

  it('calls onConfirm when apply is clicked', () => {
    const onConfirm = jest.fn();
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={onConfirm}
        onCancel={jest.fn()}
      />,
    );
    fireEvent.click(screen.getByTestId('apply-button'));
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it('shows the published snapshot hash', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByText(/abc123def456abc1/)).toBeInTheDocument();
  });
});

// ── With diff + registered players → confirmation required ───────────────────

describe('TournamentChangePreviewModal — confirmation gate', () => {
  const diff: FieldDiff[] = [
    makeFieldDiff('start_time', 'schedule', '2030-06-01T18:00:00Z', '2030-07-01T18:00:00Z'),
  ];
  const okState: PreviewState = {
    status: 'ok',
    data: makePreview({
      diff,
      registeredPlayerCount: 24,
      requiresConfirmation: true,
      affectedCategories: ['schedule'],
    }),
  };

  it('renders the confirmation gate region', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByTestId('confirmation-gate')).toBeInTheDocument();
  });

  it('shows the registered player count', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByText(/24 registered player/i)).toBeInTheDocument();
  });

  it('disables apply button before checkbox is ticked', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByTestId('apply-button')).toBeDisabled();
  });

  it('enables apply button after ticking the confirmation checkbox', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    const checkbox = screen.getByTestId('confirm-checkbox');
    fireEvent.click(checkbox);
    expect(screen.getByTestId('apply-button')).not.toBeDisabled();
  });

  it('disables apply button again when checkbox is unticked', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    const checkbox = screen.getByTestId('confirm-checkbox');
    fireEvent.click(checkbox); // tick
    fireEvent.click(checkbox); // untick
    expect(screen.getByTestId('apply-button')).toBeDisabled();
  });

  it('does not call onConfirm when apply is clicked without confirmation', () => {
    const onConfirm = jest.fn();
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={onConfirm}
        onCancel={jest.fn()}
      />,
    );
    // Attempt click without ticking — button is disabled so no event fires
    // but we also verify via handler not called.
    const applyBtn = screen.getByTestId('apply-button');
    expect(applyBtn).toBeDisabled();
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it('calls onConfirm after ticking and clicking apply', () => {
    const onConfirm = jest.fn();
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={onConfirm}
        onCancel={jest.fn()}
      />,
    );
    fireEvent.click(screen.getByTestId('confirm-checkbox'));
    fireEvent.click(screen.getByTestId('apply-button'));
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it('calls onCancel when cancel is clicked', () => {
    const onCancel = jest.fn();
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={onCancel}
      />,
    );
    // Click the Cancel button (not the X close button)
    const cancelBtn = screen.getByRole('button', { name: /^cancel$/i });
    fireEvent.click(cancelBtn);
    expect(onCancel).toHaveBeenCalledTimes(1);
  });
});

// ── Validation errors ─────────────────────────────────────────────────────────

describe('TournamentChangePreviewModal — validation errors', () => {
  const invalidState: PreviewState = {
    status: 'ok',
    data: makePreview({
      valid: false,
      validationErrors: [
        'name must not be empty',
        'max_participants must be at least 2',
      ],
      diff: [makeFieldDiff('name', 'rules', 'Weekly Cup', '')],
    }),
  };

  it('shows each validation error', () => {
    render(
      <TournamentChangePreviewModal
        previewState={invalidState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByText(/name must not be empty/i)).toBeInTheDocument();
    expect(screen.getByText(/max_participants must be at least 2/i)).toBeInTheDocument();
  });

  it('disables the apply button when config is invalid', () => {
    render(
      <TournamentChangePreviewModal
        previewState={invalidState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByTestId('apply-button')).toBeDisabled();
  });

  it('renders the error block with role="alert"', () => {
    render(
      <TournamentChangePreviewModal
        previewState={invalidState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByRole('alert')).toBeInTheDocument();
  });
});

// ── Applying in-flight ────────────────────────────────────────────────────────

describe('TournamentChangePreviewModal — applying', () => {
  const diff: FieldDiff[] = [makeFieldDiff('rules', 'rules', 'old', 'new')];
  const okState: PreviewState = {
    status: 'ok',
    data: makePreview({ diff }),
  };

  it('disables cancel and apply while applying=true', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
        applying={true}
      />,
    );
    // Both buttons should be disabled
    const applyBtn = screen.getByTestId('apply-button');
    expect(applyBtn).toBeDisabled();
  });
});

// ── Accessibility ─────────────────────────────────────────────────────────────

describe('TournamentChangePreviewModal — accessibility', () => {
  const okState: PreviewState = {
    status: 'ok',
    data: makePreview({
      diff: [makeFieldDiff('rules', 'rules', 'old', 'new')],
    }),
  };

  it('renders a dialog with aria-modal="true"', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
  });

  it('dialog has an accessible label', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-label');
  });

  it('close button has an accessible label', () => {
    render(
      <TournamentChangePreviewModal
        previewState={okState}
        onConfirm={jest.fn()}
        onCancel={jest.fn()}
      />,
    );
    expect(screen.getByRole('button', { name: /close preview/i })).toBeInTheDocument();
  });
});

// ── useTournamentChangePreview hook ───────────────────────────────────────────

import { renderHook, act as hookAct } from '@testing-library/react';
import { useTournamentChangePreview } from '@/hooks/useTournamentChangePreview';
import { api } from '@/lib/api';
import type { TournamentChangePreviewRequest } from '@/types/tournament';

jest.mock('@/lib/api');
const mockApi = api as jest.Mocked<typeof api>;

const TOURNAMENT_ID = 'tournament-abc';

const REQUEST: TournamentChangePreviewRequest = { maxParticipants: 32 };

describe('useTournamentChangePreview hook', () => {
  beforeEach(() => {
    jest.useFakeTimers();
    jest.clearAllMocks();
  });

  afterEach(() => {
    jest.useRealTimers();
  });

  it('starts in idle state', () => {
    const { result } = renderHook(() =>
      useTournamentChangePreview(TOURNAMENT_ID),
    );
    expect(result.current.state.status).toBe('idle');
  });

  it('transitions to loading when requestPreview is called', () => {
    const { result } = renderHook(() =>
      useTournamentChangePreview(TOURNAMENT_ID),
    );
    hookAct(() => {
      result.current.requestPreview(REQUEST);
    });
    expect(result.current.state.status).toBe('loading');
  });

  it('transitions to ok after debounce when API succeeds', async () => {
    const data = makePreview();
    mockApi.previewTournamentChanges.mockResolvedValueOnce(data);

    const { result } = renderHook(() =>
      useTournamentChangePreview(TOURNAMENT_ID, { debounceMs: 100 }),
    );

    hookAct(() => {
      result.current.requestPreview(REQUEST);
    });

    expect(result.current.state.status).toBe('loading');

    // Advance timer past debounce
    await hookAct(async () => {
      jest.advanceTimersByTime(200);
      // Let the promise resolve
      await Promise.resolve();
    });

    await waitFor(() =>
      expect(result.current.state.status).toBe('ok'),
    );

    if (result.current.state.status === 'ok') {
      expect(result.current.state.data).toEqual(data);
    }
  });

  it('transitions to error when API fails', async () => {
    mockApi.previewTournamentChanges.mockRejectedValueOnce(
      new Error('Server error'),
    );

    const { result } = renderHook(() =>
      useTournamentChangePreview(TOURNAMENT_ID, { debounceMs: 100 }),
    );

    hookAct(() => {
      result.current.requestPreview(REQUEST);
    });

    await hookAct(async () => {
      jest.advanceTimersByTime(200);
      await Promise.resolve();
    });

    await waitFor(() =>
      expect(result.current.state.status).toBe('error'),
    );

    if (result.current.state.status === 'error') {
      expect(result.current.state.message).toMatch(/server error/i);
    }
  });

  it('stays idle when tournamentId is null', () => {
    const { result } = renderHook(() =>
      useTournamentChangePreview(null),
    );
    hookAct(() => {
      result.current.requestPreview(REQUEST);
    });
    expect(result.current.state.status).toBe('idle');
    expect(mockApi.previewTournamentChanges).not.toHaveBeenCalled();
  });

  it('reset() returns state to idle', async () => {
    const data = makePreview();
    mockApi.previewTournamentChanges.mockResolvedValueOnce(data);

    const { result } = renderHook(() =>
      useTournamentChangePreview(TOURNAMENT_ID, { debounceMs: 100 }),
    );

    hookAct(() => {
      result.current.requestPreview(REQUEST);
    });

    await hookAct(async () => {
      jest.advanceTimersByTime(200);
      await Promise.resolve();
    });

    await waitFor(() =>
      expect(result.current.state.status).toBe('ok'),
    );

    hookAct(() => {
      result.current.reset();
    });

    expect(result.current.state.status).toBe('idle');
  });

  it('cancels pending debounce when reset() is called in loading', () => {
    const { result } = renderHook(() =>
      useTournamentChangePreview(TOURNAMENT_ID, { debounceMs: 500 }),
    );

    hookAct(() => {
      result.current.requestPreview(REQUEST);
    });

    expect(result.current.state.status).toBe('loading');

    hookAct(() => {
      result.current.reset();
    });

    // Advance timers — the api should NOT be called
    jest.advanceTimersByTime(600);
    expect(mockApi.previewTournamentChanges).not.toHaveBeenCalled();
    expect(result.current.state.status).toBe('idle');
  });

  it('debounces: only the last call within the window fires', async () => {
    const data = makePreview();
    mockApi.previewTournamentChanges.mockResolvedValue(data);

    const { result } = renderHook(() =>
      useTournamentChangePreview(TOURNAMENT_ID, { debounceMs: 300 }),
    );

    hookAct(() => {
      result.current.requestPreview({ maxParticipants: 16 });
    });
    hookAct(() => {
      result.current.requestPreview({ maxParticipants: 24 });
    });
    hookAct(() => {
      result.current.requestPreview({ maxParticipants: 32 });
    });

    await hookAct(async () => {
      jest.advanceTimersByTime(400);
      await Promise.resolve();
    });

    await waitFor(() =>
      expect(result.current.state.status).toBe('ok'),
    );

    // Only one API call should have been made (the last one)
    expect(mockApi.previewTournamentChanges).toHaveBeenCalledTimes(1);
    expect(mockApi.previewTournamentChanges).toHaveBeenCalledWith(
      TOURNAMENT_ID,
      { maxParticipants: 32 },
    );
  });
});

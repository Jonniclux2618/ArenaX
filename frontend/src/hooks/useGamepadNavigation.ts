/**
 * useGamepadNavigation — stub (issue #444).
 *
 * Modal.tsx imports this hook for gamepad cancel/back handling. The full
 * implementation lives in the input module; this stub exposes the same
 * interface and is a no-op when no gamepad is connected. It keeps Modal
 * mountable in test environments where the Gamepad API is unavailable.
 */
export interface UseGamepadNavigationOptions {
  onCancel?: () => void;
  onConfirm?: () => void;
  enabled?: boolean;
}

export function useGamepadNavigation(_options?: UseGamepadNavigationOptions): void {
  // Gamepad navigation is a progressive enhancement; this no-op lets the
  // component tree mount safely when the Gamepad API is absent (server,
  // unit-test environment) or when no gamepad is connected.
}

// Notification types for Global Notification Center

export type NotificationType =
  | "info"
  | "success"
  | "warning"
  | "error"
  | "match"
  | "announcement";

export type NotificationPreferences = Record<NotificationType, boolean>;

/**
 * Delivery state of a club announcement for the current user.
 *
 * - `pending`: delivered to the user's notification feed, not yet viewed.
 * - `delivered`: surfaced to the user (e.g. shown in the notification center).
 * - `acknowledged`: the user explicitly confirmed they read the announcement.
 * - `expired`: the announcement passed its expiry and can no longer be acknowledged.
 */
export type AnnouncementDeliveryStatus =
  | "pending"
  | "delivered"
  | "acknowledged"
  | "expired";

/**
 * Acknowledgement / read-receipt preferences for club announcements.
 *
 * Read receipts are opt-in: `acknowledgementsEnabled` defaults to `false` so
 * that read receipts are never turned on implicitly. `showAcknowledgementStatus`
 * controls whether the user sees who has acknowledged an announcement they
 * authored or manage; it is likewise opt-in.
 */
export interface AnnouncementPreferences {
  /** Whether the user is asked to acknowledge club announcements. Default: false. */
  acknowledgementsEnabled: boolean;
  /** Whether the user sees acknowledgement status for announcements they manage. Default: false. */
  showAcknowledgementStatus: boolean;
}

export const DEFAULT_ANNOUNCEMENT_PREFERENCES: AnnouncementPreferences = {
  acknowledgementsEnabled: false,
  showAcknowledgementStatus: false,
};

/**
 * Accessible, explicit notification preference fields.
 *
 * Each field carries a human-readable label and description so settings
 * screens can render accessible controls (label association, aria-describedby)
 * without hard-coding copy per screen.
 */
export interface NotificationPreferenceField {
  /** Stable identifier used as the form control id / name. */
  id: string;
  /** Notification type or preference key this field controls. */
  key: NotificationType | keyof AnnouncementPreferences;
  /** Short, user-facing label for the control. */
  label: string;
  /** Longer description announced as help text for the control. */
  description: string;
  /** Whether the control is enabled by default. */
  defaultValue: boolean;
  /** Whether the control is opt-in (must be explicitly enabled by the user). */
  optIn: boolean;
}

/**
 * Expiry-aware display metadata for a club announcement notification.
 *
 * All timestamps are ISO 8601 strings. `expiresAt` is optional: announcements
 * without an expiry remain visible until dismissed or superseded.
 */
export interface AnnouncementDisplayMetadata {
  /** Identifier of the club announcement this notification refers to. */
  announcementId: string;
  /** Club the announcement belongs to. */
  clubId: string;
  /** ISO 8601 timestamp when the announcement was published. */
  publishedAt: string;
  /** ISO 8601 timestamp when the announcement expires, if any. */
  expiresAt?: string;
  /** Whether the announcement requires an explicit acknowledgement. */
  requiresAcknowledgement: boolean;
  /** Current delivery/acknowledgement status for the current user. */
  deliveryStatus: AnnouncementDeliveryStatus;
  /** ISO 8601 timestamp when the current user acknowledged, if applicable. */
  acknowledgedAt?: string;
  /** Whether the current user is allowed to acknowledge (not expired, not already acknowledged). */
  canAcknowledge: boolean;
  /** Whether the announcement is currently expired relative to the given reference time. */
  isExpired: boolean;
  /** Optional severity/priority for visual treatment. */
  priority?: "normal" | "important" | "urgent";
}

/**
 * Computes whether an announcement is expired at `now`.
 *
 * An announcement with no `expiresAt` never expires. An announcement whose
 * `expiresAt` is at or before `now` is considered expired.
 */
export function isAnnouncementExpired(
  expiresAt: string | undefined,
  now: Date = new Date(),
): boolean {
  if (!expiresAt) return false;
  const expiry = new Date(expiresAt).getTime();
  if (Number.isNaN(expiry)) return false;
  return expiry <= now.getTime();
}

/**
 * Derives expiry-aware display metadata for an announcement notification.
 *
 * `canAcknowledge` is only true when the announcement requires an
 * acknowledgement, the user has not already acknowledged it, and it has not
 * expired. This keeps acknowledgement affordances consistent across screens.
 */
export function buildAnnouncementDisplayMetadata(input: {
  announcementId: string;
  clubId: string;
  publishedAt: string;
  expiresAt?: string;
  requiresAcknowledgement: boolean;
  deliveryStatus: AnnouncementDeliveryStatus;
  acknowledgedAt?: string;
  priority?: "normal" | "important" | "urgent";
  now?: Date;
}): AnnouncementDisplayMetadata {
  const now = input.now ?? new Date();
  const expired = isAnnouncementExpired(input.expiresAt, now);
  const alreadyAcknowledged =
    input.deliveryStatus === "acknowledged" || Boolean(input.acknowledgedAt);
  const deliveryStatus: AnnouncementDeliveryStatus = expired
    ? "expired"
    : input.deliveryStatus;
  return {
    announcementId: input.announcementId,
    clubId: input.clubId,
    publishedAt: input.publishedAt,
    expiresAt: input.expiresAt,
    requiresAcknowledgement: input.requiresAcknowledgement,
    deliveryStatus,
    acknowledgedAt: input.acknowledgedAt,
    canAcknowledge:
      input.requiresAcknowledgement && !alreadyAcknowledged && !expired,
    isExpired: expired,
    priority: input.priority,
  };
}

export type ToastPosition =
  | "top-left"
  | "top-center"
  | "top-right"
  | "bottom-left"
  | "bottom-center"
  | "bottom-right";

export interface ToastAction {
  label: string;
  onClick: () => void;
}

/**
 * A locale-aware plural message descriptor.
 *
 * `key` identifies the message in the catalog. `count` drives the plural
 * category selection via `Intl.PluralRules` for the active locale. `params`
 * supplies any additional ICU-style interpolation values (e.g. names).
 */
export interface PluralMessageDescriptor {
  key: string;
  count: number;
  params?: Record<string, string | number>;
}

/**
 * A locale-aware formatted value descriptor. The `kind` selects the
 * appropriate `Intl` formatter (number, currency, percent, duration, date,
 * time, or relative time) so screens never hand-roll formatting.
 */
export type FormattedValueKind =
  | "number"
  | "currency"
  | "percent"
  | "duration"
  | "date"
  | "time"
  | "datetime"
  | "relative";

export interface FormattedValueDescriptor {
  kind: FormattedValueKind;
  value: number | string | Date;
  /** ISO 4217 currency code, required when `kind` is "currency". */
  currency?: string;
  /** BCP 47 locale override; defaults to the active locale. */
  locale?: string;
  /** Intl.NumberFormat / Intl.DateTimeFormat option overrides. */
  options?: Intl.NumberFormatOptions | Intl.DateTimeFormatOptions;
}

/**
 * A notification message that may be a plain translated string, a plural
 * descriptor, or a formatted value descriptor.
 */
export type LocalizedMessage =
  | string
  | PluralMessageDescriptor
  | FormattedValueDescriptor;

export interface PersistentNotification {
  id: string;
  type: NotificationType;
  title: string;
  message: string;
  /** Optional plural-aware message; when present, screens prefer it over `message`. */
  messageDescriptor?: PluralMessageDescriptor;
  link?: string;
  linkLabel?: string;
  read: boolean;
  createdAt: string;
  /** Pre-formatted, locale-aware timestamp for display (e.g. via Intl.DateTimeFormat). */
  formattedCreatedAt?: string;
  /** Pre-formatted, locale-aware relative time (e.g. "3 minutes ago"). */
  relativeCreatedAt?: string;
  /** Expiry-aware display metadata for club announcement notifications. */
  announcement?: AnnouncementDisplayMetadata;
  metadata?: Record<string, unknown>;
}

export interface ToastNotification {
  id: string;
  type: NotificationType;
  title: string;
  message?: string;
  /** Optional plural-aware message; when present, screens prefer it over `message`. */
  messageDescriptor?: PluralMessageDescriptor;
  duration?: number;
  createdAt: number;
  /** Pre-formatted, locale-aware timestamp for display. */
  formattedCreatedAt?: string;
  /** Pre-formatted, locale-aware relative time (e.g. "3 minutes ago"). */
  relativeCreatedAt?: string;
  position?: ToastPosition;
  action?: ToastAction;
  showProgress?: boolean;
  /** Expiry-aware display metadata for club announcement toasts. */
  announcement?: AnnouncementDisplayMetadata;
}
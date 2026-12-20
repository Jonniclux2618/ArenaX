// Settings-related types for ArenaX settings system

// Account settings
export interface AccountSettings {
  email: string;
  username: string;
  currentPassword: string;
  newPassword: string;
  confirmNewPassword: string;
  twoFactorEnabled: boolean;
}

// Game preferences
export type GameQuality = "low" | "medium" | "high" | "ultra";
export type FrameRate = 30 | 60 | 120 | 144 | 240;
export type Resolution = "720p" | "1080p" | "1440p" | "2160p" | "native";

export interface GamePreferences {
  quality: GameQuality;
  frameRate: FrameRate;
  resolution: Resolution;
  fullscreen: boolean;
  vsync: boolean;
  fov: number;
  sensitivity: number;
  masterVolume: number;
  musicVolume: number;
  sfxVolume: number;
  voiceVolume: number;
  controls: KeyBinding[];
}

// Key binding presets & options
export type KeyBindingPresetProfile = "qwerty" | "dvorak" | "moba_gaming";

export interface KeyBinding {
  action: string;
  primaryKey: string;
  secondaryKey?: string;
  modifier?: "Ctrl" | "Shift" | "Alt" | "None";
}

// Notification settings
export type NotificationChannel = "email" | "push" | "sms" | "in-app";

// Club announcement delivery channels. Kept separate from the general
// `channels` list so members can opt into announcement delivery per channel
// without changing their other notification routing.
export type ClubAnnouncementChannel = "in-app" | "email" | "push";

export interface ClubAnnouncementNotificationPreference {
  /** Whether the member wants to be notified about new club announcements. */
  enabled: boolean;
  /** Channels used for club announcement delivery. */
  channels: ClubAnnouncementChannel[];
  /** Whether urgent/high-priority announcements bypass quiet hours. */
  urgentBypassQuietHours: boolean;
}

export interface NotificationPreference {
  matchStarted: boolean;
  matchEnded: boolean;
  friendOnline: boolean;
  friendRequest: boolean;
  partyInvite: boolean;
  tournamentReminder: boolean;
  tournamentUpdate: boolean;
  prizeWinnings: boolean;
  systemAnnouncement: boolean;
  marketing: boolean;
  channels: NotificationChannel[];
  quietHours: {
    enabled: boolean;
    start: string;
    end: string;
  };
  /**
   * Opt-in flag for club announcement acknowledgements (read receipts).
   * Defaults to `false`: acknowledgements are never requested or recorded
   * unless the member explicitly opts in.
   */
  announcementAcknowledgementsEnabled: boolean;
  /** Per-channel preferences for club announcements. */
  clubAnnouncements: ClubAnnouncementNotificationPreference;
  /**
   * Accessibility-oriented notification preferences for announcements.
   * When enabled, announcement notifications are announced via the
   * screen reader and rendered with extended display duration.
   */
  announcementScreenReaderAnnouncements: boolean;
  announcementExtendedDisplayDuration: boolean;
}

export const DEFAULT_CLUB_ANNOUNCEMENT_NOTIFICATION_PREFERENCE: ClubAnnouncementNotificationPreference =
  {
    enabled: true,
    channels: ["in-app"],
    urgentBypassQuietHours: false,
  };

export const DEFAULT_NOTIFICATION_PREFERENCE: NotificationPreference = {
  matchStarted: true,
  matchEnded: true,
  friendOnline: true,
  friendRequest: true,
  partyInvite: true,
  tournamentReminder: true,
  tournamentUpdate: true,
  prizeWinnings: true,
  systemAnnouncement: true,
  marketing: false,
  channels: ["in-app", "email"],
  quietHours: {
    enabled: false,
    start: "22:00",
    end: "07:00",
  },
  announcementAcknowledgementsEnabled: false,
  clubAnnouncements: DEFAULT_CLUB_ANNOUNCEMENT_NOTIFICATION_PREFERENCE,
  announcementScreenReaderAnnouncements: false,
  announcementExtendedDisplayDuration: false,
};

// Privacy settings
export type DataVisibility = "public" | "friends" | "private";

export interface PrivacySettings {
  profileVisibility: DataVisibility;
  showOnlineStatus: boolean;
  showGameActivity: boolean;
  showMatchHistory: boolean;
  showEloRating: boolean;
  allowFriendRequests: boolean;
  allowPartyInvites: boolean;
  allowDirectMessages: boolean;
  dataCollection: boolean;
  analyticsTracking: boolean;
  personalizedAds: boolean;
  blockedUsers: string[];
}

// Accessibility options
export interface AccessibilityOptions {
  highContrastMode: boolean;
  colorblindMode: "none" | "deuteranopia" | "protanopia" | "tritanopia";
  textScale: number;
  uiScale: number;
  screenReaderSupport: boolean;
  reducedMotion: boolean;
  subtitlesEnabled: boolean;
  subtitleSize: "small" | "medium" | "large";
  customKeybindings: boolean;
  stickyKeys: boolean;
}

// Theme settings
export type ThemeMode = "light" | "dark" | "system";
export type AccentColor = "blue" | "purple" | "green" | "orange" | "red" | "pink";

export interface ThemeSettings {
  mode: ThemeMode;
  accentColor: AccentColor;
  compactMode: boolean;
  animationsEnabled: boolean;
}

// Combined settings type
export interface UserSettings {
  account: AccountSettings;
  game: GamePreferences;
  notifications: NotificationPreference;
  privacy: PrivacySettings;
  accessibility: AccessibilityOptions;
  theme: ThemeSettings;
}

// Settings validation errors
export interface ValidationError {
  field: string;
  message: string;
}

// Settings import/export
export interface SettingsExport {
  version: string;
  exportedAt: string;
  settings: Partial<UserSettings>;
}

/**
 * Normalizes a possibly-partial notification preference object (e.g. from an
 * older export or a server response predating club announcements) into a
 * complete `NotificationPreference`, preserving existing values and filling
 * missing announcement fields with backward-compatible defaults.
 */
export function normalizeNotificationPreference(
  input?: Partial<NotificationPreference> | null,
): NotificationPreference {
  const defaults = DEFAULT_NOTIFICATION_PREFERENCE;
  const clubAnnouncements = input?.clubAnnouncements;
  return {
    ...defaults,
    ...input,
    quietHours: {
      ...defaults.quietHours,
      ...(input?.quietHours ?? {}),
    },
    channels: input?.channels ?? defaults.channels,
    announcementAcknowledgementsEnabled:
      input?.announcementAcknowledgementsEnabled ??
      defaults.announcementAcknowledgementsEnabled,
    clubAnnouncements: {
      ...DEFAULT_CLUB_ANNOUNCEMENT_NOTIFICATION_PREFERENCE,
      ...(clubAnnouncements ?? {}),
      channels:
        clubAnnouncements?.channels ??
        DEFAULT_CLUB_ANNOUNCEMENT_NOTIFICATION_PREFERENCE.channels,
    },
    announcementScreenReaderAnnouncements:
      input?.announcementScreenReaderAnnouncements ??
      defaults.announcementScreenReaderAnnouncements,
    announcementExtendedDisplayDuration:
      input?.announcementExtendedDisplayDuration ??
      defaults.announcementExtendedDisplayDuration,
  };
}
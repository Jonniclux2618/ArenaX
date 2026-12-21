"use client";

import { useCallback, useEffect, useState } from "react";
import { Bell, Mail, Smartphone, Monitor, ShieldCheck, RefreshCw, AlertCircle } from "lucide-react";
import { Button } from "@/components/ui/Button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/Card";
import {
  AlertAnnouncer,
  StatusAnnouncer,
} from "@/components/common/AriaLiveRegion";
import {
  api,
  type NotificationChannelName,
  type NotificationPreferencesPayload,
} from "@/lib/api";
import { cn } from "@/lib/utils";

/**
 * Unified notification preference center (issue #445).
 *
 * Renders the backend's channel toggles (in-app, push, email) and email
 * product-category opt-outs from `GET /api/notifications/preferences`, issues
 * exactly one PUT per user action, explains why account-security notices are
 * always delivered, and offers an explicit retry when a save fails. Every
 * state change is announced through live regions.
 */

const CHANNEL_META: Record<
  NotificationChannelName,
  { label: string; description: string; icon: React.ReactNode }
> = {
  in_app: {
    label: "In-app",
    description: "Notifications inside ArenaX, including the unread badge.",
    icon: <Monitor className="h-4 w-4" aria-hidden="true" />,
  },
  push: {
    label: "Push",
    description: "Device notifications for the channels you have registered.",
    icon: <Smartphone className="h-4 w-4" aria-hidden="true" />,
  },
  email: {
    label: "Email",
    description: "Optional product email; per-category opt-outs apply below.",
    icon: <Mail className="h-4 w-4" aria-hidden="true" />,
  },
};

function PreferenceToggle({
  checked,
  onChange,
  disabled,
  label,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled?: boolean;
  label: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cn(
        "relative inline-flex h-6 w-11 items-center rounded-full border transition-colors",
        checked ? "bg-primary border-primary/60" : "bg-muted border-border",
        disabled && "opacity-60 cursor-not-allowed",
      )}
    >
      <span
        className={cn(
          "inline-block h-5 w-5 transform rounded-full bg-background shadow-sm transition-transform",
          checked ? "translate-x-5" : "translate-x-0.5",
        )}
      />
    </button>
  );
}

export function NotificationPreferenceCenter() {
  const [payload, setPayload] = useState<NotificationPreferencesPayload | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [savingKey, setSavingKey] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [statusMessage, setStatusMessage] = useState("");
  const [errorMessage, setErrorMessage] = useState("");
  const [lastAction, setLastAction] = useState<null | (() => void)>(null);

  const announce = useCallback((message: string) => {
    setStatusMessage("");
    setStatusMessage(message);
  }, []);

  const announceError = useCallback((message: string) => {
    setErrorMessage("");
    setErrorMessage(message);
  }, []);

  const load = useCallback(async () => {
    setLoadError(null);
    try {
      const preferences = await api.getNotificationPreferences();
      setPayload(preferences);
      announce("Notification preferences loaded.");
    } catch (err) {
      setLoadError(
        err instanceof Error ? err.message : "Failed to load preferences.",
      );
      announceError("Failed to load notification preferences. Choose Retry to try again.");
    }
  }, [announce, announceError]);

  useEffect(() => {
    void load();
  }, [load]);

  const applyUpdate = useCallback(
    async (
      key: string,
      update: () => Promise<NotificationPreferencesPayload>,
      successMessage: string,
    ) => {
      setSavingKey(key);
      setSaveError(null);
      setLastAction(() => () => void applyUpdate(key, update, successMessage));
      try {
        const preferences = await update();
        setPayload(preferences);
        setSaveError(null);
        setErrorMessage("");
        announce(successMessage);
      } catch (err) {
        const message =
          err instanceof Error ? err.message : "Failed to save preference.";
        setSaveError(message);
        announceError(`Failed to save preference: ${message} Choose Retry to try again.`);
      } finally {
        setSavingKey(null);
      }
    },
    [announce, announceError],
  );

  const toggleChannel = (channel: NotificationChannelName, enabled: boolean) => {
    void applyUpdate(
      `channel:${channel}`,
      () => api.updateNotificationChannelPreference(channel, enabled),
      `Preference saved: ${CHANNEL_META[channel].label} notifications ${enabled ? "enabled" : "disabled"}.`,
    );
  };

  const toggleCategory = (category: string, subscribed: boolean) => {
    void applyUpdate(
      `category:${category}`,
      () => api.updateNotificationCategoryPreference(category, subscribed),
      `Preference saved: ${category.replace(/_/g, " ")} email ${subscribed ? "enabled" : "disabled"}.`,
    );
  };

  return (
    <Card>
      <CardHeader>
        <div className="flex items-center gap-3">
          <div className="p-2 bg-primary/10 rounded-lg">
            <Bell className="h-5 w-5 text-primary" />
          </div>
          <div>
            <CardTitle>Notification Preferences</CardTitle>
            <CardDescription>
              Choose how each kind of notification reaches you. Preferences apply
              to in-app, push and email delivery together.
            </CardDescription>
          </div>
        </div>
      </CardHeader>
      <CardContent className="space-y-6">
        {loadError ? (
          <div className="flex flex-col items-center gap-3 py-6 text-center">
            <p className="text-sm text-destructive" role="alert">
              Could not load preferences: {loadError}.
            </p>
            <Button variant="outline" size="sm" onClick={() => void load()}>
              <RefreshCw className="h-4 w-4 mr-2" aria-hidden="true" />
              Retry loading preferences
            </Button>
          </div>
        ) : !payload ? (
          <p className="text-sm text-muted-foreground" role="status">
            Loading notification preferences…
          </p>
        ) : (
          <>
            <section aria-label="Delivery channels">
              <ul className="space-y-3">
                {payload.channels.map((preference) => {
                  const meta = CHANNEL_META[preference.channel];
                  return (
                    <li
                      key={preference.channel}
                      className="flex items-center justify-between gap-4 rounded-lg border px-4 py-3 transition-colors"
                    >
                      <div className="flex items-start gap-3">
                        <div className="mt-0.5 rounded-md border p-2">{meta.icon}</div>
                        <div>
                          <p className="font-medium">{meta.label}</p>
                          <p className="text-sm text-muted-foreground">
                            {meta.description}
                          </p>
                        </div>
                      </div>
                      <PreferenceToggle
                        checked={preference.enabled}
                        disabled={savingKey === `channel:${preference.channel}`}
                        label={`${meta.label} notifications`}
                        onChange={(next) => toggleChannel(preference.channel, next)}
                      />
                    </li>
                  );
                })}
              </ul>
            </section>

            <section aria-label="Email categories">
              <ul className="space-y-3">
                {payload.categories.map((category) => {
                  const locked = !category.optional;
                  return (
                    <li
                      key={category.category}
                      className="flex items-center justify-between gap-4 rounded-lg border px-4 py-3"
                    >
                      <div className="flex items-start gap-3">
                        {locked ? (
                          <ShieldCheck
                            className="mt-1 h-4 w-4 text-primary"
                            aria-hidden="true"
                          />
                        ) : (
                          <Mail className="mt-1 h-4 w-4 text-muted-foreground" aria-hidden="true" />
                        )}
                        <div>
                          <p className="font-medium capitalize">
                            {category.category.replace(/_/g, " ")}
                          </p>
                          {locked ? (
                            <p className="text-sm text-muted-foreground">
                              {payload.mandatoryNotice}
                            </p>
                          ) : (
                            <p className="text-sm text-muted-foreground">
                              Receive optional email for this category.
                            </p>
                          )}
                        </div>
                      </div>
                      <PreferenceToggle
                        checked={locked ? true : category.subscribed}
                        disabled={locked || savingKey === `category:${category.category}`}
                        label={`${category.category.replace(/_/g, " ")} email`}
                        onChange={(next) => toggleCategory(category.category, next)}
                      />
                    </li>
                  );
                })}
              </ul>
            </section>

            {saveError && (
              <div
                role="alert"
                className="flex flex-col gap-3 rounded-lg border border-destructive/40 bg-destructive/5 p-4"
              >
                <div className="flex items-center gap-2 text-sm text-destructive">
                  <AlertCircle className="h-4 w-4" aria-hidden="true" />
                  <span>Failed to save preference: {saveError}.</span>
                </div>
                {lastAction && (
                  <Button variant="outline" size="sm" onClick={lastAction}>
                    <RefreshCw className="h-4 w-4 mr-2" aria-hidden="true" />
                    Retry saving preference
                  </Button>
                )}
              </div>
            )}
          </>
        )}

        <StatusAnnouncer message={statusMessage} />
        <AlertAnnouncer message={errorMessage} />
      </CardContent>
    </Card>
  );
}

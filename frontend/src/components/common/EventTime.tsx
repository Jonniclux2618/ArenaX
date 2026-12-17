"use client";

import React from "react";
import { useLocale } from "next-intl";
import { formatEventInstant } from "@/lib/timezone";
import { useTimezonePreference } from "@/hooks/useTimezonePreference";
import { cn } from "@/lib/utils";

interface EventTimeProps {
  date: string | Date | number | null | undefined;
  /** Explicit event timezone (IANA). When provided, takes precedence. */
  eventTimeZone?: string | null;
  mode?: "date" | "time" | "datetime";
  locale?: string;
  className?: string;
  /** Show the timezone label as a visible suffix (default true for datetime/time). */
  showTimeZone?: boolean;
  fallback?: string;
}

/**
 * Renders an event instant in the resolved timezone (event > profile pref > browser).
 * Shows a timezone label so the display is never ambiguous.
 */
export function EventTime({
  date,
  eventTimeZone,
  mode = "datetime",
  locale: localeProp,
  className,
  showTimeZone = mode !== "date",
  fallback = "—",
}: EventTimeProps) {
  const localeFromContext = useLocale();
  const locale = localeProp || localeFromContext || "en-US";
  const { preference } = useTimezonePreference();

  if (date === null || date === undefined || date === "") {
    return <span className={className}>{fallback}</span>;
  }

  const formatted = formatEventInstant({
    date,
    locale,
    preference,
    eventTimeZone,
    mode,
    includeTimeZoneName: showTimeZone,
  });

  if (formatted.text === "Invalid date") {
    return <span className={className}>{fallback}</span>;
  }

  return (
    <time
      dateTime={formatted.iso}
      title={`${formatted.iso} · ${formatted.label}`}
      data-timezone={formatted.timeZone}
      data-timezone-source={formatted.source}
      className={cn("whitespace-nowrap", className)}
    >
      {formatted.text}
    </time>
  );
}

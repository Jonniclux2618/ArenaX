import React from "react";
import { cn } from "@/lib/utils";
import { getStatusVisual, statusIconGlyph, StatusDomain } from "@/lib/status";

interface StatusBadgeProps {
  domain: StatusDomain;
  status: string;
  className?: string;
  labelOverride?: string;
}

export function StatusBadge({ domain, status, className, labelOverride }: StatusBadgeProps) {
  const visual = getStatusVisual(domain, status);
  const label = labelOverride ?? visual.label;
  const shape = visual.shape === "pill" ? "rounded-full" : visual.shape === "square" ? "rounded-none" : "rounded-md";
  return (
    <span
      className={cn("inline-flex items-center gap-1.5 px-2.5 py-1 text-xs font-semibold", shape, visual.className, className)}
      data-status={status}
      aria-label={`Status: ${label}`}
      role="status"
    >
      <span aria-hidden="true" className="text-[11px] leading-none">{statusIconGlyph(visual.icon)}</span>
      <span>{label}</span>
    </span>
  );
}

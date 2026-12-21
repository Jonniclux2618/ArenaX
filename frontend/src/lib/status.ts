export type StatusDomain = "match" | "tournament" | "dispute" | "payment";

export interface StatusVisual {
  label: string;
  icon: "dot" | "play" | "check" | "alert" | "x" | "clock" | "lock";
  shape: "pill" | "rounded" | "square";
  className: string;
}

const MATCH: Record<string, StatusVisual> = {
  pending: { label: "Pending", icon: "clock", shape: "pill", className: "bg-slate-100 text-slate-800 border border-slate-300 dark:bg-slate-800 dark:text-slate-100 dark:border-slate-600" },
  in_progress: { label: "In progress", icon: "play", shape: "pill", className: "bg-blue-100 text-blue-800 border border-blue-300 dark:bg-blue-900/40 dark:text-blue-100 dark:border-blue-700" },
  completed: { label: "Completed", icon: "check", shape: "pill", className: "bg-green-100 text-green-800 border border-green-300 dark:bg-green-900/40 dark:text-green-100 dark:border-green-700" },
  disputed: { label: "Disputed", icon: "alert", shape: "pill", className: "bg-amber-100 text-amber-900 border border-amber-400 dark:bg-amber-900/40 dark:text-amber-100 dark:border-amber-700" },
  cancelled: { label: "Cancelled", icon: "x", shape: "pill", className: "bg-red-100 text-red-800 border border-red-300 dark:bg-red-900/40 dark:text-red-100 dark:border-red-700" },
};

const PAYMENT: Record<string, StatusVisual> = {
  pending: { label: "Pending", icon: "clock", shape: "rounded", className: "bg-amber-100 text-amber-900 border border-amber-400 dark:bg-amber-900/40 dark:text-amber-100 dark:border-amber-700" },
  completed: { label: "Completed", icon: "check", shape: "rounded", className: "bg-green-100 text-green-800 border border-green-300 dark:bg-green-900/40 dark:text-green-100 dark:border-green-700" },
  failed: { label: "Failed", icon: "x", shape: "rounded", className: "bg-red-100 text-red-800 border border-red-300 dark:bg-red-900/40 dark:text-red-100 dark:border-red-700" },
};

export function getStatusVisual(domain: StatusDomain, status: string): StatusVisual {
  const key = (status || "").toLowerCase();
  const map = domain === "payment" ? PAYMENT : MATCH;
  return map[key] ?? { label: status || "Unknown", icon: "dot", shape: "pill", className: "bg-muted text-foreground border border-border" };
}

export function statusIconGlyph(icon: StatusVisual["icon"]): string {
  switch (icon) {
    case "play": return "▶";
    case "check": return "✓";
    case "alert": return "!";
    case "x": return "×";
    case "clock": return "◷";
    case "lock": return "🔒";
    default: return "●";
  }
}

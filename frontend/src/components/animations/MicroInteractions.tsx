"use client";

import { motion } from "framer-motion";
import { useReducedMotion } from "@/hooks/useReducedMotion";

/**
 * Micro-interaction variants (#446).
 *
 * The plain objects remain exported for callers that spread them into
 * `motion.*` props, but every sanctioned consumer should prefer
 * `useMotionVariant(...)`: it returns the variant in full-motion mode and an
 * inert object under the unified reduced-motion resolver (system query OR
 * saved accessibility preference), so decorative hover/tap/pulse/shimmer
 * motion is suppressed without each call site re-implementing the check.
 */

export const hoverScale = {
  whileHover: { scale: 1.03 },
  whileTap: { scale: 0.97 },
  transition: { type: "spring", stiffness: 400, damping: 17 },
};

export const hoverLift = {
  whileHover: { y: -2, boxShadow: "0 4px 12px rgba(0,0,0,0.15)" },
  whileTap: { y: 0 },
  transition: { type: "spring", stiffness: 400, damping: 17 },
};

export const tapFeedback = {
  whileTap: { scale: 0.95 },
  transition: { duration: 0.1 },
};

export const pulse = {
  animate: {
    scale: [1, 1.05, 1],
    transition: { duration: 1.5, repeat: Infinity, ease: "easeInOut" },
  },
};

export const shimmer = {
  animate: {
    backgroundPosition: ["200% 0", "-200% 0"],
    transition: { duration: 2, repeat: Infinity, ease: "linear" },
  },
};

export type MotionVariantName =
  | "hoverScale"
  | "hoverLift"
  | "tapFeedback"
  | "pulse"
  | "shimmer";

const NO_MOTION_PROPS = {
  transition: { duration: 0 },
} as const;

/** Resolve a variant honouring the unified reduced-motion policy (#446). */
export function useMotionVariant(variant: MotionVariantName) {
  const reducedMotion = useReducedMotion();
  if (reducedMotion) {
    return NO_MOTION_PROPS;
  }
  switch (variant) {
    case "hoverScale":
      return hoverScale;
    case "hoverLift":
      return hoverLift;
    case "tapFeedback":
      return tapFeedback;
    case "pulse":
      return pulse;
    case "shimmer":
      return shimmer;
  }
}

interface MotionCardProps {
  children: React.ReactNode;
  className?: string;
}

export function MotionCard({ children, className }: MotionCardProps) {
  const motionProps = useMotionVariant("hoverLift");
  return (
    <motion.div className={className} {...motionProps}>
      {children}
    </motion.div>
  );
}

interface MotionButtonProps {
  children: React.ReactNode;
  className?: string;
  onClick?: () => void;
}

export function MotionButton({ children, className, onClick }: MotionButtonProps) {
  const motionProps = useMotionVariant("hoverScale");
  return (
    <motion.button className={className} onClick={onClick} {...motionProps}>
      {children}
    </motion.button>
  );
}

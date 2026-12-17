import { motion } from "framer-motion";
import type { ReactNode } from "react";
import { useEffectiveReducedMotion } from "../../theme/m3Theme";

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  badge?: string | number;
  icon?: ReactNode;
}

interface PillSegmentedControlProps<T extends string> {
  options: SegmentedOption<T>[];
  value: T;
  onChange: (value: T) => void;
  layoutId: string;
  size?: "sm" | "md";
  className?: string;
}

/**
 * M3 Expressive segmented pill selector with Framer Motion shared layout indicator.
 */
export function PillSegmentedControl<T extends string>({
  options,
  value,
  onChange,
  layoutId,
  size = "md",
  className = "",
}: PillSegmentedControlProps<T>) {
  const reducedMotion = useEffectiveReducedMotion();
  const padClass = size === "sm" ? "px-3 py-1.5 text-xs" : "px-4 py-2 text-sm";

  return (
    <div
      className={`inline-flex items-center gap-1 p-1 rounded-full ${className}`}
      style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
    >
      {options.map((opt) => {
        const active = opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            onClick={() => onChange(opt.value)}
            className={`relative inline-flex items-center gap-1.5 rounded-full font-medium cursor-pointer transition-colors ${padClass}`}
            style={{
              color: active
                ? "var(--md-sys-color-on-secondary-container)"
                : "var(--md-sys-color-on-surface-variant)",
            }}
          >
            {active && (
              <motion.span
                layoutId={layoutId}
                transition={
                  reducedMotion
                    ? { duration: 0 }
                    : { type: "spring", stiffness: 460, damping: 34 }
                }
                className="absolute inset-0 rounded-full"
                style={{ backgroundColor: "var(--md-sys-color-secondary-container)" }}
              />
            )}
            <span className="relative z-10 inline-flex items-center gap-1.5">
              {opt.icon}
              <span>{opt.label}</span>
              {opt.badge !== undefined && (
                <span
                  className="px-1.5 py-0.5 text-[11px] rounded-full tabular-nums"
                  style={{
                    backgroundColor: active
                      ? "var(--md-sys-color-surface-container-highest)"
                      : "var(--md-sys-color-surface-container-high)",
                    color: "var(--md-sys-color-on-surface-variant)",
                  }}
                >
                  {opt.badge}
                </span>
              )}
            </span>
          </button>
        );
      })}
    </div>
  );
}

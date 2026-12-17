import { motion, type HTMLMotionProps } from "framer-motion";
import type { ReactNode } from "react";
import { useEffectiveReducedMotion } from "../../theme/m3Theme";

export type SquircleVariant = "filled" | "tonal" | "outlined" | "danger" | "text";
export type SquircleSize = "sm" | "md" | "lg";

interface SquircleButtonProps extends Omit<HTMLMotionProps<"button">, "children"> {
  variant?: SquircleVariant;
  size?: SquircleSize;
  icon?: ReactNode;
  children: ReactNode;
}

const SIZE_CLASSES: Record<SquircleSize, string> = {
  sm: "h-8 px-3.5 text-xs gap-1.5",
  md: "h-10 px-5 text-sm gap-2",
  lg: "h-12 px-6 text-base gap-2.5",
};

function variantStyles(variant: SquircleVariant): {
  bg: string;
  fg: string;
  ring?: string;
} {
  switch (variant) {
    case "filled":
      return {
        bg: "var(--md-sys-color-primary)",
        fg: "var(--md-sys-color-on-primary)",
      };
    case "danger":
      return {
        bg: "var(--md-sys-color-error-container)",
        fg: "var(--md-sys-color-on-error-container)",
      };
    case "outlined":
      return {
        bg: "var(--md-sys-color-surface-container-low)",
        fg: "var(--md-sys-color-on-surface)",
        ring: "1px solid var(--md-sys-color-outline-variant)",
      };
    case "text":
      return {
        bg: "transparent",
        fg: "var(--md-sys-color-primary)",
      };
    case "tonal":
    default:
      return {
        bg: "var(--md-sys-color-secondary-container)",
        fg: "var(--md-sys-color-on-secondary-container)",
      };
  }
}

/**
 * M3 Expressive morphing pill button that softens into a 14px squircle on press.
 */
export function SquircleButton({
  variant = "tonal",
  size = "md",
  icon,
  children,
  className = "",
  disabled,
  type = "button",
  style,
  ...rest
}: SquircleButtonProps) {
  const reducedMotion = useEffectiveReducedMotion();
  const palette = variantStyles(variant);

  return (
    <motion.button
      type={type}
      disabled={disabled}
      initial={false}
      whileHover={disabled || reducedMotion ? undefined : { filter: "brightness(1.08)" }}
      whileTap={
        disabled
          ? undefined
          : reducedMotion
            ? { opacity: 0.85 }
            : { borderRadius: "14px", scale: 0.96 }
      }
      transition={{ type: "spring", stiffness: 520, damping: 28 }}
      className={`inline-flex items-center justify-center font-medium cursor-pointer select-none transition-opacity disabled:opacity-45 disabled:cursor-not-allowed ${SIZE_CLASSES[size]} ${className}`}
      style={{
        borderRadius: "9999px",
        backgroundColor: palette.bg,
        color: palette.fg,
        border: palette.ring ?? "none",
        ...style,
      }}
      {...rest}
    >
      {icon && <span className="inline-flex shrink-0">{icon}</span>}
      <span>{children}</span>
    </motion.button>
  );
}

import { AnimatePresence, motion } from "framer-motion";
import type { ReactNode } from "react";
import type { HealthSeverity, RiskTier } from "../../api/types";
import { SquircleButton } from "../m3/SquircleButton";

export function SeverityPill({ severity }: { severity: HealthSeverity }) {
  const palette: Record<HealthSeverity, { bg: string; fg: string; label: string }> = {
    ok: {
      bg: "var(--md-sys-color-success-container)",
      fg: "var(--md-sys-color-success)",
      label: "Healthy",
    },
    warning: {
      bg: "var(--md-sys-color-warning-container)",
      fg: "var(--md-sys-color-warning)",
      label: "Warning",
    },
    critical: {
      bg: "var(--md-sys-color-error-container)",
      fg: "var(--md-sys-color-on-error-container)",
      label: "Critical",
    },
    busy: {
      bg: "var(--md-sys-color-tertiary-container)",
      fg: "var(--md-sys-color-on-tertiary-container)",
      label: "Busy",
    },
  };
  const cfg = palette[severity];
  return (
    <span
      className="inline-flex items-center px-2.5 py-0.5 rounded-full text-[11px] font-semibold tracking-tight shrink-0"
      style={{ backgroundColor: cfg.bg, color: cfg.fg }}
    >
      {cfg.label}
    </span>
  );
}

export function RiskPill({ risk }: { risk: RiskTier }) {
  const palette: Record<RiskTier, { bg: string; fg: string; label: string }> = {
    low: {
      bg: "var(--md-sys-color-success-container)",
      fg: "var(--md-sys-color-success)",
      label: "Low risk",
    },
    medium: {
      bg: "var(--md-sys-color-warning-container)",
      fg: "var(--md-sys-color-warning)",
      label: "Medium risk",
    },
    high: {
      bg: "var(--md-sys-color-error-container)",
      fg: "var(--md-sys-color-on-error-container)",
      label: "High risk",
    },
  };
  const cfg = palette[risk];
  return (
    <span
      className="inline-flex items-center px-2.5 py-0.5 rounded-full text-[11px] font-semibold tracking-tight shrink-0"
      style={{ backgroundColor: cfg.bg, color: cfg.fg }}
    >
      {cfg.label}
    </span>
  );
}

export function EmptyStateCard({
  icon,
  title,
  message,
  action,
}: {
  icon: ReactNode;
  title: string;
  message: string;
  action?: ReactNode;
}) {
  return (
    <div
      className="rounded-[28px] p-10 flex flex-col items-center justify-center text-center max-w-xl mx-auto my-8 space-y-3"
      style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
    >
      <div
        className="w-14 h-14 rounded-[20px] flex items-center justify-center"
        style={{
          backgroundColor: "var(--md-sys-color-surface-container-high)",
          color: "var(--md-sys-color-primary)",
        }}
      >
        {icon}
      </div>
      <h3 className="text-lg font-semibold tracking-tight">{title}</h3>
      <p
        className="text-sm leading-relaxed max-w-md"
        style={{ color: "var(--md-sys-color-on-surface-variant)" }}
      >
        {message}
      </p>
      {action && <div className="pt-2">{action}</div>}
    </div>
  );
}

interface ConfirmModalProps {
  open: boolean;
  title: string;
  description: string;
  paths?: string[];
  confirmLabel?: string;
  danger?: boolean;
  busy?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ConfirmModal({
  open,
  title,
  description,
  paths = [],
  confirmLabel = "Confirm",
  danger = false,
  busy = false,
  onConfirm,
  onCancel,
}: ConfirmModalProps) {
  return (
    <AnimatePresence>
      {open && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ backgroundColor: "rgba(0, 0, 0, 0.56)" }}
          onClick={busy ? undefined : onCancel}
        >
          <motion.div
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.96, y: 8 }}
            transition={{ duration: 0.16 }}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-[28px] p-6 space-y-4 shadow-2xl"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            <h3 className="text-lg font-semibold tracking-tight">{title}</h3>
            <p
              className="text-sm leading-relaxed"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              {description}
            </p>
            {paths.length > 0 && (
              <div
                className="max-h-40 overflow-y-auto rounded-[18px] p-3 space-y-1 text-xs font-mono selectable-text"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container-lowest)",
                  color: "var(--md-sys-color-on-surface-variant)",
                }}
              >
                {paths.map((p) => (
                  <div key={p} className="truncate" title={p}>
                    {p}
                  </div>
                ))}
              </div>
            )}
            <div className="flex items-center justify-end gap-2.5 pt-2">
              <SquircleButton
                variant="text"
                size="sm"
                onClick={onCancel}
                disabled={busy}
              >
                Cancel
              </SquircleButton>
              <SquircleButton
                variant={danger ? "danger" : "filled"}
                size="sm"
                onClick={onConfirm}
                disabled={busy}
              >
                {busy ? "Working..." : confirmLabel}
              </SquircleButton>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

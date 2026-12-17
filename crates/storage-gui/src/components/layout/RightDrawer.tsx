import { AnimatePresence, motion } from "framer-motion";
import { X } from "lucide-react";
import type { ReactNode } from "react";
import { useEffectiveReducedMotion } from "../../theme/m3Theme";

interface RightDrawerProps {
  open: boolean;
  title: string;
  subtitle?: string | null;
  onClose?: () => void;
  children: ReactNode;
}

/**
 * M3 Expressive collapsible contextual drawer (Metrolist queue/details surface).
 */
export function RightDrawer({
  open,
  title,
  subtitle,
  onClose,
  children,
}: RightDrawerProps) {
  const reducedMotion = useEffectiveReducedMotion();

  return (
    <AnimatePresence initial={false}>
      {open && (
        <motion.aside
          key="right-drawer"
          initial={reducedMotion ? { opacity: 1 } : { width: 0, opacity: 0 }}
          animate={reducedMotion ? { opacity: 1 } : { width: 344, opacity: 1 }}
          exit={reducedMotion ? { opacity: 0 } : { width: 0, opacity: 0 }}
          transition={{ duration: reducedMotion ? 0.01 : 0.24, ease: [0.2, 0, 0, 1] }}
          className="shrink-0 h-full overflow-hidden"
        >
          <div
            className="w-[344px] h-full flex flex-col rounded-[28px] overflow-hidden"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
          >
            <div className="flex items-start justify-between gap-2 px-5 pt-5 pb-3 shrink-0">
              <div className="min-w-0">
                <h2
                  className="text-base font-semibold tracking-tight truncate"
                  style={{ color: "var(--md-sys-color-on-surface)" }}
                >
                  {title}
                </h2>
                {subtitle && (
                  <p
                    className="text-xs mt-0.5 truncate"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    {subtitle}
                  </p>
                )}
              </div>
              {onClose && (
                <button
                  type="button"
                  onClick={onClose}
                  aria-label="Close inspector"
                  className="w-8 h-8 rounded-full flex items-center justify-center shrink-0 cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)]"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  <X size={16} />
                </button>
              )}
            </div>
            <div className="flex-1 overflow-y-auto px-5 pb-5 space-y-4">
              {children}
            </div>
          </div>
        </motion.aside>
      )}
    </AnimatePresence>
  );
}

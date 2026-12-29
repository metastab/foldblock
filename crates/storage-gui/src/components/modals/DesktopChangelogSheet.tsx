import { AnimatePresence, motion } from "framer-motion";
import { History, X } from "lucide-react";
import { useEffect } from "react";
import { useEffectiveReducedMotion } from "../../theme/m3Theme";
import { DESKTOP_CHANGELOG } from "../../utils/desktopChangelog";

interface DesktopChangelogSheetProps {
  open: boolean;
  onClose: () => void;
}

export function DesktopChangelogSheet({ open, onClose }: DesktopChangelogSheetProps) {
  const reducedMotion = useEffectiveReducedMotion();

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [onClose, open]);

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          key="desktop-changelog-backdrop"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: reducedMotion ? 0.01 : 0.22 }}
          className="fixed inset-0 z-[60] flex flex-col items-center justify-end p-4 sm:p-6"
          style={{ backgroundColor: "rgba(0, 0, 0, 0.58)" }}
          onClick={onClose}
          role="dialog"
          aria-modal="true"
          aria-label="Changelog"
        >
          <motion.div
            key="desktop-changelog-sheet"
            initial={reducedMotion ? { opacity: 0 } : { y: 48, opacity: 0 }}
            animate={reducedMotion ? { opacity: 1 } : { y: 0, opacity: 1 }}
            exit={reducedMotion ? { opacity: 0 } : { y: 48, opacity: 0 }}
            transition={
              reducedMotion
                ? { duration: 0.01 }
                : { duration: 0.28, ease: [0.2, 0.8, 0.2, 1] }
            }
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-2xl rounded-[28px] flex flex-col overflow-hidden shadow-2xl"
            style={{
              maxHeight: "75vh",
              backgroundColor: "var(--md-sys-color-surface-container-low)",
              border: "1px solid var(--md-sys-color-outline-variant)",
            }}
          >
            <div className="shrink-0 px-6 pt-5 pb-4 flex items-center justify-between gap-3">
              <div className="flex items-center gap-2.5">
                <History size={18} style={{ color: "var(--md-sys-color-primary)" }} />
                <h2 className="text-base font-semibold tracking-tight">Changelog</h2>
              </div>
              <button
                type="button"
                onClick={onClose}
                aria-label="Close changelog"
                className="w-8 h-8 rounded-full flex items-center justify-center cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-highest)]"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container-high)",
                  color: "var(--md-sys-color-on-surface-variant)",
                }}
              >
                <X size={15} />
              </button>
            </div>

            <div
              className="flex-1 min-h-0 overflow-y-auto px-6 pb-6 pt-4 space-y-4"
              style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
            >
              {DESKTOP_CHANGELOG.map((entry) => (
                <article
                  key={entry.version}
                  className="rounded-[22px] p-4 space-y-3"
                  style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span
                      className="px-2.5 py-0.5 rounded-full text-xs font-semibold tabular-nums"
                      style={{
                        backgroundColor: "var(--md-sys-color-primary-container)",
                        color: "var(--md-sys-color-on-primary-container)",
                      }}
                    >
                      {entry.version}
                    </span>
                    <span
                      className="text-xs"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      {entry.date}
                    </span>
                  </div>

                  <div className="space-y-1.5">
                    <div
                      className="text-[11px] font-semibold uppercase tracking-wide"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      Summary
                    </div>
                    <ul className="list-disc pl-5 space-y-1 text-xs leading-relaxed">
                      {entry.summary.map((bullet, idx) => (
                        <li key={idx}>{bullet}</li>
                      ))}
                    </ul>
                  </div>

                  <div
                    className="pt-2.5 space-y-1"
                    style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
                  >
                    <div
                      className="text-[11px] font-semibold uppercase tracking-wide"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      Detailed Description
                    </div>
                    <p
                      className="text-xs leading-relaxed"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      {entry.details}
                    </p>
                  </div>
                </article>
              ))}
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

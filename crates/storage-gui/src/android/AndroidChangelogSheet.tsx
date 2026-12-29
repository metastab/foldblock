import { History, X } from "lucide-react";
import { useEffect, useState } from "react";
import { ANDROID_CHANGELOG } from "./androidChangelog";

interface AndroidChangelogSheetProps {
  open: boolean;
  onClose: () => void;
  onRegisterBackHandler?: (fn: (() => boolean) | null) => void;
}

export function AndroidChangelogSheet({
  open,
  onClose,
  onRegisterBackHandler,
}: AndroidChangelogSheetProps) {
  const [rendered, setRendered] = useState(open);
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    if (open) {
      setRendered(true);
      const raf = window.requestAnimationFrame(() => {
        setVisible(true);
      });
      return () => window.cancelAnimationFrame(raf);
    }
    setVisible(false);
    const timer = window.setTimeout(() => setRendered(false), 280);
    return () => window.clearTimeout(timer);
  }, [open]);

  useEffect(() => {
    if (!onRegisterBackHandler) return;
    if (open) {
      onRegisterBackHandler(() => {
        onClose();
        return true;
      });
    } else {
      onRegisterBackHandler(null);
    }
    return () => onRegisterBackHandler(null);
  }, [open, onClose, onRegisterBackHandler]);

  if (!rendered) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex flex-col justify-end transition-opacity duration-[280ms] ease-out"
      style={{
        backgroundColor: "rgba(0, 0, 0, 0.52)",
        opacity: visible ? 1 : 0,
      }}
      onClick={onClose}
      role="dialog"
      aria-modal="true"
      aria-label="Changelog"
    >
      <div
        className="w-full rounded-t-[28px] flex flex-col overflow-hidden shadow-2xl"
        style={{
          height: "75vh",
          maxHeight: "75vh",
          backgroundColor: "var(--md-sys-color-surface-container-low)",
          paddingBottom: "max(1rem, env(safe-area-inset-bottom))",
          transform: visible ? "translateY(0)" : "translateY(100%)",
          transition: "transform 280ms cubic-bezier(0.2, 0.8, 0.2, 1)",
        }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="shrink-0 px-5 pt-3 pb-3 flex items-center justify-between gap-2">
          <div className="flex items-center gap-2.5">
            <History size={18} style={{ color: "var(--md-sys-color-primary)" }} />
            <h2 className="text-base font-semibold">Changelog</h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close changelog"
            className="w-8 h-8 rounded-full flex items-center justify-center cursor-pointer active:scale-95 transition-transform"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            <X size={15} />
          </button>
        </div>

        <div
          className="flex-1 min-h-0 overflow-y-auto px-5 pb-4 pt-1 space-y-4"
          style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
        >
          {ANDROID_CHANGELOG.map((entry) => (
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
                  className="text-[11px]"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  {entry.date}
                </span>
              </div>

              <div className="space-y-1.5">
                <div
                  className="text-[10.5px] font-semibold uppercase tracking-wide"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  Summary
                </div>
                <ul className="list-disc pl-4 space-y-1 text-xs leading-relaxed">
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
                  className="text-[10.5px] font-semibold uppercase tracking-wide"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  Details
                </div>
                <p
                  className="text-[11.5px] leading-relaxed"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  {entry.details}
                </p>
              </div>
            </article>
          ))}
        </div>
      </div>
    </div>
  );
}

import { History, X } from "lucide-react";
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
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

  if (!rendered || typeof document === "undefined") return null;

  return createPortal(
    <div
      data-swipe-block="true"
      data-android-overlay="true"
      className="transition-opacity duration-[280ms] ease-out"
      style={{
        position: "fixed",
        inset: 0,
        width: "100vw",
        height: "100dvh",
        zIndex: 70,
        backgroundColor: "rgba(0, 0, 0, 0.56)",
        opacity: visible ? 1 : 0,
      }}
      onClick={onClose}
      role="dialog"
      aria-modal="true"
      aria-label="What's New"
    >
      <div
        className="rounded-t-[28px] flex flex-col overflow-hidden shadow-2xl"
        style={{
          position: "fixed",
          left: 0,
          right: 0,
          bottom: 0,
          width: "100%",
          maxWidth: "100vw",
          boxSizing: "border-box",
          height: "75vh",
          maxHeight: "75dvh",
          backgroundColor: "var(--md-sys-color-surface-container-low)",
          paddingBottom: "max(1rem, env(safe-area-inset-bottom))",
          transform: visible ? "translateY(0)" : "translateY(100%)",
          transition: "transform 280ms cubic-bezier(0.2, 0.8, 0.2, 1)",
        }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="shrink-0 px-5 pt-4 pb-3.5 flex items-center justify-between gap-2 min-w-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <History size={20} className="shrink-0" style={{ color: "var(--md-sys-color-primary)" }} />
            <h2 className="text-[19px] font-bold tracking-tight truncate">What&apos;s New</h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close changelog"
            className="w-9 h-9 rounded-full shrink-0 flex items-center justify-center cursor-pointer active:scale-95 transition-transform"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            <X size={16} />
          </button>
        </div>

        <div
          className="flex-1 min-h-0 overflow-y-auto overflow-x-hidden px-4 pb-6 pt-3 space-y-4"
          style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
        >
          {ANDROID_CHANGELOG.map((entry, entryIdx) => (
            <article
              key={entry.version}
              className="rounded-[24px] p-5 space-y-3 min-w-0 overflow-hidden"
              style={{
                backgroundColor:
                  entryIdx === 0
                    ? "var(--md-sys-color-surface-container-high)"
                    : "var(--md-sys-color-surface-container)",
              }}
            >
              <div className="flex items-center justify-between gap-2 flex-wrap min-w-0">
                <span
                  className="px-3 py-1 rounded-full text-[13px] font-bold tracking-tight tabular-nums shrink-0"
                  style={{
                    backgroundColor: "var(--md-sys-color-primary-container)",
                    color: "var(--md-sys-color-on-primary-container)",
                  }}
                >
                  {entry.version}
                </span>
                <span
                  className="text-[12.5px] font-medium shrink-0"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  {entry.date}
                </span>
              </div>

              <h3
                className="text-[16px] font-semibold tracking-tight leading-snug break-words min-w-0"
                style={{ color: "var(--md-sys-color-on-surface)" }}
              >
                {entry.headline}
              </h3>

              <ul className="space-y-2.5 pt-0.5 min-w-0">
                {entry.changes.map((bullet, idx) => (
                  <li
                    key={idx}
                    className="flex items-start gap-2.5 text-[14.5px] font-normal leading-[1.55] tracking-[-0.005em] min-w-0"
                    style={{ color: "var(--md-sys-color-on-surface)" }}
                  >
                    <span
                      className="w-1.5 h-1.5 shrink-0 mt-[9px]"
                      style={{
                        borderRadius: "0px",
                        backgroundColor: "var(--md-sys-color-primary)",
                      }}
                    />
                    <span className="min-w-0 break-words">{bullet}</span>
                  </li>
                ))}
              </ul>
            </article>
          ))}
        </div>
      </div>
    </div>,
    document.body,
  );
}

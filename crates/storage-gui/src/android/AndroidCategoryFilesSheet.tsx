import { ArrowLeft, FolderSearch } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { SquircleButton } from "../components/m3/SquircleButton";
import {
  ANDROID_CATEGORIES,
  type AndroidFileCategoryId,
  type AndroidIndexedFile,
} from "./androidCategories";
import {
  type AndroidActionableFile,
  AndroidFileActionSheet,
} from "./AndroidFileActionSheet";
import { formatRelativeTime } from "./androidFileTypes";
import { formatBytesDecimalOrIec, middleTruncate } from "./androidHelpers";
import { AndroidFileThumb } from "./AndroidMediaIcon";

type CategorySortKey = "size" | "date";

interface AndroidCategoryFilesSheetProps {
  categoryId: AndroidFileCategoryId | null;
  hasScan: boolean;
  files: AndroidIndexedFile[];
  onClose: () => void;
  onStartScan: () => void;
  onRevealInAnalyzer: (path: string) => void;
  onFileDeleted: (path: string) => void;
  onNotify: (kind: "success" | "error", text: string) => void;
  onRegisterBackHandler?: (fn: (() => boolean) | null) => void;
}

const PAGE_SIZE = 80;

export function AndroidCategoryFilesSheet({
  categoryId,
  hasScan,
  files,
  onClose,
  onStartScan,
  onRevealInAnalyzer,
  onFileDeleted,
  onNotify,
  onRegisterBackHandler,
}: AndroidCategoryFilesSheetProps) {
  const [sortBy, setSortBy] = useState<CategorySortKey>("size");
  const [visibleLimit, setVisibleLimit] = useState(PAGE_SIZE);
  const [selected, setSelected] = useState<AndroidActionableFile | null>(null);

  useEffect(() => {
    setVisibleLimit(PAGE_SIZE);
    setSelected(null);
  }, [categoryId]);

  useEffect(() => {
    if (!onRegisterBackHandler) return;
    if (!categoryId) {
      onRegisterBackHandler(null);
      return;
    }
    onRegisterBackHandler(() => {
      if (selected) {
        setSelected(null);
        return true;
      }
      onClose();
      return true;
    });
    return () => onRegisterBackHandler(null);
  }, [categoryId, onClose, onRegisterBackHandler, selected]);

  const sorted = useMemo(() => {
    const copy = [...files];
    if (sortBy === "date") {
      copy.sort((a, b) => b.mtimeEpochMs - a.mtimeEpochMs || b.sizeBytes - a.sizeBytes);
    } else {
      copy.sort((a, b) => b.sizeBytes - a.sizeBytes || b.mtimeEpochMs - a.mtimeEpochMs);
    }
    return copy;
  }, [files, sortBy]);

  if (!categoryId || typeof document === "undefined") return null;

  const meta = ANDROID_CATEGORIES.find((c) => c.id === categoryId);
  const totalBytes = files.reduce((s, f) => s + f.sizeBytes, 0);
  const shown = sorted.slice(0, visibleLimit);
  const remaining = sorted.length - shown.length;

  return createPortal(
    <div
      data-swipe-block="true"
      data-android-overlay="true"
      className="flex flex-col overflow-hidden"
      style={{
        position: "fixed",
        inset: 0,
        width: "100vw",
        height: "100dvh",
        zIndex: 60,
        backgroundColor: "var(--md-sys-color-surface)",
        color: "var(--md-sys-color-on-surface)",
        paddingTop: "max(0.75rem, env(safe-area-inset-top))",
        paddingBottom: "max(0.5rem, env(safe-area-inset-bottom))",
      }}
      role="dialog"
      aria-modal="true"
      aria-label={meta?.label ?? "Category files"}
    >
      {/* Header */}
      <div className="shrink-0 px-3 pb-3 flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <button
            type="button"
            onClick={onClose}
            aria-label="Back to Overview"
            className="w-9 h-9 rounded-full flex items-center justify-center shrink-0 cursor-pointer active:scale-95 transition-transform"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            <ArrowLeft size={18} />
          </button>
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <span
                className="w-2.5 h-2.5 shrink-0"
                style={{ backgroundColor: meta?.color ?? "#64748B" }}
              />
              <h2 className="text-base font-semibold truncate">{meta?.label ?? categoryId}</h2>
            </div>
            {hasScan && (
              <div
                className="text-[11px] tabular-nums"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                {files.length.toLocaleString()} {files.length === 1 ? "file" : "files"} ·{" "}
                {formatBytesDecimalOrIec(totalBytes)}
              </div>
            )}
          </div>
        </div>

        {/* Size | Date Sort Toggle */}
        {hasScan && files.length > 0 && (
          <div
            className="p-0.5 rounded-full inline-flex items-center shrink-0"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            {(["size", "date"] as const).map((opt) => {
              const active = sortBy === opt;
              return (
                <button
                  key={opt}
                  type="button"
                  onClick={() => setSortBy(opt)}
                  className="px-3 py-1 rounded-full text-[11px] font-medium cursor-pointer transition-colors"
                  style={{
                    backgroundColor: active
                      ? "var(--md-sys-color-secondary-container)"
                      : "transparent",
                    color: active
                      ? "var(--md-sys-color-on-secondary-container)"
                      : "var(--md-sys-color-on-surface-variant)",
                  }}
                >
                  {opt === "size" ? "Size" : "Date"}
                </button>
              );
            })}
          </div>
        )}
      </div>

      {/* Body */}
      <div
        className="flex-1 min-h-0 overflow-y-auto px-4 pb-6 pt-3 space-y-1.5"
        style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
      >
        {!hasScan ? (
          <div className="pt-12 px-4 flex flex-col items-center text-center gap-3">
            <div
              className="w-12 h-12 rounded-2xl flex items-center justify-center"
              style={{
                backgroundColor: "var(--md-sys-color-primary-container)",
                color: "var(--md-sys-color-on-primary-container)",
              }}
            >
              <FolderSearch size={22} />
            </div>
            <div className="space-y-1 max-w-xs">
              <div className="text-sm font-semibold">Scan required for {meta?.label}</div>
              <p
                className="text-xs leading-relaxed"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                Run a quick shared storage scan to browse and manage files in this category.
              </p>
            </div>
            <SquircleButton
              variant="filled"
              size="md"
              icon={<FolderSearch size={16} />}
              onClick={() => {
                onClose();
                onStartScan();
              }}
            >
              Scan Shared Storage
            </SquircleButton>
          </div>
        ) : shown.length === 0 ? (
          <div className="pt-12 text-center space-y-1">
            <div className="text-sm font-medium">No files in {meta?.label}</div>
            <p
              className="text-xs"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Nothing matched this category in your latest scan.
            </p>
          </div>
        ) : (
          <>
            {shown.map((item) => (
              <button
                key={item.path}
                type="button"
                onClick={() => setSelected(item)}
                className="w-full rounded-2xl px-2.5 py-2 flex items-center gap-2.5 text-left cursor-pointer active:scale-[0.99] transition-transform"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
              >
                <AndroidFileThumb
                  path={item.path}
                  name={item.name}
                  extension={item.extension}
                  size={40}
                />
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="text-xs font-medium whitespace-nowrap overflow-hidden">
                    {middleTruncate(item.name, 28)}
                  </div>
                  <div className="flex items-center gap-1.5 min-w-0">
                    <span
                      className="text-[10px] px-1.5 py-0.5 rounded-full whitespace-nowrap overflow-hidden max-w-[150px]"
                      style={{
                        backgroundColor: "var(--md-sys-color-surface-container-highest)",
                        color: "var(--md-sys-color-on-surface-variant)",
                      }}
                    >
                      {middleTruncate(item.parentFolder, 22)}
                    </span>
                    {item.mtimeEpochMs > 0 && (
                      <span
                        className="text-[10px] shrink-0"
                        style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                      >
                        {formatRelativeTime(item.mtimeEpochMs)}
                      </span>
                    )}
                  </div>
                </div>
                <span className="text-[11px] font-semibold tabular-nums shrink-0">
                  {formatBytesDecimalOrIec(item.sizeBytes)}
                </span>
              </button>
            ))}

            {remaining > 0 && (
              <button
                type="button"
                onClick={() => setVisibleLimit((n) => n + PAGE_SIZE)}
                className="w-full h-10 mt-2 rounded-full text-xs font-medium cursor-pointer"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container-high)",
                  color: "var(--md-sys-color-primary)",
                }}
              >
                Show {Math.min(PAGE_SIZE, remaining)} more ({remaining} remaining)
              </button>
            )}
          </>
        )}
      </div>

      <AndroidFileActionSheet
        file={selected}
        onClose={() => setSelected(null)}
        onRevealInAnalyzer={(path) => {
          onClose();
          onRevealInAnalyzer(path);
        }}
        onDeleted={onFileDeleted}
        onNotify={onNotify}
      />
    </div>,
    document.body,
  );
}

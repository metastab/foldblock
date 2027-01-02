import { ArrowLeft, FolderSearch, Search, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { SquircleButton } from "../components/m3/SquircleButton";
import {
  type AndroidIndexedFile,
  filterIndexedFiles,
} from "./androidCategories";
import {
  type AndroidActionableFile,
  AndroidFileActionSheet,
} from "./AndroidFileActionSheet";
import { formatBytesDecimalOrIec, middleTruncate } from "./androidHelpers";
import { AndroidFileThumb } from "./AndroidMediaIcon";

interface AndroidSearchOverlayProps {
  open: boolean;
  hasScan: boolean;
  allFiles: AndroidIndexedFile[];
  onClose: () => void;
  onStartScan: () => void;
  onRevealInAnalyzer: (path: string) => void;
  onFileDeleted: (path: string) => void;
  onNotify: (kind: "success" | "error", text: string) => void;
  onRegisterBackHandler?: (fn: (() => boolean) | null) => void;
}

export function AndroidSearchOverlay({
  open,
  hasScan,
  allFiles,
  onClose,
  onStartScan,
  onRevealInAnalyzer,
  onFileDeleted,
  onNotify,
  onRegisterBackHandler,
}: AndroidSearchOverlayProps) {
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<AndroidActionableFile | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!open) {
      setSelected(null);
      return;
    }
    const timer = window.setTimeout(() => {
      inputRef.current?.focus();
    }, 60);
    return () => window.clearTimeout(timer);
  }, [open]);

  useEffect(() => {
    if (!onRegisterBackHandler) return;
    if (!open) {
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
  }, [onClose, onRegisterBackHandler, open, selected]);

  const { matches, totalMatches } = useMemo(
    () => filterIndexedFiles(allFiles, query, 120),
    [allFiles, query],
  );

  if (!open || typeof document === "undefined") return null;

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
      aria-label="Search files"
    >
      {/* Focused Search Header */}
      <div className="shrink-0 px-3 pb-2.5 flex items-center gap-2">
        <div
          className="flex-1 h-12 rounded-full px-2 flex items-center gap-2 shadow-sm"
          style={{
            backgroundColor: "var(--md-sys-color-surface-container-high)",
          }}
        >
          <button
            type="button"
            onClick={onClose}
            aria-label="Close search"
            className="w-9 h-9 rounded-full flex items-center justify-center shrink-0 cursor-pointer active:scale-95 transition-transform"
          >
            <ArrowLeft size={19} />
          </button>
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search files or extensions..."
            enterKeyHint="search"
            autoComplete="off"
            autoCorrect="off"
            spellCheck={false}
            className="flex-1 min-w-0 bg-transparent text-sm focus:outline-none placeholder:opacity-65"
            style={{ color: "var(--md-sys-color-on-surface)" }}
          />
          {query ? (
            <button
              type="button"
              onClick={() => setQuery("")}
              aria-label="Clear search"
              className="w-9 h-9 rounded-full flex items-center justify-center shrink-0 cursor-pointer"
            >
              <X size={17} />
            </button>
          ) : (
            <span
              className="w-9 h-9 flex items-center justify-center shrink-0 opacity-60"
              aria-hidden="true"
            >
              <Search size={17} />
            </span>
          )}
        </div>
      </div>

      {/* Results Body */}
      <div
        className="flex-1 min-h-0 overflow-y-auto px-4 pb-6 pt-2 space-y-2"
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
              <div className="text-sm font-semibold">No scan index yet</div>
              <p
                className="text-xs leading-relaxed"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                Scan shared storage once to search filenames and extensions instantaneously.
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
        ) : matches.length === 0 ? (
          <div className="pt-12 text-center space-y-1">
            <div className="text-sm font-medium">No matching files</div>
            <p
              className="text-xs"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              No scanned files matched &ldquo;{query.trim()}&rdquo;.
            </p>
          </div>
        ) : (
          <>
            <div
              className="text-[11px] px-1 tabular-nums flex items-center justify-between"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              <span>
                {query.trim()
                  ? `${totalMatches.toLocaleString()} match${totalMatches === 1 ? "" : "es"}`
                  : "Recently modified"}
              </span>
              {totalMatches > matches.length && (
                <span>Showing top {matches.length}</span>
              )}
            </div>

            <div className="space-y-1.5">
              {matches.map((item) => (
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
                      {middleTruncate(item.name, 30)}
                    </div>
                    <div className="flex items-center gap-1.5 min-w-0">
                      <span
                        className="text-[10px] px-1.5 py-0.5 rounded-full whitespace-nowrap overflow-hidden max-w-[190px]"
                        style={{
                          backgroundColor: "var(--md-sys-color-surface-container-highest)",
                          color: "var(--md-sys-color-on-surface-variant)",
                        }}
                      >
                        {middleTruncate(item.parentFolder, 28)}
                      </span>
                    </div>
                  </div>
                  <span className="text-[11px] font-semibold tabular-nums shrink-0">
                    {formatBytesDecimalOrIec(item.sizeBytes)}
                  </span>
                </button>
              ))}
            </div>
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

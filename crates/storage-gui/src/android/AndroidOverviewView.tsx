import {
  Clock,
  FolderSearch,
  LayoutGrid,
  RefreshCw,
  Usb,
} from "lucide-react";
import { useEffect, useState } from "react";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import {
  type AndroidCategoryEntry,
  type AndroidCategoryId,
  computeMarketedStorage,
  formatMarketedTier,
} from "./androidCategories";
import { AndroidCategoriesTreemap } from "./AndroidCategoriesTreemap";
import {
  type AndroidActionableFile,
  AndroidFileActionSheet,
} from "./AndroidFileActionSheet";
import {
  formatBytesDecimalOrIec,
  middleTruncate,
  type AndroidRecentFile,
  type AndroidStorageSummary,
} from "./androidHelpers";
import { AndroidFileThumb } from "./AndroidMediaIcon";

interface AndroidOverviewViewProps {
  summary: AndroidStorageSummary | null;
  loading: boolean;
  bgSyncing?: boolean;
  hasScan: boolean;
  scannedBytes: number;
  recentFiles: AndroidRecentFile[];
  categoryEntries: AndroidCategoryEntry[];
  onRefreshSummary: () => void;
  onOpenAnalyzer: () => void;
  onScanSharedStorage: () => void;
  onSelectCategory: (id: AndroidCategoryId) => void;
  onRevealInAnalyzer: (path: string) => void;
  onFileDeleted: (path: string) => void;
  onNotify: (kind: "success" | "error", text: string) => void;
  onRegisterBackHandler?: (fn: (() => boolean) | null) => void;
}

export function AndroidOverviewView({
  summary,
  loading,
  bgSyncing = false,
  hasScan,
  scannedBytes,
  recentFiles,
  categoryEntries,
  onRefreshSummary,
  onOpenAnalyzer,
  onScanSharedStorage,
  onSelectCategory,
  onRevealInAnalyzer,
  onFileDeleted,
  onNotify,
  onRegisterBackHandler,
}: AndroidOverviewViewProps) {
  const [selectedRecent, setSelectedRecent] = useState<AndroidActionableFile | null>(null);

  useEffect(() => {
    if (!onRegisterBackHandler) return;
    if (!selectedRecent) {
      onRegisterBackHandler(null);
      return;
    }
    onRegisterBackHandler(() => {
      setSelectedRecent(null);
      return true;
    });
    return () => onRegisterBackHandler(null);
  }, [onRegisterBackHandler, selectedRecent]);

  if (loading && !summary) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center gap-3 p-6">
        <MorphingLoader size={48} label="Reading storage summary" />
        <p className="text-xs" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
          Querying Android storage volumes...
        </p>
      </div>
    );
  }

  const reportedTotal = summary?.totalBytes ?? 0;
  const reportedUsed = summary?.usedBytes ?? 0;
  const reportedFree = summary?.freeBytes ?? Math.max(0, reportedTotal - reportedUsed);
  const storage = computeMarketedStorage(
    reportedTotal,
    reportedUsed,
    reportedFree,
    scannedBytes,
    hasScan,
  );

  const visibleRecent = recentFiles.slice(0, 20);
  const isSyncing = loading || bgSyncing;

  return (
    <div
      className="flex-1 min-h-0 overflow-y-auto px-4 pt-2.5 space-y-5"
      style={{ paddingBottom: "max(1.5rem, env(safe-area-inset-bottom))" }}
    >
      {/* Marketed Flash-Tier Storage Summary Card (clickable → Analyzer) */}
      <section
        role="button"
        tabIndex={0}
        onClick={onOpenAnalyzer}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            onOpenAnalyzer();
          }
        }}
        aria-label="Internal Storage summary. Tap to open Analyzer."
        className="rounded-[24px] p-5 space-y-4 cursor-pointer active:scale-[0.99] transition-transform"
        style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
      >
        <div className="flex items-start justify-between gap-3">
          <div className="min-w-0">
            <div
              className="text-xs font-medium"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Internal Storage
            </div>
            <div className="mt-1 flex items-baseline gap-1.5 flex-wrap">
              <span className="text-2xl font-semibold tabular-nums tracking-tight">
                {formatBytesDecimalOrIec(storage.displayedUsed)}
              </span>
              <span
                className="text-xs tabular-nums"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                used of {storage.marketedTotal > 0 ? formatMarketedTier(storage.marketedTotal) : "—"}
              </span>
            </div>
          </div>

          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onRefreshSummary();
            }}
            disabled={loading}
            aria-label={isSyncing ? "Syncing storage" : "Refresh storage summary"}
            className="w-9 h-9 rounded-full flex items-center justify-center shrink-0 cursor-pointer active:scale-95 transition-transform disabled:opacity-75"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            {isSyncing ? (
              <MorphingLoader size={20} label="Syncing storage" />
            ) : (
              <RefreshCw size={15} />
            )}
          </button>
        </div>

        {/* Sharp-Quad Solid Segmented Storage Bar */}
        <div className="space-y-2">
          <div
            className="h-3.5 w-full overflow-hidden flex gap-[2px]"
            style={{
              borderRadius: "0px",
              backgroundColor: "var(--md-sys-color-surface-container-highest)",
            }}
            aria-label="Storage breakdown bar"
          >
            {hasScan && storage.scannedPct > 0 && (
              <div
                className="h-full transition-all duration-500"
                style={{
                  borderRadius: "0px",
                  width: `${Math.max(2, storage.scannedPct)}%`,
                  backgroundColor: "#3D6FB8",
                }}
              />
            )}
            {storage.restrictedPct > 0 && (
              <div
                className="h-full transition-all duration-500"
                style={{
                  borderRadius: "0px",
                  width: `${Math.max(2, storage.restrictedPct)}%`,
                  backgroundColor: "#7E568E",
                }}
              />
            )}
          </div>
          <div
            className="flex items-center justify-between text-[11px] tabular-nums"
            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
          >
            <span>{storage.marketedTotal > 0 ? `${storage.usedPctRounded}% used` : "—"}</span>
            <span>{formatBytesDecimalOrIec(storage.freeBytes)} free</span>
          </div>
        </div>

        {/* Solid Sharp Square Legend Swatches */}
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2 pt-0.5 text-[11.5px]">
          <div className="flex items-center gap-1.5 min-w-0">
            <span
              className="w-2.5 h-2.5 shrink-0"
              style={{ borderRadius: "0px", backgroundColor: "#3D6FB8" }}
            />
            <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>Scanned</span>
            <span className="font-semibold tabular-nums">
              {hasScan ? formatBytesDecimalOrIec(storage.scannedPublic) : "—"}
            </span>
          </div>

          <div className="flex items-center gap-1.5 min-w-0">
            <span
              className="w-2.5 h-2.5 shrink-0"
              style={{ borderRadius: "0px", backgroundColor: "#7E568E" }}
            />
            <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              Restricted / System / App
            </span>
            <span className="font-semibold tabular-nums">
              {formatBytesDecimalOrIec(storage.restrictedBytes)}
            </span>
          </div>

          <div className="flex items-center gap-1.5 min-w-0">
            <span
              className="w-2.5 h-2.5 shrink-0"
              style={{
                borderRadius: "0px",
                backgroundColor: "var(--md-sys-color-surface-container-highest)",
                border: "1px solid var(--md-sys-color-outline)",
              }}
            />
            <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>Free</span>
            <span className="font-semibold tabular-nums">
              {formatBytesDecimalOrIec(storage.freeBytes)}
            </span>
          </div>
        </div>
      </section>

      {/* Horizontal Square Recent Carousel */}
      <section className="space-y-2.5">
        <div className="flex items-center justify-between gap-2 px-1">
          <div className="flex items-center gap-2">
            <Clock size={16} style={{ color: "var(--md-sys-color-primary)" }} />
            <h2 className="text-sm font-semibold tracking-tight">Recent</h2>
          </div>
          {visibleRecent.length > 0 && (
            <span
              className="text-[11px] tabular-nums"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              {visibleRecent.length} items
            </span>
          )}
        </div>

        {visibleRecent.length === 0 ? (
          <button
            type="button"
            onClick={onScanSharedStorage}
            className="w-full rounded-[22px] p-4 flex items-center gap-3 text-left cursor-pointer active:scale-[0.99] transition-transform"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
          >
            <div
              className="w-10 h-10 shrink-0 flex items-center justify-center"
              style={{
                borderRadius: "0px",
                backgroundColor: "var(--md-sys-color-primary-container)",
                color: "var(--md-sys-color-on-primary-container)",
              }}
            >
              <FolderSearch size={18} />
            </div>
            <div className="min-w-0 flex-1">
              <div className="text-xs font-semibold">
                {hasScan ? "No recent files found" : "Tap to index recent files"}
              </div>
              <div
                className="text-[11px]"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                {hasScan
                  ? "Dotfiles, caches, and temporary items are filtered out."
                  : "Pulls recent photos and files immediately from Android MediaStore."}
              </div>
            </div>
          </button>
        ) : (
          <div
            data-horizontal-scroll="true"
            data-recent-carousel="true"
            className="-mx-4 px-4 flex gap-[9px] overflow-x-auto pb-1"
            style={{
              WebkitOverflowScrolling: "touch",
            }}
          >
            {visibleRecent.map((file) => (
              <button
                key={file.path}
                type="button"
                onClick={() => setSelectedRecent(file)}
                className="relative overflow-hidden text-left cursor-pointer active:scale-[0.97] transition-transform shrink-0"
                style={{
                  flex: "0 0 30vw",
                  width: "30vw",
                  aspectRatio: "1 / 1",
                  borderRadius: "0px",
                  backgroundColor: "var(--md-sys-color-surface-container)",
                }}
              >
                <AndroidFileThumb
                  path={file.path}
                  name={file.name}
                  extension={file.extension}
                  fill
                />
                <div
                  className="absolute inset-x-0 bottom-0 px-2 pt-5 pb-1.5"
                  style={{
                    background:
                      "linear-gradient(to top, rgba(12,14,18,0.94) 0%, rgba(12,14,18,0.68) 55%, rgba(12,14,18,0) 100%)",
                  }}
                >
                  <div className="text-[10px] font-medium text-white whitespace-nowrap overflow-hidden leading-tight">
                    {middleTruncate(file.name, 16)}
                  </div>
                  <div
                    className="text-[9.5px] tabular-nums leading-tight"
                    style={{ color: "rgba(226,232,240,0.84)" }}
                  >
                    {formatBytesDecimalOrIec(file.sizeBytes)}
                  </div>
                </div>
              </button>
            ))}
          </div>
        )}
      </section>

      {/* Clamped-Scale 6-Category Pure-Quad Treemap */}
      <section className="space-y-2.5">
        <div className="flex items-center justify-between gap-2 px-1">
          <div className="flex items-center gap-2">
            <LayoutGrid size={16} style={{ color: "var(--md-sys-color-primary)" }} />
            <h2 className="text-sm font-semibold tracking-tight">Categories</h2>
          </div>
          <span
            className="text-[10.5px]"
            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
          >
            Tap a category to browse
          </span>
        </div>

        <div
          className="overflow-hidden"
          style={{
            borderRadius: "0px",
            border: "1px solid var(--md-sys-color-outline-variant)",
          }}
        >
          <AndroidCategoriesTreemap
            entries={categoryEntries}
            onSelectCategory={onSelectCategory}
          />
        </div>
      </section>

      {/* Read-only External Storage Detection Cards (only when detected) */}
      {summary?.externalVolumes && summary.externalVolumes.length > 0 && (
        <section className="space-y-2.5">
          {summary.externalVolumes.map((vol, idx) => (
            <div
              key={`${vol.name}-${idx}`}
              className="rounded-[24px] p-4 flex items-start gap-3"
              style={{
                backgroundColor: "var(--md-sys-color-surface-container-low)",
                border: "1px solid var(--md-sys-color-outline-variant)",
              }}
            >
              <div
                className="w-10 h-10 rounded-2xl shrink-0 flex items-center justify-center"
                style={{
                  backgroundColor: "var(--md-sys-color-secondary-container)",
                  color: "var(--md-sys-color-on-secondary-container)",
                }}
              >
                <Usb size={18} />
              </div>
              <div className="min-w-0 flex-1 space-y-1">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-sm font-semibold truncate">
                    External storage detected
                  </span>
                  <span
                    className="px-2 py-0.5 rounded-full text-[10px] font-medium shrink-0"
                    style={{
                      backgroundColor: "var(--md-sys-color-surface-container-highest)",
                      color: "var(--md-sys-color-on-surface-variant)",
                    }}
                  >
                    Scanning not supported in v1
                  </span>
                </div>
                <div
                  className="text-xs truncate"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  {vol.name}
                  {vol.totalBytes !== null && vol.totalBytes > 0
                    ? ` · ${formatBytesDecimalOrIec(vol.totalBytes)} total`
                    : ""}
                  {vol.freeBytes !== null && vol.freeBytes >= 0
                    ? ` · ${formatBytesDecimalOrIec(vol.freeBytes)} free`
                    : ""}
                </div>
              </div>
            </div>
          ))}
        </section>
      )}

      <AndroidFileActionSheet
        file={selectedRecent}
        onClose={() => setSelectedRecent(null)}
        onRevealInAnalyzer={onRevealInAnalyzer}
        onDeleted={onFileDeleted}
        onNotify={onNotify}
      />
    </div>
  );
}

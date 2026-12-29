import {
  Clock,
  ExternalLink,
  FolderSearch,
  HardDrive,
  Info,
  Share2,
  ShieldAlert,
  Trash2,
  Usb,
  X,
} from "lucide-react";
import { useState } from "react";
import { api } from "../api/tauri";
import type { ScanReport } from "../api/types";
import { ConfirmModal } from "../components/common/UiPrimitives";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";
import { formatRelativeTime } from "./androidFileTypes";
import {
  formatBytesDecimalOrIec,
  formatCalmDeleteError,
  isProtectedAndroidPath,
  type AndroidRecentFile,
  type AndroidStorageSummary,
} from "./androidHelpers";
import { AndroidFileThumb } from "./AndroidMediaIcon";

interface AndroidOverviewViewProps {
  summary: AndroidStorageSummary | null;
  loading: boolean;
  lastReport: ScanReport | null;
  recentFiles: AndroidRecentFile[];
  onScanSharedStorage: () => void;
  onRevealInAnalyzer: (path: string) => void;
  onRecentDeleted: (path: string) => void;
  onNotify: (kind: "success" | "error", text: string) => void;
}

export function AndroidOverviewView({
  summary,
  loading,
  lastReport,
  recentFiles,
  onScanSharedStorage,
  onRevealInAnalyzer,
  onRecentDeleted,
  onNotify,
}: AndroidOverviewViewProps) {
  const [showAllRecent, setShowAllRecent] = useState(false);
  const [selectedRecent, setSelectedRecent] = useState<AndroidRecentFile | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<AndroidRecentFile | null>(null);
  const [deleting, setDeleting] = useState(false);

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

  const totalBytes = summary?.totalBytes ?? lastReport?.fs_total_bytes ?? 0;
  const usedBytes = summary?.usedBytes ?? lastReport?.fs_used_bytes ?? 0;
  const freeBytes = summary?.freeBytes ?? Math.max(0, totalBytes - usedBytes);
  const scannedBytes = lastReport?.total_scanned_bytes ?? 0;
  const hasScan = lastReport !== null;
  const gapBytes = hasScan ? Math.max(0, usedBytes - scannedBytes) : usedBytes;

  const scannedPct = totalBytes > 0 && hasScan ? Math.min(100, (scannedBytes / totalBytes) * 100) : 0;
  const gapPct = totalBytes > 0 ? Math.min(100 - scannedPct, (gapBytes / totalBytes) * 100) : 0;
  const freePct = totalBytes > 0 ? Math.max(0, 100 - scannedPct - gapPct) : 0;

  const visibleRecent = showAllRecent ? recentFiles : recentFiles.slice(0, 5);

  const handleOpenRecent = async (file: AndroidRecentFile) => {
    try {
      await api.androidOpenFile(file.path);
      setSelectedRecent(null);
    } catch (err) {
      onNotify("error", `Could not open file: ${String(err)}`);
    }
  };

  const handleShareRecent = async (file: AndroidRecentFile) => {
    try {
      await api.androidShareFile(file.path);
      setSelectedRecent(null);
    } catch (err) {
      onNotify("error", `Could not share file: ${String(err)}`);
    }
  };

  const handleConfirmDelete = async () => {
    if (!confirmDelete) return;
    setDeleting(true);
    try {
      const res = await api.androidDeletePaths([confirmDelete.path]);
      if (res.deletedCount > 0) {
        onRecentDeleted(confirmDelete.path);
        onNotify("success", `Deleted "${confirmDelete.name}"`);
      } else {
        onNotify("error", res.failures[0]?.reason ?? "Could not delete file.");
      }
      setConfirmDelete(null);
      setSelectedRecent(null);
    } catch (err) {
      setConfirmDelete(null);
      onNotify("error", formatCalmDeleteError(err));
    } finally {
      setDeleting(false);
    }
  };

  return (
    <div className="flex-1 min-h-0 overflow-y-auto px-4 pt-2 pb-6 space-y-4">
      {/* Passive Non-Blocking Root / Restricted Notice */}
      <div
        className="rounded-2xl px-3.5 py-2.5 flex items-center gap-2 text-[11.5px]"
        style={{
          backgroundColor: "var(--md-sys-color-surface-container-low)",
          color: "var(--md-sys-color-on-surface-variant)",
          border: "1px solid var(--md-sys-color-outline-variant)",
        }}
      >
        <Info size={14} className="shrink-0" style={{ color: "var(--md-sys-color-primary)" }} />
        <span>Public storage only · Android/data &amp; system files require root</span>
      </div>

      {/* Honest Storage Breakdown Card */}
      <section
        className="rounded-[26px] p-5 space-y-4"
        style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
      >
        <div className="flex items-start justify-between gap-3">
          <div>
            <div
              className="text-xs font-medium"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Internal Shared Storage
            </div>
            <div className="mt-1 flex items-baseline gap-2">
              <span className="text-2xl font-semibold tabular-nums tracking-tight">
                {formatBytesDecimalOrIec(usedBytes)}
              </span>
              <span
                className="text-xs tabular-nums"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                used of {formatBytesDecimalOrIec(totalBytes)}
              </span>
            </div>
          </div>
          <div
            className="w-10 h-10 rounded-2xl flex items-center justify-center shrink-0"
            style={{
              backgroundColor: "var(--md-sys-color-primary-container)",
              color: "var(--md-sys-color-on-primary-container)",
            }}
          >
            <HardDrive size={19} />
          </div>
        </div>

        {/* Stacked / Segmented M3 Storage Bar */}
        <div className="space-y-2">
          <div
            className="h-4 w-full rounded-full overflow-hidden flex gap-0.5 p-0.5"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-highest)" }}
            aria-label="Storage breakdown bar"
          >
            {hasScan && scannedPct > 0 && (
              <div
                className="h-full rounded-full transition-all duration-500"
                style={{
                  width: `${Math.max(2, scannedPct)}%`,
                  backgroundColor: "var(--md-sys-color-primary)",
                }}
              />
            )}
            {gapPct > 0 && (
              <div
                className="h-full rounded-full transition-all duration-500"
                style={{
                  width: `${Math.max(2, gapPct)}%`,
                  backgroundColor: "var(--md-sys-color-tertiary)",
                  opacity: hasScan ? 0.85 : 0.45,
                }}
              />
            )}
          </div>
          <div
            className="flex items-center justify-between text-[11px] tabular-nums"
            style={{ color: "var(--md-sys-color-on-surface-variant)" }}
          >
            <span>{totalBytes > 0 ? `${Math.round(100 - freePct)}% used` : "—"}</span>
            <span>{formatBytesDecimalOrIec(freeBytes)} free</span>
          </div>
        </div>

        {/* Three-row Honest Breakdown */}
        <div className="grid grid-cols-1 gap-2.5 pt-1">
          <div
            className="rounded-2xl px-3.5 py-2.5 flex items-center justify-between"
            style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
          >
            <span className="flex items-center gap-2 text-xs font-medium">
              <span
                className="w-2.5 h-2.5 rounded-full shrink-0"
                style={{ backgroundColor: "var(--md-sys-color-primary)" }}
              />
              Scanned (Public Storage)
            </span>
            <span className="text-xs font-semibold tabular-nums">
              {hasScan ? formatBytesDecimalOrIec(scannedBytes) : "Not scanned yet"}
            </span>
          </div>

          <div
            className="rounded-2xl px-3.5 py-2.5 flex items-center justify-between"
            style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
          >
            <span className="flex items-center gap-2 text-xs font-medium">
              <span
                className="w-2.5 h-2.5 rounded-full shrink-0"
                style={{ backgroundColor: "var(--md-sys-color-tertiary)" }}
              />
              Apps / System / Restricted
            </span>
            <span className="text-xs font-semibold tabular-nums">
              {hasScan ? `~${formatBytesDecimalOrIec(gapBytes)}` : formatBytesDecimalOrIec(usedBytes)}
            </span>
          </div>

          <div
            className="rounded-2xl px-3.5 py-2.5 flex items-center justify-between"
            style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
          >
            <span className="flex items-center gap-2 text-xs font-medium">
              <span
                className="w-2.5 h-2.5 rounded-full shrink-0"
                style={{ backgroundColor: "var(--md-sys-color-outline)" }}
              />
              Free (Available)
            </span>
            <span className="text-xs font-semibold tabular-nums">
              {formatBytesDecimalOrIec(freeBytes)}
            </span>
          </div>
        </div>

        <SquircleButton
          variant="filled"
          size="lg"
          onClick={onScanSharedStorage}
          icon={<FolderSearch size={18} />}
          className="w-full justify-center"
        >
          {hasScan ? "Open Shared Storage Analyzer" : "Scan Shared Storage"}
        </SquircleButton>
      </section>

      {/* Recent Files Section (populated from existing scan index) */}
      {recentFiles.length > 0 && (
        <section
          className="rounded-[26px] p-4 space-y-2.5"
          style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
        >
          <div className="flex items-center justify-between gap-2 px-1">
            <div className="flex items-center gap-2">
              <Clock size={16} style={{ color: "var(--md-sys-color-primary)" }} />
              <h2 className="text-sm font-semibold">Recent</h2>
            </div>
            {recentFiles.length > 5 && (
              <button
                type="button"
                onClick={() => setShowAllRecent((v) => !v)}
                className="text-xs font-medium cursor-pointer"
                style={{ color: "var(--md-sys-color-primary)" }}
              >
                {showAllRecent ? "Show less" : `View all (${recentFiles.length})`}
              </button>
            )}
          </div>

          <div className="space-y-1.5">
            {visibleRecent.map((file) => (
              <button
                key={file.path}
                type="button"
                onClick={() => setSelectedRecent(file)}
                className="w-full rounded-2xl px-2.5 py-2 flex items-center gap-2.5 text-left cursor-pointer active:scale-[0.99] transition-transform"
                style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
              >
                <AndroidFileThumb
                  path={file.path}
                  name={file.name}
                  extension={file.extension}
                  size={38}
                />
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="text-xs font-medium truncate">{file.name}</div>
                  <div className="flex items-center gap-1.5 min-w-0">
                    <span
                      className="text-[10px] px-1.5 py-0.5 rounded-full truncate max-w-[140px]"
                      style={{
                        backgroundColor: "var(--md-sys-color-surface-container-highest)",
                        color: "var(--md-sys-color-on-surface-variant)",
                      }}
                    >
                      {file.parentFolder}
                    </span>
                    <span
                      className="text-[10px] shrink-0"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      {formatRelativeTime(file.modifiedEpochMs)}
                    </span>
                  </div>
                </div>
                <span className="text-[11px] font-semibold tabular-nums shrink-0">
                  {formatBytesDecimalOrIec(file.sizeBytes)}
                </span>
              </button>
            ))}
          </div>
        </section>
      )}

      {/* Last scan quick telemetry */}
      {lastReport && (
        <section className="grid grid-cols-2 gap-3">
          <div
            className="rounded-[22px] p-4"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
          >
            <div
              className="text-[11px]"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Public files scanned
            </div>
            <div className="mt-1 text-lg font-semibold tabular-nums">
              {lastReport.tree.file_count.toLocaleString()}
            </div>
            <div
              className="text-[11px]"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              {lastReport.tree.dir_count.toLocaleString()} folders
            </div>
          </div>

          <div
            className="rounded-[22px] p-4"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
          >
            <div
              className="text-[11px] flex items-center gap-1"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              <ShieldAlert size={12} />
              Restricted skipped
            </div>
            <div className="mt-1 text-lg font-semibold tabular-nums">
              {lastReport.skipped_count}
            </div>
            <div
              className="text-[11px]"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              No root required
            </div>
          </div>
        </section>
      )}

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
                <div className="text-xs truncate" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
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

      {/* Recent File Action Bottom Sheet */}
      {selectedRecent && (
        <div
          className="fixed inset-0 z-50 flex items-end justify-center"
          style={{ backgroundColor: "rgba(0,0,0,0.52)" }}
          onClick={() => setSelectedRecent(null)}
        >
          <div
            className="w-full max-w-lg rounded-t-[28px] p-5 space-y-4 shadow-2xl"
            style={{
              backgroundColor: "var(--md-sys-color-surface-container-low)",
              paddingBottom: "max(1.5rem, env(safe-area-inset-bottom))",
            }}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-center gap-3 min-w-0">
                <AndroidFileThumb
                  path={selectedRecent.path}
                  name={selectedRecent.name}
                  extension={selectedRecent.extension}
                  size={42}
                />
                <div className="min-w-0">
                  <div className="text-sm font-semibold truncate">{selectedRecent.name}</div>
                  <div
                    className="text-[11px] truncate"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    {selectedRecent.parentFolder} ·{" "}
                    {formatBytesDecimalOrIec(selectedRecent.sizeBytes)}
                  </div>
                </div>
              </div>
              <button
                type="button"
                aria-label="Close actions"
                onClick={() => setSelectedRecent(null)}
                className="w-8 h-8 rounded-full shrink-0 flex items-center justify-center cursor-pointer"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
              >
                <X size={15} />
              </button>
            </div>

            <div className="grid grid-cols-1 gap-2">
              <button
                type="button"
                onClick={() => void handleOpenRecent(selectedRecent)}
                className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer"
                style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
              >
                <ExternalLink size={17} />
                <span>Open</span>
              </button>
              <button
                type="button"
                onClick={() => void handleShareRecent(selectedRecent)}
                className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer"
                style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
              >
                <Share2 size={17} />
                <span>Share</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  const target = selectedRecent.path;
                  setSelectedRecent(null);
                  onRevealInAnalyzer(target);
                }}
                className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer"
                style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
              >
                <FolderSearch size={17} />
                <span>Reveal in Analyzer</span>
              </button>
              {!isProtectedAndroidPath(selectedRecent.path) && (
                <button
                  type="button"
                  onClick={() => setConfirmDelete(selectedRecent)}
                  className="h-12 px-4 rounded-2xl flex items-center gap-3 text-sm font-medium cursor-pointer"
                  style={{
                    backgroundColor: "var(--md-sys-color-error-container)",
                    color: "var(--md-sys-color-on-error-container)",
                  }}
                >
                  <Trash2 size={17} />
                  <span>Delete</span>
                </button>
              )}
            </div>
          </div>
        </div>
      )}

      <ConfirmModal
        open={confirmDelete !== null}
        title="Delete File?"
        description={
          confirmDelete
            ? `Permanently delete "${confirmDelete.name}" from shared storage?`
            : ""
        }
        paths={confirmDelete ? [confirmDelete.path] : []}
        confirmLabel="Delete"
        danger
        busy={deleting}
        onCancel={() => setConfirmDelete(null)}
        onConfirm={() => void handleConfirmDelete()}
      />
    </div>
  );
}

import { FolderSearch, HardDrive, Info, ShieldAlert, Usb } from "lucide-react";
import type { ScanReport } from "../api/types";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";
import {
  formatBytesDecimalOrIec,
  type AndroidStorageSummary,
} from "./androidHelpers";

interface AndroidOverviewViewProps {
  summary: AndroidStorageSummary | null;
  loading: boolean;
  lastReport: ScanReport | null;
  onScanSharedStorage: () => void;
}

export function AndroidOverviewView({
  summary,
  loading,
  lastReport,
  onScanSharedStorage,
}: AndroidOverviewViewProps) {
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
    </div>
  );
}

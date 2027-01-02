import { Check, Copy, Search, ShieldCheck, StopCircle } from "lucide-react";
import { useState } from "react";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";
import {
  ANDROID_PRIMARY_ROOT,
  type AndroidDuplicateReport,
  formatBytesDecimalOrIec,
  middleTruncate,
} from "./androidHelpers";

const THRESHOLD_OPTIONS = [
  { label: "50 KB", bytes: 50 * 1024 },
  { label: "250 KB", bytes: 250 * 1024 },
  { label: "1 MB", bytes: 1024 * 1024 },
] as const;

interface AndroidDuplicatesSectionProps {
  report: AndroidDuplicateReport | null;
  scanning: boolean;
  minSizeBytes: number;
  selectedPaths: Set<string>;
  keepByHash: Record<string, string>;
  onChangeMinSize: (bytes: number) => void;
  onScan: () => void;
  onCancel: () => void;
  onSelectKeep: (hash: string, path: string) => void;
  onTogglePath: (path: string) => void;
}

function shortStoragePath(fullPath: string): string {
  if (fullPath.startsWith(`${ANDROID_PRIMARY_ROOT}/`)) {
    return fullPath.slice(ANDROID_PRIMARY_ROOT.length + 1);
  }
  return fullPath;
}

export function AndroidDuplicatesSection({
  report,
  scanning,
  minSizeBytes,
  selectedPaths,
  keepByHash,
  onChangeMinSize,
  onScan,
  onCancel,
  onSelectKeep,
  onTogglePath,
}: AndroidDuplicatesSectionProps) {
  const [expandedGroups, setExpandedGroups] = useState<Set<string>>(new Set());

  const toggleExpanded = (hash: string) => {
    setExpandedGroups((prev) => {
      const next = new Set(prev);
      if (next.has(hash)) next.delete(hash);
      else next.add(hash);
      return next;
    });
  };

  return (
    <section
      className="rounded-[26px] p-4 space-y-3"
      style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
    >
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0 space-y-0.5">
          <div className="flex items-center gap-2">
            <Copy size={16} style={{ color: "var(--md-sys-color-primary)" }} />
            <h2 className="text-sm font-semibold">Exact Duplicates</h2>
          </div>
          <p className="text-[11px] leading-snug" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
            3-tier BLAKE3 check (size → 24 KB sample → full hash). Originals are marked Keep.
          </p>
        </div>

        {report && !scanning && report.totalReclaimableBytes > 0 && (
          <span
            className="text-xs font-semibold tabular-nums shrink-0 px-2.5 py-1 rounded-full"
            style={{
              backgroundColor: "var(--md-sys-color-primary-container)",
              color: "var(--md-sys-color-on-primary-container)",
            }}
          >
            {formatBytesDecimalOrIec(report.totalReclaimableBytes)}
          </span>
        )}
      </div>

      <div className="flex items-center gap-1.5 flex-wrap">
        <span className="text-[11px] mr-1" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
          Min size:
        </span>
        {THRESHOLD_OPTIONS.map((opt) => {
          const active = minSizeBytes === opt.bytes;
          return (
            <button
              key={opt.bytes}
              type="button"
              disabled={scanning}
              onClick={() => onChangeMinSize(opt.bytes)}
              className="h-7 px-2.5 rounded-full text-[11px] font-medium cursor-pointer disabled:opacity-60"
              style={{
                backgroundColor: active
                  ? "var(--md-sys-color-primary)"
                  : "var(--md-sys-color-surface-container-high)",
                color: active
                  ? "var(--md-sys-color-on-primary)"
                  : "var(--md-sys-color-on-surface-variant)",
              }}
            >
              {opt.label}
            </button>
          );
        })}
      </div>

      {scanning ? (
        <div className="py-5 flex flex-col items-center gap-2.5">
          <MorphingLoader size={36} label="Finding duplicates" />
          <span className="text-xs" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
            Comparing file sizes &amp; BLAKE3 hashes...
          </span>
          <SquircleButton
            variant="tonal"
            size="sm"
            icon={<StopCircle size={14} />}
            onClick={onCancel}
          >
            Stop
          </SquircleButton>
        </div>
      ) : (
        <div className="flex items-center justify-between gap-2">
          <SquircleButton
            variant={report ? "tonal" : "filled"}
            size="sm"
            icon={<Search size={14} />}
            onClick={onScan}
          >
            {report ? "Rescan Duplicates" : "Find Duplicates"}
          </SquircleButton>

          {report && (
            <span
              className="text-[10px] tabular-nums text-right leading-tight"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              {report.tier1Candidates} → {report.tier2Candidates} → {report.tier3Hashed} hashed
              <br />
              {report.cancelled ? "Cancelled" : `${report.elapsedMs} ms`}
            </span>
          )}
        </div>
      )}

      {report && !scanning && report.groups.length === 0 && (
        <div
          className="rounded-2xl px-3.5 py-3 flex items-center gap-2.5 text-xs"
          style={{
            backgroundColor: "var(--md-sys-color-surface-container-high)",
            color: "var(--md-sys-color-on-surface-variant)",
          }}
        >
          <ShieldCheck size={15} className="shrink-0" style={{ color: "var(--md-sys-color-success)" }} />
          <span>
            {report.cancelled
              ? "Duplicate scan stopped before completion."
              : "No exact duplicate files found above the selected threshold."}
          </span>
        </div>
      )}

      {report && !scanning && report.groups.length > 0 && (
        <div className="space-y-2">
          <div className="text-[11px]" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
            {report.duplicateGroupCount} group(s) · {report.duplicateFileCount} files ·{" "}
            {formatBytesDecimalOrIec(report.totalReclaimableBytes)} reclaimable
          </div>

          {report.groups.slice(0, 40).map((group) => {
            const keptPath =
              keepByHash[group.hash] ??
              group.files.find((f) => f.suggestedKeep)?.path ??
              group.files[0]?.path;
            const expanded = expandedGroups.has(group.hash) || report.groups.length <= 4;
            const selectedInGroup = group.files.filter(
              (f) => f.path !== keptPath && selectedPaths.has(f.path),
            ).length;

            return (
              <div
                key={group.hash}
                className="rounded-[20px] overflow-hidden"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
              >
                <button
                  type="button"
                  onClick={() => toggleExpanded(group.hash)}
                  className="w-full px-3.5 py-2.5 flex items-center justify-between gap-2 text-left cursor-pointer"
                >
                  <div className="min-w-0 flex-1">
                    <div className="text-xs font-semibold whitespace-nowrap overflow-hidden">
                      {middleTruncate(group.files[0]?.name ?? "", 28)}
                    </div>
                    <div
                      className="text-[11px] tabular-nums"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      {group.files.length} copies · {formatBytesDecimalOrIec(group.fileSize)} each
                      {selectedInGroup > 0 ? ` · ${selectedInGroup} selected` : ""}
                    </div>
                  </div>
                  <span className="text-xs font-semibold tabular-nums shrink-0">
                    -{formatBytesDecimalOrIec(group.reclaimableBytes)}
                  </span>
                </button>

                {expanded && (
                  <div
                    className="px-3 pb-3 pt-1 space-y-1.5"
                    style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
                  >
                    {group.files.map((file) => {
                      const isKept = file.path === keptPath;
                      const isChecked = !isKept && selectedPaths.has(file.path);
                      return (
                        <div
                          key={file.path}
                          className="rounded-xl px-2.5 py-2 flex items-center gap-2.5"
                          style={{
                            backgroundColor: isKept
                              ? "var(--md-sys-color-surface-container-low)"
                              : "var(--md-sys-color-surface-container)",
                            border: isChecked
                              ? "1px solid var(--md-sys-color-primary)"
                              : "1px solid transparent",
                          }}
                        >
                          <button
                            type="button"
                            disabled={isKept}
                            onClick={() => onTogglePath(file.path)}
                            aria-label={isKept ? "Kept copy" : `Select ${file.name} for deletion`}
                            className="w-5 h-5 rounded-md shrink-0 flex items-center justify-center cursor-pointer disabled:cursor-default"
                            style={{
                              backgroundColor: isKept
                                ? "var(--md-sys-color-success)"
                                : isChecked
                                  ? "var(--md-sys-color-primary)"
                                  : "var(--md-sys-color-surface-container-highest)",
                              color: isKept
                                ? "#ffffff"
                                : "var(--md-sys-color-on-primary)",
                            }}
                          >
                            {isKept ? (
                              <ShieldCheck size={12} strokeWidth={2.5} />
                            ) : isChecked ? (
                              <Check size={12} strokeWidth={3} />
                            ) : null}
                          </button>

                          <div className="min-w-0 flex-1">
                            <div className="flex items-center gap-1.5">
                              <span
                                className="text-[10px] font-semibold px-1.5 py-0.5 rounded-full shrink-0"
                                style={{
                                  backgroundColor: isKept
                                    ? "var(--md-sys-color-primary-container)"
                                    : "var(--md-sys-color-surface-container-highest)",
                                  color: isKept
                                    ? "var(--md-sys-color-on-primary-container)"
                                    : "var(--md-sys-color-on-surface-variant)",
                                }}
                              >
                                {isKept ? "Keep" : file.locationLabel}
                              </span>
                              <span className="text-[11px] font-medium whitespace-nowrap overflow-hidden">
                                {middleTruncate(file.name, 22)}
                              </span>
                            </div>
                            <div
                              className="text-[10px] font-mono whitespace-nowrap overflow-hidden mt-0.5"
                              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                            >
                              {middleTruncate(shortStoragePath(file.path), 34)}
                            </div>
                          </div>

                          {!isKept && (
                            <button
                              type="button"
                              onClick={() => onSelectKeep(group.hash, file.path)}
                              className="h-7 px-2 rounded-full text-[10px] font-medium shrink-0 cursor-pointer"
                              style={{
                                backgroundColor: "var(--md-sys-color-surface-container-highest)",
                                color: "var(--md-sys-color-on-surface)",
                              }}
                            >
                              Keep this
                            </button>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            );
          })}

          {report.groups.length > 40 && (
            <div className="text-[11px] text-center" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              Showing top 40 of {report.groups.length} duplicate groups by reclaimable size.
            </div>
          )}
        </div>
      )}
    </section>
  );
}

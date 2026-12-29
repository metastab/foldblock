import {
  AlertTriangle,
  ArrowUpRight,
  Clock,
  Copy,
  ExternalLink,
  FolderOpen,
  FolderSearch,
  HardDrive,
  Layers,
  ShieldCheck,
  Trash2,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { api, formatBytesIec } from "../api/tauri";
import type { DesktopRecentFile, MountStatus, OverviewSnapshot } from "../api/types";
import { DesktopFileThumb } from "../components/common/DesktopMediaIcon";
import {
  ConfirmModal,
  EmptyStateCard,
  SeverityPill,
} from "../components/common/UiPrimitives";
import { RightDrawer } from "../components/layout/RightDrawer";
import type { NavTabId } from "../components/layout/NavRail";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";
import { WavyProgressCircular } from "../components/m3/WavyProgressCircular";
import { WavyProgressLinear } from "../components/m3/WavyProgressLinear";
import {
  copyPathToClipboard,
  formatMiddleEllipsisPath,
} from "../utils/analyzerHelpers";
import { formatRelativeTime } from "../utils/desktopFileTypes";

interface OverviewViewProps {
  platform?: "linux" | "windows";
  refreshTick?: number;
  overview: OverviewSnapshot | null;
  loading: boolean;
  searchQuery: string;
  drawerOpen: boolean;
  onOpenDrawer: () => void;
  onCloseDrawer: () => void;
  onAnalyzeMount: (mountPoint: string) => void;
  onNavigateTab: (tab: NavTabId) => void;
  onNotify?: (kind: "success" | "error", message: string) => void;
}

export function OverviewView({
  platform = "linux",
  refreshTick = 0,
  overview,
  loading,
  searchQuery,
  drawerOpen,
  onOpenDrawer,
  onCloseDrawer,
  onAnalyzeMount,
  onNavigateTab,
  onNotify,
}: OverviewViewProps) {
  const [selectedMountPoint, setSelectedMountPoint] = useState<string | null>(null);
  const [recentFiles, setRecentFiles] = useState<DesktopRecentFile[]>([]);
  const [viewAllRecentOpen, setViewAllRecentOpen] = useState(false);
  const [activeRecent, setActiveRecent] = useState<DesktopRecentFile | null>(null);
  const [pendingDeleteRecent, setPendingDeleteRecent] = useState<DesktopRecentFile | null>(null);
  const [deletingRecent, setDeletingRecent] = useState(false);

  const loadRecent = useCallback(async () => {
    try {
      const items = await api.getDesktopRecentFiles(20);
      setRecentFiles(items);
    } catch {
      // Non-fatal: Recent simply stays empty until a scan completes.
    }
  }, []);

  useEffect(() => {
    void loadRecent();
  }, [loadRecent, refreshTick, overview?.generated_at_epoch]);

  useEffect(() => {
    if (!viewAllRecentOpen && !activeRecent && !pendingDeleteRecent) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        if (pendingDeleteRecent) setPendingDeleteRecent(null);
        else if (activeRecent) setActiveRecent(null);
        else setViewAllRecentOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [activeRecent, pendingDeleteRecent, viewAllRecentOpen]);

  const handleConfirmDeleteRecent = async () => {
    if (!pendingDeleteRecent) return;
    setDeletingRecent(true);
    try {
      await api.trashAnalyzerPath(pendingDeleteRecent.path);
      setRecentFiles((prev) => prev.filter((it) => it.path !== pendingDeleteRecent.path));
      onNotify?.(
        "success",
        `Moved "${pendingDeleteRecent.name}" to ${platform === "windows" ? "Recycle Bin" : "Trash"}`,
      );
      setPendingDeleteRecent(null);
      setActiveRecent(null);
    } catch (err) {
      onNotify?.("error", `Delete failed: ${String(err)}`);
    } finally {
      setDeletingRecent(false);
    }
  };

  const filteredMounts = useMemo(() => {
    if (!overview) return [];
    const q = searchQuery.trim().toLowerCase();
    if (!q) return overview.mounts;
    return overview.mounts.filter(
      (m) =>
        m.mount_point.toLowerCase().includes(q) ||
        m.source.toLowerCase().includes(q) ||
        m.fs_type.toLowerCase().includes(q) ||
        (m.subvolume ?? "").toLowerCase().includes(q),
    );
  }, [overview, searchQuery]);

  const selectedMount: MountStatus | null = useMemo(() => {
    if (!overview) return null;
    if (selectedMountPoint) {
      const found = overview.mounts.find((m) => m.mount_point === selectedMountPoint);
      if (found) return found;
    }
    return filteredMounts[0] ?? overview.mounts[0] ?? null;
  }, [overview, filteredMounts, selectedMountPoint]);

  if (loading && !overview) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center gap-3">
        <MorphingLoader size={56} label="Loading storage overview" />
        <p className="text-sm" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
          Reading mounts, devices, and health telemetry...
        </p>
      </div>
    );
  }

  if (!overview) {
    return (
      <EmptyStateCard
        icon={<HardDrive size={26} />}
        title="Overview Unavailable"
        message="Unable to read mount telemetry from storaged-user or local sysfs."
      />
    );
  }

  const totalAvailable = overview.mounts.reduce((acc, m) => acc + m.available_bytes, 0);
  const totalCap = overview.mounts.reduce((acc, m) => acc + m.total_bytes, 0);

  return (
    <div className="flex-1 min-h-0 flex gap-3">
      <div className="flex-1 min-w-0 overflow-y-auto pr-1 space-y-5">
        {/* Top Metrics Strip */}
        <section className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-3">
          <div
            className="rounded-[24px] p-4 flex flex-col justify-between"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
          >
            <span
              className="text-xs font-medium"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Space Left
            </span>
            <div className="mt-2 flex items-baseline justify-between gap-2">
              <span className="text-xl font-semibold tabular-nums tracking-tight">
                {formatBytesIec(totalAvailable)}
              </span>
              <span
                className="text-xs tabular-nums"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                of {formatBytesIec(totalCap)}
              </span>
            </div>
          </div>

          <div
            className="rounded-[24px] p-4 flex flex-col justify-between"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
          >
            <span
              className="text-xs font-medium"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Filesystems & Drives
            </span>
            <div className="mt-2 flex items-baseline justify-between gap-2">
              <span className="text-xl font-semibold tabular-nums tracking-tight">
                {overview.mounts.length} mounts
              </span>
              <span
                className="text-xs tabular-nums"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                {overview.devices.length} disks
              </span>
            </div>
          </div>

          <div
            className="rounded-[24px] p-4 flex flex-col justify-between"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
          >
            <span
              className="text-xs font-medium"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Active Alerts
            </span>
            <div className="mt-2 flex items-center justify-between gap-2">
              <span className="text-xl font-semibold tabular-nums tracking-tight">
                {overview.alerts.length}
              </span>
              <SeverityPill severity={overview.overall_severity} />
            </div>
          </div>

          <div
            className="rounded-[24px] p-4 flex flex-col justify-between"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
          >
            <span
              className="text-xs font-medium"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Telemetry & Snapshots
            </span>
            <div className="mt-2 flex items-baseline justify-between gap-2">
              <span className="text-sm font-medium truncate">
                {overview.smart_summary ?? "SMART on-demand"}
              </span>
              <span
                className="text-xs tabular-nums shrink-0"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                {overview.snapshots_count !== null
                  ? `${overview.snapshots_count} snaps`
                  : "No snaps"}
              </span>
            </div>
          </div>
        </section>

        {/* Alerts Banner */}
        {overview.alerts.length > 0 && (
          <section className="space-y-2">
            {overview.alerts.map((alert) => {
              const isCritical = alert.severity === "critical";
              return (
                <div
                  key={alert.id}
                  className="rounded-[22px] px-4 py-3 flex items-center justify-between gap-3"
                  style={{
                    backgroundColor: isCritical
                      ? "var(--md-sys-color-error-container)"
                      : "var(--md-sys-color-warning-container)",
                    color: isCritical
                      ? "var(--md-sys-color-on-error-container)"
                      : "var(--md-sys-color-warning)",
                  }}
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <AlertTriangle size={18} className="shrink-0" />
                    <div className="min-w-0">
                      <div className="text-sm font-medium truncate">{alert.message}</div>
                      {alert.mount_point && (
                        <div className="text-xs opacity-80 font-mono">
                          Mount: {alert.mount_point}
                        </div>
                      )}
                    </div>
                  </div>
                  {alert.mount_point && (
                    <SquircleButton
                      variant="tonal"
                      size="sm"
                      onClick={() => onAnalyzeMount(alert.mount_point!)}
                      icon={<FolderSearch size={14} />}
                    >
                      Inspect
                    </SquircleButton>
                  )}
                </div>
              );
            })}
          </section>
        )}

        {/* Mount Cards Grid */}
        <section className="space-y-3">
          <div className="flex items-center justify-between px-1">
            <h2 className="text-base font-semibold tracking-tight">Mounted Filesystems</h2>
            <span
              className="text-xs"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Click to inspect • Double-click to analyze disk usage
            </span>
          </div>

          {filteredMounts.length === 0 ? (
            <EmptyStateCard
              icon={<FolderSearch size={24} />}
              title="No Matching Mounts"
              message={`No mounted filesystems matched "${searchQuery}".`}
            />
          ) : (
            <div className="grid grid-cols-1 lg:grid-cols-2 gap-3.5 pb-4">
              {filteredMounts.map((mount) => {
                const selected = selectedMount?.mount_point === mount.mount_point;
                const inodePct =
                  mount.total_inodes > 0
                    ? (mount.used_inodes / mount.total_inodes) * 100
                    : 0;
                return (
                  <div
                    key={mount.mount_point}
                    onClick={() => {
                      setSelectedMountPoint(mount.mount_point);
                      onOpenDrawer();
                    }}
                    onDoubleClick={() => onAnalyzeMount(mount.mount_point)}
                    className="rounded-[28px] p-5 cursor-pointer transition-colors flex flex-col gap-4"
                    style={{
                      backgroundColor: selected
                        ? "var(--md-sys-color-surface-container-high)"
                        : "var(--md-sys-color-surface-container-low)",
                      boxShadow: selected
                        ? "inset 0 0 0 2px var(--md-sys-color-primary)"
                        : "none",
                    }}
                  >
                    <div className="flex items-start justify-between gap-4">
                      <div className="min-w-0 space-y-1.5">
                        <div className="flex items-center gap-2 flex-wrap">
                          <h3 className="text-lg font-semibold tracking-tight font-mono truncate">
                            {mount.mount_point}
                          </h3>
                          <span
                            className="px-2.5 py-0.5 rounded-full text-[11px] font-medium"
                            style={{
                              backgroundColor: "var(--md-sys-color-surface-container-highest)",
                              color: "var(--md-sys-color-on-surface-variant)",
                            }}
                          >
                            {mount.fs_type}
                          </span>
                          <SeverityPill severity={mount.severity} />
                        </div>
                        <p
                          className="text-xs font-mono truncate selectable-text"
                          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                        >
                          {mount.source}
                          {mount.subvolume ? ` · subvol ${mount.subvolume}` : ""}
                        </p>
                      </div>

                      <WavyProgressCircular
                        value={mount.used_percent}
                        size={82}
                        strokeWidth={5}
                        severity={mount.severity}
                      />
                    </div>

                    <div className="grid grid-cols-3 gap-2 pt-1">
                      <div
                        className="rounded-[16px] px-3 py-2"
                        style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                      >
                        <div
                          className="text-[11px]"
                          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                        >
                          Used
                        </div>
                        <div className="text-sm font-semibold tabular-nums">
                          {formatBytesIec(mount.used_bytes)}
                        </div>
                      </div>
                      <div
                        className="rounded-[16px] px-3 py-2"
                        style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                      >
                        <div
                          className="text-[11px]"
                          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                        >
                          Available
                        </div>
                        <div className="text-sm font-semibold tabular-nums">
                          {formatBytesIec(mount.available_bytes)}
                        </div>
                      </div>
                      <div
                        className="rounded-[16px] px-3 py-2"
                        style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
                      >
                        <div
                          className="text-[11px]"
                          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                        >
                          Total
                        </div>
                        <div className="text-sm font-semibold tabular-nums">
                          {formatBytesIec(mount.total_bytes)}
                        </div>
                      </div>
                    </div>

                    <div className="space-y-1">
                      <div
                        className="flex items-center justify-between text-[11px] tabular-nums"
                        style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                      >
                        <span>Inode usage</span>
                        <span>
                          {mount.total_inodes > 0
                            ? `${inodePct.toFixed(1)}% (${mount.used_inodes.toLocaleString()} / ${mount.total_inodes.toLocaleString()})`
                            : "Dynamic"}
                        </span>
                      </div>
                      <WavyProgressLinear
                        value={mount.total_inodes > 0 ? inodePct : 0}
                        animated={false}
                        height={10}
                      />
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </section>

        {/* Recent Files Card (Piggybacked on existing scan index — zero second disk walk) */}
        <section className="space-y-3 pb-4">
          <div className="flex items-center justify-between px-1">
            <div className="flex items-center gap-2">
              <Clock size={16} style={{ color: "var(--md-sys-color-primary)" }} />
              <h2 className="text-base font-semibold tracking-tight">Recent</h2>
              {recentFiles.length > 0 && (
                <span
                  className="px-2 py-0.5 rounded-full text-[11px] font-medium tabular-nums"
                  style={{
                    backgroundColor: "var(--md-sys-color-surface-container-highest)",
                    color: "var(--md-sys-color-on-surface-variant)",
                  }}
                >
                  {recentFiles.length}
                </span>
              )}
            </div>
            {recentFiles.length > 6 && (
              <button
                type="button"
                onClick={() => setViewAllRecentOpen(true)}
                className="px-3 py-1 rounded-full text-xs font-medium cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)]"
                style={{ color: "var(--md-sys-color-primary)" }}
              >
                View all ({recentFiles.length})
              </button>
            )}
          </div>

          {recentFiles.length === 0 ? (
            <div
              className="rounded-[24px] p-5 flex flex-wrap items-center justify-between gap-3"
              style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
            >
              <div className="space-y-0.5 min-w-0">
                <div className="text-sm font-medium">No recent files indexed yet</div>
                <p
                  className="text-xs"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  Recent files populate automatically from your Analyzer scan index with no extra disk walk.
                </p>
              </div>
              <SquircleButton
                variant="tonal"
                size="sm"
                icon={<FolderSearch size={14} />}
                onClick={() => onNavigateTab("analyzer")}
              >
                Scan a Drive
              </SquircleButton>
            </div>
          ) : (
            <div
              className="rounded-[24px] p-2.5 space-y-1"
              style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
            >
              {recentFiles.slice(0, 6).map((item) => (
                <button
                  key={item.path}
                  type="button"
                  onClick={() => setActiveRecent(item)}
                  className="w-full rounded-[16px] px-3 py-2 flex items-center justify-between gap-3 text-left cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)]"
                >
                  <div className="flex items-center gap-3 min-w-0 flex-1">
                    <DesktopFileThumb
                      path={item.path}
                      name={item.name}
                      extension={item.extension}
                      size={36}
                      platform={platform}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="text-sm font-medium truncate">{item.name}</div>
                      <div className="flex items-center gap-1.5 mt-0.5 min-w-0">
                        <span
                          className="px-2 py-0.5 rounded-full text-[10.5px] font-mono truncate max-w-[260px]"
                          style={{
                            backgroundColor: "var(--md-sys-color-surface-container-highest)",
                            color: "var(--md-sys-color-on-surface-variant)",
                          }}
                        >
                          {item.parent_folder}
                        </span>
                      </div>
                    </div>
                  </div>
                  <div className="text-right shrink-0 tabular-nums">
                    <div className="text-xs font-semibold">{formatBytesIec(item.size_bytes)}</div>
                    <div
                      className="text-[11px]"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      {formatRelativeTime(item.modified_epoch_ms)}
                    </div>
                  </div>
                </button>
              ))}
            </div>
          )}
        </section>
      </div>

      {/* Right Contextual Drawer */}
      <RightDrawer
        open={drawerOpen && selectedMount !== null}
        title={selectedMount?.mount_point ?? "Mount Inspector"}
        subtitle={selectedMount ? `${selectedMount.fs_type} · ${selectedMount.source}` : undefined}
        onClose={onCloseDrawer}
      >
        {selectedMount && (
          <>
            <div className="flex flex-wrap gap-2">
              <SquircleButton
                variant="filled"
                size="sm"
                icon={<ArrowUpRight size={14} />}
                onClick={() => onAnalyzeMount(selectedMount.mount_point)}
              >
                Analyze Disk Usage
              </SquircleButton>
              {selectedMount.capabilities.supports_subvolumes && (
                <SquircleButton
                  variant="tonal"
                  size="sm"
                  icon={<Layers size={14} />}
                  onClick={() => onNavigateTab("btrfs")}
                >
                  Open Btrfs
                </SquircleButton>
              )}
            </div>

            {selectedMount.alerts.length > 0 && (
              <div
                className="rounded-[20px] p-3.5 space-y-1.5"
                style={{
                  backgroundColor: "var(--md-sys-color-warning-container)",
                  color: "var(--md-sys-color-warning)",
                }}
              >
                <div className="text-xs font-semibold uppercase tracking-wider">Alerts</div>
                {selectedMount.alerts.map((msg) => (
                  <p key={msg} className="text-xs leading-relaxed">
                    {msg}
                  </p>
                ))}
              </div>
            )}

            <div
              className="rounded-[20px] p-4 space-y-2.5 text-xs"
              style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
            >
              <div className="flex justify-between">
                <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>Free %</span>
                <span className="font-semibold tabular-nums">
                  {selectedMount.free_percent.toFixed(1)}%
                </span>
              </div>
              <div className="flex justify-between">
                <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                  Root Reserved
                </span>
                <span className="font-semibold tabular-nums">
                  {formatBytesIec(selectedMount.reserved_bytes)}
                </span>
              </div>
              <div className="flex justify-between">
                <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                  Protection Policy
                </span>
                <span className="inline-flex items-center gap-1 font-medium">
                  <ShieldCheck size={13} />
                  {selectedMount.is_system_protected ? "System Protected" : "Removable / User"}
                </span>
              </div>
              {selectedMount.is_boot_mount && (
                <div className="flex justify-between">
                  <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>ESP Notice</span>
                  <span className="font-medium">Low-space alert muted</span>
                </div>
              )}
            </div>

            <div className="space-y-2">
              <div
                className="text-xs font-medium uppercase tracking-wider"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                Capabilities
              </div>
              <div className="flex flex-wrap gap-1.5">
                {[
                  {
                    label: "Subvolumes",
                    on: selectedMount.capabilities.supports_subvolumes,
                  },
                  {
                    label: "Snapshots",
                    on: selectedMount.capabilities.supports_snapshots,
                  },
                  { label: "Scrub", on: selectedMount.capabilities.supports_scrub },
                  { label: "Balance", on: selectedMount.capabilities.supports_balance },
                  {
                    label: "Compression Stats",
                    on: selectedMount.capabilities.supports_compression_stats,
                  },
                ].map((cap) => (
                  <span
                    key={cap.label}
                    className="px-2.5 py-1 rounded-full text-[11px] font-medium"
                    style={{
                      backgroundColor: cap.on
                        ? "var(--md-sys-color-primary-container)"
                        : "var(--md-sys-color-surface-container)",
                      color: cap.on
                        ? "var(--md-sys-color-on-primary-container)"
                        : "var(--md-sys-color-on-surface-variant)",
                      opacity: cap.on ? 1 : 0.6,
                    }}
                  >
                    {cap.label}
                  </span>
                ))}
              </div>
            </div>

            <div className="space-y-2">
              <div
                className="text-xs font-medium uppercase tracking-wider"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                Mount Options
              </div>
              <div className="flex flex-wrap gap-1.5">
                {selectedMount.mount_options.map((opt) => (
                  <span
                    key={opt}
                    className="px-2 py-0.5 rounded-full text-[11px] font-mono selectable-text"
                    style={{
                      backgroundColor: "var(--md-sys-color-surface-container)",
                      color: "var(--md-sys-color-on-surface-variant)",
                    }}
                  >
                    {opt}
                  </span>
                ))}
              </div>
            </div>
          </>
        )}
      </RightDrawer>

      {/* View All Recent Files Modal */}
      {viewAllRecentOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ backgroundColor: "rgba(0, 0, 0, 0.58)" }}
          onClick={() => setViewAllRecentOpen(false)}
          role="dialog"
          aria-modal="true"
          aria-label="All recent files"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-2xl rounded-[28px] flex flex-col overflow-hidden shadow-2xl"
            style={{
              maxHeight: "75vh",
              backgroundColor: "var(--md-sys-color-surface-container-low)",
              border: "1px solid var(--md-sys-color-outline-variant)",
            }}
          >
            <div className="shrink-0 px-6 pt-5 pb-4 flex items-center justify-between gap-2">
              <div className="flex items-center gap-2.5">
                <Clock size={18} style={{ color: "var(--md-sys-color-primary)" }} />
                <h2 className="text-base font-semibold">Recent Files ({recentFiles.length})</h2>
              </div>
              <button
                type="button"
                onClick={() => setViewAllRecentOpen(false)}
                aria-label="Close recent files"
                className="w-8 h-8 rounded-full flex items-center justify-center cursor-pointer hover:bg-[var(--md-sys-color-surface-container-highest)]"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
              >
                <X size={15} />
              </button>
            </div>
            <div
              className="flex-1 min-h-0 overflow-y-auto px-4 pb-4 pt-2 space-y-1"
              style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
            >
              {recentFiles.map((item) => (
                <button
                  key={item.path}
                  type="button"
                  onClick={() => setActiveRecent(item)}
                  className="w-full rounded-[16px] px-3 py-2 flex items-center justify-between gap-3 text-left cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)]"
                >
                  <div className="flex items-center gap-3 min-w-0 flex-1">
                    <DesktopFileThumb
                      path={item.path}
                      name={item.name}
                      extension={item.extension}
                      size={36}
                      platform={platform}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="text-sm font-medium truncate">{item.name}</div>
                      <div className="text-[11px] font-mono truncate opacity-75">
                        {item.parent_folder}
                      </div>
                    </div>
                  </div>
                  <div className="text-right shrink-0 tabular-nums">
                    <div className="text-xs font-semibold">{formatBytesIec(item.size_bytes)}</div>
                    <div
                      className="text-[11px]"
                      style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                    >
                      {formatRelativeTime(item.modified_epoch_ms)}
                    </div>
                  </div>
                </button>
              ))}
            </div>
          </div>
        </div>
      )}

      {/* Recent Row Desktop Action Menu */}
      {activeRecent && (
        <div
          className="fixed inset-0 z-[55] flex items-center justify-center p-4"
          style={{ backgroundColor: "rgba(0, 0, 0, 0.56)" }}
          onClick={() => setActiveRecent(null)}
          role="dialog"
          aria-modal="true"
          aria-label="File actions"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-[26px] p-5 space-y-4 shadow-2xl"
            style={{
              backgroundColor: "var(--md-sys-color-surface-container-low)",
              border: "1px solid var(--md-sys-color-outline-variant)",
            }}
          >
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-center gap-3 min-w-0">
                <DesktopFileThumb
                  path={activeRecent.path}
                  name={activeRecent.name}
                  extension={activeRecent.extension}
                  size={40}
                  platform={platform}
                />
                <div className="min-w-0">
                  <div className="text-sm font-semibold truncate">{activeRecent.name}</div>
                  <div
                    className="text-[11px] font-mono truncate"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    {formatMiddleEllipsisPath(activeRecent.path, 42)}
                  </div>
                  <div
                    className="text-[11px] tabular-nums mt-0.5"
                    style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                  >
                    {formatBytesIec(activeRecent.size_bytes)} ·{" "}
                    {formatRelativeTime(activeRecent.modified_epoch_ms)}
                  </div>
                </div>
              </div>
              <button
                type="button"
                onClick={() => setActiveRecent(null)}
                aria-label="Close actions"
                className="w-8 h-8 rounded-full flex items-center justify-center shrink-0 cursor-pointer"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
              >
                <X size={14} />
              </button>
            </div>

            <div className="grid grid-cols-1 gap-1.5">
              <button
                type="button"
                onClick={() => {
                  const target = activeRecent;
                  setActiveRecent(null);
                  void api
                    .openPathDefault(target.path)
                    .catch((err) => onNotify?.("error", `Open failed: ${String(err)}`));
                }}
                className="w-full h-10 px-4 rounded-xl flex items-center gap-3 text-sm font-medium cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)]"
                style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
              >
                <ExternalLink size={15} style={{ color: "var(--md-sys-color-primary)" }} />
                <span>Open</span>
              </button>

              <button
                type="button"
                onClick={() => {
                  const target = activeRecent;
                  setActiveRecent(null);
                  void api
                    .revealInFileManager(target.path)
                    .catch((err) => onNotify?.("error", `Reveal failed: ${String(err)}`));
                }}
                className="w-full h-10 px-4 rounded-xl flex items-center gap-3 text-sm font-medium cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)]"
                style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
              >
                <FolderOpen size={15} style={{ color: "var(--md-sys-color-primary)" }} />
                <span>{platform === "windows" ? "Reveal in Explorer" : "Reveal in Files"}</span>
              </button>

              <button
                type="button"
                onClick={() => {
                  const target = activeRecent;
                  setActiveRecent(null);
                  void copyPathToClipboard(target.path)
                    .then(() => onNotify?.("success", `Copied path: ${target.name}`))
                    .catch((err) => onNotify?.("error", String(err)));
                }}
                className="w-full h-10 px-4 rounded-xl flex items-center gap-3 text-sm font-medium cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)]"
                style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
              >
                <Copy size={15} style={{ color: "var(--md-sys-color-primary)" }} />
                <span>Copy Path</span>
              </button>

              <button
                type="button"
                onClick={() => {
                  setPendingDeleteRecent(activeRecent);
                }}
                className="w-full h-10 px-4 rounded-xl flex items-center gap-3 text-sm font-medium cursor-pointer transition-colors hover:brightness-110"
                style={{
                  backgroundColor: "var(--md-sys-color-error-container)",
                  color: "var(--md-sys-color-on-error-container)",
                }}
              >
                <Trash2 size={15} />
                <span>Delete ({platform === "windows" ? "Recycle Bin" : "Trash"})</span>
              </button>
            </div>
          </div>
        </div>
      )}

      <ConfirmModal
        open={pendingDeleteRecent !== null}
        title={platform === "windows" ? "Move to Recycle Bin?" : "Move to Trash?"}
        description={`Move "${pendingDeleteRecent?.name ?? ""}" to ${
          platform === "windows" ? "Recycle Bin" : "Trash"
        }?`}
        paths={pendingDeleteRecent ? [pendingDeleteRecent.path] : []}
        confirmLabel={platform === "windows" ? "Move to Recycle Bin" : "Move to Trash"}
        danger
        busy={deletingRecent}
        onCancel={() => setPendingDeleteRecent(null)}
        onConfirm={() => void handleConfirmDeleteRecent()}
      />
    </div>
  );
}

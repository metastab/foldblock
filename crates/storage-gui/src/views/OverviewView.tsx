import {
  AlertTriangle,
  ArrowUpRight,
  FolderSearch,
  HardDrive,
  Layers,
  ShieldCheck,
} from "lucide-react";
import { useMemo, useState } from "react";
import { formatBytesIec } from "../api/tauri";
import type { MountStatus, OverviewSnapshot } from "../api/types";
import { EmptyStateCard, SeverityPill } from "../components/common/UiPrimitives";
import { RightDrawer } from "../components/layout/RightDrawer";
import type { NavTabId } from "../components/layout/NavRail";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";
import { WavyProgressCircular } from "../components/m3/WavyProgressCircular";
import { WavyProgressLinear } from "../components/m3/WavyProgressLinear";

interface OverviewViewProps {
  overview: OverviewSnapshot | null;
  loading: boolean;
  searchQuery: string;
  drawerOpen: boolean;
  onOpenDrawer: () => void;
  onCloseDrawer: () => void;
  onAnalyzeMount: (mountPoint: string) => void;
  onNavigateTab: (tab: NavTabId) => void;
}

export function OverviewView({
  overview,
  loading,
  searchQuery,
  drawerOpen,
  onOpenDrawer,
  onCloseDrawer,
  onAnalyzeMount,
  onNavigateTab,
}: OverviewViewProps) {
  const [selectedMountPoint, setSelectedMountPoint] = useState<string | null>(null);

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
    </div>
  );
}

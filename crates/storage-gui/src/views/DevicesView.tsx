import {
  Activity,
  Cpu,
  Disc,
  FolderSearch,
  HardDrive,
  Lock,
  Power,
  Shield,
  Thermometer,
  Unlock,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { api, formatBytesIec } from "../api/tauri";
import type { BlockDevice, SmartHealth, SysfsDeviceInfo } from "../api/types";
import { EmptyStateCard, SeverityPill } from "../components/common/UiPrimitives";
import { RightDrawer } from "../components/layout/RightDrawer";
import { MorphingLoader } from "../components/m3/MorphingLoader";
import { SquircleButton } from "../components/m3/SquircleButton";

interface FlatDeviceNode {
  device: BlockDevice;
  depth: number;
  parentDiskKname: string;
}

const CORE_PROTECTED_MOUNTS = new Set(["/", "/home", "/boot", "/efi", "/boot/efi", "[SWAP]"]);

function isVirtualBlockDevice(kname: string, parentDiskKname: string, devType: string): boolean {
  return (
    devType === "zram" ||
    devType === "loop" ||
    /^(zram|loop|dm-)\d*/.test(parentDiskKname) ||
    /^(zram|loop)/.test(kname)
  );
}

function hasProtectedMount(dev: BlockDevice): boolean {
  return (
    dev.mountpoints.some((mp) => CORE_PROTECTED_MOUNTS.has(mp)) ||
    dev.children.some((c) => hasProtectedMount(c))
  );
}

function flattenDevices(
  nodes: BlockDevice[],
  depth = 0,
  parentDiskKname?: string,
): FlatDeviceNode[] {
  const out: FlatDeviceNode[] = [];
  for (const dev of nodes) {
    const rootKname = depth === 0 ? dev.kname : (parentDiskKname ?? dev.kname);
    out.push({ device: dev, depth, parentDiskKname: rootKname });
    if (dev.children.length > 0) {
      out.push(...flattenDevices(dev.children, depth + 1, rootKname));
    }
  }
  return out;
}

interface DevicesViewProps {
  platform?: "linux" | "windows";
  refreshTick: number;
  searchQuery: string;
  drawerOpen: boolean;
  onOpenDrawer: () => void;
  onCloseDrawer: () => void;
  onAnalyzeMount: (mountPoint: string) => void;
  onNotify: (kind: "success" | "error", message: string) => void;
}

export function DevicesView({
  platform = "linux",
  refreshTick,
  searchQuery,
  drawerOpen,
  onOpenDrawer,
  onCloseDrawer,
  onAnalyzeMount,
  onNotify,
}: DevicesViewProps) {
  const [devices, setDevices] = useState<BlockDevice[]>([]);
  const [loading, setLoading] = useState(true);
  const [selectedKname, setSelectedKname] = useState<string | null>(null);
  const [sysfsInfo, setSysfsInfo] = useState<SysfsDeviceInfo | null>(null);
  const [smartHealth, setSmartHealth] = useState<SmartHealth | null>(null);
  const [smartNote, setSmartNote] = useState<string | null>(null);
  const [smartLoading, setSmartLoading] = useState(false);
  const [actionBusy, setActionBusy] = useState(false);
  const [luksPromptTarget, setLuksPromptTarget] = useState<BlockDevice | null>(null);
  const [passphrase, setPassphrase] = useState("");

  const loadDevices = useCallback(async () => {
    setLoading(true);
    try {
      const list = await api.listDevices();
      setDevices(list);
      setSelectedKname((prev) => prev ?? list[0]?.kname ?? null);
    } catch (err) {
      onNotify("error", `Failed to enumerate block devices: ${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, [onNotify]);

  useEffect(() => {
    void loadDevices();
  }, [loadDevices, refreshTick]);

  const flatAll = useMemo(() => flattenDevices(devices), [devices]);

  const filteredDevices = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return devices;
    const matchNode = (d: BlockDevice): boolean =>
      d.name.toLowerCase().includes(q) ||
      d.path.toLowerCase().includes(q) ||
      (d.label ?? "").toLowerCase().includes(q) ||
      (d.fstype ?? "").toLowerCase().includes(q) ||
      (d.model ?? "").toLowerCase().includes(q) ||
      d.mountpoints.some((m) => m.toLowerCase().includes(q)) ||
      d.children.some(matchNode);
    return devices.filter(matchNode);
  }, [devices, searchQuery]);

  const selectedNode = useMemo(
    () => flatAll.find((f) => f.device.kname === selectedKname) ?? flatAll[0] ?? null,
    [flatAll, selectedKname],
  );

  useEffect(() => {
    if (!selectedNode) {
      setSysfsInfo(null);
      return;
    }
    setSmartHealth(null);
    setSmartNote(null);
    let cancelled = false;
    api
      .getDeviceSysfs(selectedNode.parentDiskKname)
      .then((info) => {
        if (!cancelled) setSysfsInfo(info);
      })
      .catch(() => {
        if (!cancelled) setSysfsInfo(null);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedNode]);

  const runDeviceAction = async (
    action: "mount" | "unmount" | "unlock" | "lock" | "eject",
    dev: BlockDevice,
    secret?: string,
  ) => {
    setActionBusy(true);
    try {
      const target = dev.path || dev.kname;
      const msg = await api.deviceAction(action, target, secret);
      onNotify("success", msg);
      setLuksPromptTarget(null);
      setPassphrase("");
      await loadDevices();
    } catch (err) {
      onNotify("error", String(err));
    } finally {
      setActionBusy(false);
    }
  };

  const handleReadSmart = async (target: string) => {
    setSmartLoading(true);
    setSmartNote(null);
    try {
      const res = await api.readDeviceSmart(target);
      setSmartHealth(res);
    } catch (err) {
      const msg = String(err);
      if (msg.includes("Optional host tool")) {
        setSmartNote(msg);
      } else {
        onNotify("error", `SMART telemetry error: ${msg}`);
      }
    } finally {
      setSmartLoading(false);
    }
  };

  const renderDeviceRow = (dev: BlockDevice, depth: number) => {
    const selected = selectedNode?.device.kname === dev.kname;
    const isLuks = dev.fstype === "crypto_LUKS";
    const mounted = dev.mountpoints.length > 0;
    const isCryptMapper = dev.dev_type === "crypt";

    return (
      <div key={dev.kname} className="space-y-1.5">
        <div
          onClick={() => {
            setSelectedKname(dev.kname);
            onOpenDrawer();
          }}
          className="rounded-[20px] px-4 py-3 flex items-center justify-between gap-3 cursor-pointer transition-colors"
          style={{
            marginLeft: `${depth * 24}px`,
            backgroundColor: selected
              ? "var(--md-sys-color-surface-container-high)"
              : depth === 0
                ? "var(--md-sys-color-surface-container)"
                : "var(--md-sys-color-surface-container-low)",
            boxShadow: selected
              ? "inset 0 0 0 2px var(--md-sys-color-primary)"
              : "none",
          }}
        >
          <div className="flex items-center gap-3 min-w-0">
            <div
              className="w-9 h-9 rounded-2xl flex items-center justify-center shrink-0"
              style={{
                backgroundColor: isLuks
                  ? "var(--md-sys-color-tertiary-container)"
                  : "var(--md-sys-color-surface-container-highest)",
                color: isLuks
                  ? "var(--md-sys-color-on-tertiary-container)"
                  : "var(--md-sys-color-primary)",
              }}
            >
              {isLuks ? (
                <Lock size={16} />
              ) : dev.dev_type === "disk" ? (
                <HardDrive size={16} />
              ) : (
                <Disc size={16} />
              )}
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <span className="text-sm font-semibold font-mono truncate">
                  {dev.name}
                </span>
                {dev.label && (
                  <span
                    className="px-2 py-0.5 rounded-full text-[11px]"
                    style={{
                      backgroundColor: "var(--md-sys-color-surface-container-highest)",
                      color: "var(--md-sys-color-on-surface-variant)",
                    }}
                  >
                    {dev.label}
                  </span>
                )}
                {dev.fstype && (
                  <span
                    className="px-2 py-0.5 rounded-full text-[11px] font-mono"
                    style={{
                      backgroundColor: "var(--md-sys-color-secondary-container)",
                      color: "var(--md-sys-color-on-secondary-container)",
                    }}
                  >
                    {dev.fstype}
                  </span>
                )}
                {dev.ro && (
                  <span
                    className="px-2 py-0.5 rounded-full text-[11px]"
                    style={{
                      backgroundColor: "var(--md-sys-color-warning-container)",
                      color: "var(--md-sys-color-warning)",
                    }}
                  >
                    RO
                  </span>
                )}
              </div>
              <div
                className="text-xs truncate mt-0.5"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                {mounted
                  ? `Mounted at ${dev.mountpoints.join(", ")}`
                  : dev.model
                    ? `${dev.model}${dev.tran ? ` · ${dev.tran.toUpperCase()}` : ""}`
                    : dev.path}
              </div>
            </div>
          </div>

          <div className="flex items-center gap-3 shrink-0">
            <div className="text-right tabular-nums">
              <div className="text-sm font-semibold">
                {dev.size !== null ? formatBytesIec(dev.size) : "-"}
              </div>
              {dev.fsused !== null && (
                <div
                  className="text-[11px]"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  {formatBytesIec(dev.fsused)} used
                </div>
              )}
            </div>

            <div className="flex items-center gap-1.5" onClick={(e) => e.stopPropagation()}>
              {platform !== "windows" &&
                (mounted ? (
                  hasProtectedMount(dev) ? (
                    <SquircleButton
                      variant="outlined"
                      size="sm"
                      icon={<Lock size={12} />}
                      disabled
                      title="Active system mount — unmount protected"
                    >
                      Protected
                    </SquircleButton>
                  ) : (
                    <SquircleButton
                      variant="outlined"
                      size="sm"
                      disabled={actionBusy}
                      onClick={() => runDeviceAction("unmount", dev)}
                    >
                      Unmount
                    </SquircleButton>
                  )
                ) : isLuks && dev.children.length === 0 ? (
                  <SquircleButton
                    variant="tonal"
                    size="sm"
                    icon={<Unlock size={13} />}
                    disabled={actionBusy}
                    onClick={() => {
                      setLuksPromptTarget(dev);
                      setPassphrase("");
                    }}
                  >
                    Unlock
                  </SquircleButton>
                ) : dev.fstype && !isLuks && dev.fstype !== "swap" ? (
                  <SquircleButton
                    variant="tonal"
                    size="sm"
                    disabled={actionBusy}
                    onClick={() => runDeviceAction("mount", dev)}
                  >
                    Mount
                  </SquircleButton>
                ) : null)}

              {platform !== "windows" && isCryptMapper && !mounted && (
                <SquircleButton
                  variant="outlined"
                  size="sm"
                  icon={<Lock size={13} />}
                  disabled={actionBusy}
                  onClick={() => runDeviceAction("lock", dev)}
                >
                  Lock
                </SquircleButton>
              )}

              {dev.rm && dev.dev_type === "disk" && (
                <SquircleButton
                  variant="outlined"
                  size="sm"
                  icon={<Power size={13} />}
                  disabled={actionBusy}
                  onClick={() => runDeviceAction("eject", dev)}
                >
                  Eject
                </SquircleButton>
              )}
            </div>
          </div>
        </div>

        {dev.children.map((child) => renderDeviceRow(child, depth + 1))}
      </div>
    );
  };

  if (loading && devices.length === 0) {
    return (
      <div className="flex-1 flex flex-col items-center justify-center gap-3">
        <MorphingLoader size={56} label="Scanning block devices" />
        <p className="text-sm" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
          {platform === "windows"
            ? "Reading Windows CIM storage topology..."
            : "Reading kernel block tree and UDisks2 state..."}
        </p>
      </div>
    );
  }

  return (
    <div className="flex-1 min-h-0 flex gap-3">
      <div className="flex-1 min-w-0 overflow-y-auto pr-1 space-y-4">
        <div className="flex items-center justify-between px-1">
          <div>
            <h2 className="text-base font-semibold tracking-tight">
              Physical Drives & Partitions
            </h2>
            <p className="text-xs" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              {platform === "windows"
                ? "Windows CIM drive topology, storage reliability counters (SMART), and safe eject"
                : "Sysfs hardware telemetry, UDisks2 mount/LUKS actions, and Polkit SMART health"}
            </p>
          </div>
        </div>

        {filteredDevices.length === 0 ? (
          <EmptyStateCard
            icon={<HardDrive size={24} />}
            title="No Block Devices Found"
            message={
              searchQuery
                ? `No disks or partitions matched "${searchQuery}".`
                : "No block devices were reported by lsblk."
            }
          />
        ) : (
          <div className="space-y-3 pb-4">
            {filteredDevices.map((disk) => (
              <div
                key={disk.kname}
                className="rounded-[28px] p-4 space-y-2"
                style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
              >
                {renderDeviceRow(disk, 0)}
              </div>
            ))}
          </div>
        )}
      </div>

      <RightDrawer
        open={drawerOpen && selectedNode !== null}
        title={selectedNode?.device.name ?? "Device Inspector"}
        subtitle={selectedNode?.device.path}
        onClose={onCloseDrawer}
      >
        {selectedNode && (
          <>
            <div className="flex flex-wrap items-center gap-2">
              {isVirtualBlockDevice(
                selectedNode.device.kname,
                selectedNode.parentDiskKname,
                selectedNode.device.dev_type,
              ) ? (
                <div
                  className="w-full rounded-[16px] px-3.5 py-2.5 text-xs flex items-center gap-2"
                  style={{
                    backgroundColor: "var(--md-sys-color-surface-container)",
                    color: "var(--md-sys-color-on-surface-variant)",
                  }}
                >
                  <Shield size={14} className="shrink-0" />
                  <span>Virtual device — no SMART controller</span>
                </div>
              ) : (
                <SquircleButton
                  variant="filled"
                  size="sm"
                  icon={<Activity size={14} />}
                  disabled={smartLoading}
                  onClick={() =>
                    void handleReadSmart(`/dev/${selectedNode.parentDiskKname}`)
                  }
                >
                  {smartLoading ? "Reading SMART..." : "Inspect SMART"}
                </SquircleButton>
              )}
              {selectedNode.device.mountpoints[0] && (
                <SquircleButton
                  variant="tonal"
                  size="sm"
                  icon={<FolderSearch size={14} />}
                  onClick={() => onAnalyzeMount(selectedNode.device.mountpoints[0])}
                >
                  Analyze Mount
                </SquircleButton>
              )}
            </div>

            {sysfsInfo && (
              <div
                className="rounded-[20px] p-4 space-y-2.5 text-xs"
                style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
              >
                <div
                  className="text-[11px] font-semibold uppercase tracking-wider flex items-center gap-1.5"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  <Cpu size={13} />
                  Kernel Sysfs ({selectedNode.parentDiskKname})
                </div>
                <div className="flex justify-between">
                  <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                    Media Type
                  </span>
                  <span className="font-medium">
                    {sysfsInfo.rotational === null
                      ? "Unknown"
                      : sysfsInfo.rotational
                        ? "Rotational HDD"
                        : "Solid-State (SSD / NVMe)"}
                  </span>
                </div>
                <div className="flex justify-between">
                  <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                    TRIM / Discard
                  </span>
                  <span className="font-medium">
                    {sysfsInfo.trim_supported ? "Supported" : "Unsupported"}
                  </span>
                </div>
                <div className="flex justify-between">
                  <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                    I/O Scheduler
                  </span>
                  <span className="font-mono font-medium">
                    {sysfsInfo.scheduler ?? "none"}
                  </span>
                </div>
                {sysfsInfo.temp_celsius !== null && (
                  <div className="flex justify-between">
                    <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                      Hwmon Temperature
                    </span>
                    <span className="font-semibold tabular-nums inline-flex items-center gap-1">
                      <Thermometer size={12} /> {sysfsInfo.temp_celsius} °C
                    </span>
                  </div>
                )}
              </div>
            )}

            <div
              className="rounded-[20px] p-4 space-y-2 text-xs"
              style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
            >
              <div className="flex justify-between gap-2">
                <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>UUID</span>
                <span className="font-mono truncate selectable-text">
                  {selectedNode.device.uuid ?? "-"}
                </span>
              </div>
              <div className="flex justify-between gap-2">
                <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                  PARTUUID
                </span>
                <span className="font-mono truncate selectable-text">
                  {selectedNode.device.partuuid ?? "-"}
                </span>
              </div>
              <div className="flex justify-between gap-2">
                <span style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                  Serial
                </span>
                <span className="font-mono truncate selectable-text">
                  {selectedNode.device.serial ?? "-"}
                </span>
              </div>
            </div>

            {smartNote && (
              <div
                className="rounded-[20px] p-3.5 text-xs leading-relaxed"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container)",
                  color: "var(--md-sys-color-on-surface-variant)",
                }}
              >
                {smartNote}
              </div>
            )}

            {smartHealth && (
              <div
                className="rounded-[22px] p-4 space-y-2.5 text-xs"
                style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
              >
                <div className="flex items-center justify-between">
                  <span className="font-semibold inline-flex items-center gap-1.5">
                    <Shield size={14} /> SMART Telemetry
                  </span>
                  <SeverityPill severity={smartHealth.passed ? "ok" : "critical"} />
                </div>
                {smartHealth.model_name && (
                  <div className="font-medium truncate">{smartHealth.model_name}</div>
                )}
                <div className="grid grid-cols-2 gap-2 pt-1 tabular-nums">
                  <div>
                    <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                      Temperature
                    </div>
                    <div className="font-semibold">
                      {smartHealth.temperature_celsius !== null
                        ? `${smartHealth.temperature_celsius} °C`
                        : "-"}
                    </div>
                  </div>
                  <div>
                    <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                      Power-On Hours
                    </div>
                    <div className="font-semibold">
                      {smartHealth.power_on_hours !== null
                        ? `${smartHealth.power_on_hours.toLocaleString()} h`
                        : "-"}
                    </div>
                  </div>
                  <div>
                    <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                      Wear Used
                    </div>
                    <div className="font-semibold">
                      {smartHealth.nvme_percentage_used !== null
                        ? `${smartHealth.nvme_percentage_used}%`
                        : smartHealth.wear_level_remaining_pct !== null
                          ? `${100 - smartHealth.wear_level_remaining_pct}%`
                          : "-"}
                    </div>
                  </div>
                  <div>
                    <div style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
                      Media Errors
                    </div>
                    <div className="font-semibold">
                      {smartHealth.media_errors ?? 0}
                    </div>
                  </div>
                </div>
                {smartHealth.warnings.length > 0 && (
                  <div
                    className="p-2.5 rounded-xl space-y-1"
                    style={{
                      backgroundColor: "var(--md-sys-color-warning-container)",
                      color: "var(--md-sys-color-warning)",
                    }}
                  >
                    {smartHealth.warnings.map((w) => (
                      <div key={w}>{w}</div>
                    ))}
                  </div>
                )}
              </div>
            )}
          </>
        )}
      </RightDrawer>

      {/* LUKS Passphrase Modal */}
      {luksPromptTarget && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ backgroundColor: "rgba(0, 0, 0, 0.56)" }}
          onClick={() => !actionBusy && setLuksPromptTarget(null)}
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-[28px] p-6 space-y-4 shadow-2xl"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            <h3 className="text-lg font-semibold tracking-tight">
              Unlock Encrypted Volume
            </h3>
            <p
              className="text-sm"
              style={{ color: "var(--md-sys-color-on-surface-variant)" }}
            >
              Enter passphrase for <span className="font-mono">{luksPromptTarget.path}</span>
            </p>
            <input
              type="password"
              autoFocus
              value={passphrase}
              onChange={(e) => setPassphrase(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && passphrase.length > 0) {
                  void runDeviceAction("unlock", luksPromptTarget, passphrase);
                }
              }}
              placeholder="LUKS passphrase"
              className="w-full h-10 px-4 rounded-full text-sm focus:outline-none"
              style={{
                backgroundColor: "var(--md-sys-color-surface-container-highest)",
                color: "var(--md-sys-color-on-surface)",
              }}
            />
            <div className="flex items-center justify-end gap-2.5">
              <SquircleButton
                variant="text"
                size="sm"
                onClick={() => setLuksPromptTarget(null)}
                disabled={actionBusy}
              >
                Cancel
              </SquircleButton>
              <SquircleButton
                variant="filled"
                size="sm"
                disabled={actionBusy || passphrase.length === 0}
                onClick={() => void runDeviceAction("unlock", luksPromptTarget, passphrase)}
              >
                {actionBusy ? "Unlocking..." : "Unlock"}
              </SquircleButton>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

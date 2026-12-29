import { AnimatePresence, motion } from "framer-motion";
import { ArrowUpRight, History, RefreshCw, Sparkles, X } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "../../api/tauri";
import type { UpdateCheckResult } from "../../api/types";
import { DesktopChangelogSheet } from "../modals/DesktopChangelogSheet";
import {
  THEME_MOOD_PRESETS,
  normalizeHex,
  useEffectiveReducedMotion,
  type ThemeMode,
  type ThemePreferences,
} from "../../theme/m3Theme";

interface ThemeModalProps {
  platform?: "linux" | "windows";
  open: boolean;
  prefs: ThemePreferences;
  onUpdatePrefs: (next: ThemePreferences) => void;
  onClose: () => void;
  updateStatus?: UpdateCheckResult | null;
  checkingUpdates?: boolean;
  onCheckForUpdates?: () => void;
  onOpenReleasePage?: (url: string) => void;
}

type MotionMode = "auto" | "reduced" | "full";

const SHORT_PRESET_LABELS: Record<string, string> = {
  slate: "Slate",
  burgundy: "Burgundy",
  emerald: "Moss",
  amber: "Amber",
};

function motionModeFromPref(override: boolean | null): MotionMode {
  if (override === true) return "reduced";
  if (override === false) return "full";
  return "auto";
}

function prefFromMotionMode(mode: MotionMode): boolean | null {
  if (mode === "reduced") return true;
  if (mode === "full") return false;
  return null;
}

export function ThemeModal({
  platform = "linux",
  open,
  prefs,
  onUpdatePrefs,
  onClose,
  updateStatus,
  checkingUpdates = false,
  onCheckForUpdates,
  onOpenReleasePage,
}: ThemeModalProps) {
  const reducedMotion = useEffectiveReducedMotion();
  const [hexInput, setHexInput] = useState(prefs.seedHex);
  const [sourceName, setSourceName] = useState(
    platform === "windows" ? "Windows Accent" : "pywal/matugen",
  );
  const [syncing, setSyncing] = useState(false);
  const [syncError, setSyncError] = useState<string | null>(null);
  const [changelogOpen, setChangelogOpen] = useState(false);

  useEffect(() => {
    setSourceName((cur) =>
      cur === "pywal/matugen" || cur === "Windows Accent"
        ? platform === "windows"
          ? "Windows Accent"
          : "pywal/matugen"
        : cur,
    );
  }, [platform]);

  const smoothTransition = reducedMotion
    ? { duration: 0.01 }
    : { duration: 0.24, ease: [0.22, 1, 0.36, 1] as const };

  const springTransition = reducedMotion
    ? { duration: 0.01 }
    : { type: "spring" as const, stiffness: 460, damping: 36 };

  useEffect(() => {
    setHexInput(prefs.seedHex);
  }, [open, prefs.seedHex]);

  useEffect(() => {
    if (!open || prefs.mode !== "dynamic") return;
    let cancelled = false;
    api
      .readSystemThemeInfo()
      .then((info) => {
        if (!cancelled && info) {
          setSourceName(info.source);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [open, prefs.mode]);

  const handleModeChange = async (mode: ThemeMode) => {
    setSyncError(null);
    if (mode === "custom") {
      onUpdatePrefs({
        ...prefs,
        mode: "custom",
        presetId: prefs.presetId === "wallpaper" ? "custom" : prefs.presetId,
      });
      return;
    }

    onUpdatePrefs({ ...prefs, mode: "dynamic", presetId: "wallpaper" });
    await handleSyncWallpaper();
  };

  const handleSyncWallpaper = async () => {
    setSyncing(true);
    setSyncError(null);
    try {
      const info = await api.readSystemThemeInfo();
      if (info) {
        const normalized = normalizeHex(info.hex);
        setHexInput(normalized);
        setSourceName(info.source);
        onUpdatePrefs({
          ...prefs,
          mode: "dynamic",
          seedHex: normalized,
          presetId: "wallpaper",
        });
      } else {
        setSyncError(
          platform === "windows"
            ? "Windows accent color not found in HKCU DWM registry."
            : "No pywal, matugen, or caelestia scheme file found.",
        );
      }
    } catch (err) {
      setSyncError(String(err));
    } finally {
      setSyncing(false);
    }
  };

  const handlePresetClick = (id: string, hex: string) => {
    setHexInput(hex);
    setSyncError(null);
    onUpdatePrefs({ ...prefs, mode: "custom", seedHex: hex, presetId: id });
  };

  const handleHexChange = (raw: string) => {
    setHexInput(raw);
    const cleaned = raw.trim().replace(/^#/, "");
    if (/^[0-9a-fA-F]{6}$/.test(cleaned)) {
      onUpdatePrefs({
        ...prefs,
        mode: "custom",
        seedHex: `#${cleaned.toLowerCase()}`,
        presetId: "custom",
      });
    }
  };

  const handleCommitHex = () => {
    const normalized = normalizeHex(hexInput);
    setHexInput(normalized);
    onUpdatePrefs({
      ...prefs,
      mode: "custom",
      seedHex: normalized,
      presetId: "custom",
    });
  };

  const motionMode = motionModeFromPref(prefs.reducedMotionOverride);

  return (
    <>
    <AnimatePresence>
      {open && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: reducedMotion ? 0.01 : 0.16 }}
          className="fixed inset-0 z-50 flex items-start justify-center pt-[21vh] px-4"
          style={{ backgroundColor: "rgba(0, 0, 0, 0.56)" }}
          onClick={onClose}
        >
          <motion.div
            initial={{ opacity: 0, scale: 0.97, y: 6 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 6 }}
            transition={smoothTransition}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-[430px] rounded-[24px] p-5 shadow-2xl overflow-hidden transition-colors duration-200"
            style={{
              backgroundColor: "var(--md-sys-color-surface-container-low)",
              border: "1px solid var(--md-sys-color-outline-variant)",
            }}
          >
            {/* Stationary Title Bar */}
            <div
              className="flex items-center justify-between pb-3.5"
              style={{ borderBottom: "1px solid var(--md-sys-color-outline-variant)" }}
            >
              <h2 className="text-base font-semibold tracking-tight">Appearance</h2>
              <button
                type="button"
                onClick={onClose}
                aria-label="Close appearance settings"
                className="w-7 h-7 rounded-full flex items-center justify-center cursor-pointer transition-colors hover:brightness-125"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container-high)",
                  color: "var(--md-sys-color-on-surface-variant)",
                }}
              >
                <X size={14} />
              </button>
            </div>

            {/* Color Source Section (keeps header & segmented pill anchored in place) */}
            <div className="pt-3.5 pb-3.5">
              <div
                className="text-xs font-medium mb-2.5"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                Color Source
              </div>

              <div
                className="w-full p-1 rounded-full grid grid-cols-2"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container-lowest)",
                  border: "1px solid var(--md-sys-color-outline-variant)",
                }}
              >
                {[
                  {
                    id: "dynamic" as ThemeMode,
                    label: platform === "windows" ? "System Accent" : "Wallpaper Sync",
                    icon: <Sparkles size={13} />,
                  },
                  { id: "custom" as ThemeMode, label: "Custom", icon: null },
                ].map((opt) => {
                  const active = prefs.mode === opt.id;
                  return (
                    <button
                      key={opt.id}
                      type="button"
                      onClick={() => void handleModeChange(opt.id)}
                      className="relative h-9 rounded-full flex items-center justify-center gap-1.5 text-xs font-semibold cursor-pointer transition-colors"
                      style={{
                        color: active
                          ? "var(--md-sys-color-on-primary)"
                          : "var(--md-sys-color-on-surface-variant)",
                      }}
                    >
                      {active && (
                        <motion.span
                          layoutId="appearance-color-source-pill"
                          transition={springTransition}
                          className="absolute inset-0 rounded-full"
                          style={{ backgroundColor: "var(--md-sys-color-primary)" }}
                        />
                      )}
                      <span className="relative z-10 inline-flex items-center gap-1.5">
                        {opt.icon}
                        <span>{opt.label}</span>
                      </span>
                    </button>
                  );
                })}
              </div>

              {/* Smoothly expanded/collapsed Custom Presets row (internal padding avoids jump) */}
              <AnimatePresence initial={false}>
                {prefs.mode === "custom" && (
                  <motion.div
                    key="custom-presets"
                    initial={{ opacity: 0, height: 0 }}
                    animate={{ opacity: 1, height: "auto" }}
                    exit={{ opacity: 0, height: 0 }}
                    transition={smoothTransition}
                    className="overflow-hidden"
                  >
                    <div className="grid grid-cols-4 gap-2 pt-3.5 pb-1">
                      {THEME_MOOD_PRESETS.map((preset) => {
                        const selected =
                          prefs.presetId === preset.id ||
                          prefs.seedHex.toLowerCase() === preset.hex.toLowerCase();
                        return (
                          <button
                            key={preset.id}
                            type="button"
                            onClick={() => handlePresetClick(preset.id, preset.hex)}
                            className="flex flex-col items-center gap-1.5 py-1 cursor-pointer group focus:outline-none"
                          >
                            <span
                              className="w-8 h-8 rounded-full transition-transform duration-150 group-hover:scale-105"
                              style={{
                                backgroundColor: preset.hex,
                                boxShadow: selected
                                  ? "0 0 0 2.5px var(--md-sys-color-surface-container-low), 0 0 0 4.5px var(--md-sys-color-on-surface)"
                                  : "none",
                              }}
                            />
                            <span
                              className="text-[11px] font-medium transition-colors"
                              style={{
                                color: selected
                                  ? "var(--md-sys-color-on-surface)"
                                  : "var(--md-sys-color-on-surface-variant)",
                              }}
                            >
                              {SHORT_PRESET_LABELS[preset.id] ?? preset.label}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </motion.div>
                )}
              </AnimatePresence>

              {/* Unified Swatch + Hex / Sync Row */}
              <div className="pt-3 flex items-center h-[48px]">
                <label
                  className="relative w-7 h-7 rounded-lg shrink-0 overflow-hidden cursor-pointer mr-2.5 transition-colors duration-200"
                  title={prefs.mode === "custom" ? "Pick seed color" : prefs.seedHex}
                  style={{
                    backgroundColor: prefs.seedHex,
                    border: "1px solid var(--md-sys-color-outline-variant)",
                  }}
                >
                  <input
                    type="color"
                    value={normalizeHex(hexInput)}
                    onChange={(e) => {
                      setHexInput(e.target.value);
                      onUpdatePrefs({
                        ...prefs,
                        mode: "custom",
                        seedHex: e.target.value,
                        presetId: "custom",
                      });
                    }}
                    aria-label="Pick seed color"
                    className="absolute inset-0 w-full h-full opacity-0 cursor-pointer"
                  />
                </label>

                <div className="flex-1 min-w-0 h-9 flex items-center">
                  <AnimatePresence mode="wait" initial={false}>
                    {prefs.mode === "dynamic" ? (
                      <motion.span
                        key="dynamic-readout"
                        initial={{ opacity: 0, y: 3 }}
                        animate={{ opacity: 1, y: 0 }}
                        exit={{ opacity: 0, y: -3 }}
                        transition={{ duration: reducedMotion ? 0.01 : 0.14 }}
                        className="text-xs font-mono truncate selectable-text"
                        style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                      >
                        {prefs.seedHex} · {sourceName}
                      </motion.span>
                    ) : (
                      <motion.input
                        key="custom-hex-input"
                        type="text"
                        initial={{ opacity: 0, y: 3 }}
                        animate={{ opacity: 1, y: 0 }}
                        exit={{ opacity: 0, y: -3 }}
                        transition={{ duration: reducedMotion ? 0.01 : 0.14 }}
                        value={hexInput}
                        onChange={(e) => handleHexChange(e.target.value)}
                        onBlur={handleCommitHex}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") handleCommitHex();
                        }}
                        placeholder="#5b82c4"
                        className="w-full h-9 px-3.5 rounded-xl text-sm font-mono focus:outline-none selectable-text transition-colors"
                        style={{
                          backgroundColor: "var(--md-sys-color-surface-container)",
                          color: "var(--md-sys-color-on-surface)",
                          border: "1px solid var(--md-sys-color-outline-variant)",
                        }}
                      />
                    )}
                  </AnimatePresence>
                </div>

                <AnimatePresence initial={false}>
                  {prefs.mode === "dynamic" && (
                    <motion.div
                      key="sync-pill"
                      initial={{ opacity: 0, width: 0, marginLeft: 0 }}
                      animate={{ opacity: 1, width: "auto", marginLeft: 10 }}
                      exit={{ opacity: 0, width: 0, marginLeft: 0 }}
                      transition={smoothTransition}
                      className="overflow-hidden shrink-0"
                    >
                      <button
                        type="button"
                        onClick={() => void handleSyncWallpaper()}
                        disabled={syncing}
                        className="h-8 px-3.5 rounded-full inline-flex items-center gap-1.5 text-xs font-medium cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)] disabled:opacity-60 whitespace-nowrap"
                        style={{
                          backgroundColor: "var(--md-sys-color-surface-container)",
                          color: "var(--md-sys-color-on-surface)",
                          border: "1px solid var(--md-sys-color-outline-variant)",
                        }}
                      >
                        <RefreshCw size={12} className={syncing ? "animate-spin" : ""} />
                        <span>{syncing ? "Syncing" : "Sync"}</span>
                      </button>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>

              <AnimatePresence initial={false}>
                {prefs.mode === "dynamic" && syncError && (
                  <motion.p
                    initial={{ opacity: 0, height: 0 }}
                    animate={{ opacity: 1, height: "auto" }}
                    exit={{ opacity: 0, height: 0 }}
                    transition={smoothTransition}
                    className="text-[11px] pt-1.5 overflow-hidden"
                    style={{ color: "var(--md-sys-color-error)" }}
                  >
                    {syncError}
                  </motion.p>
                )}
              </AnimatePresence>
            </div>

            {/* Bottom Motion Row */}
            <div
              className="pt-3.5 flex items-center justify-between gap-3"
              style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
            >
              <span
                className="text-sm font-medium"
                style={{ color: "var(--md-sys-color-on-surface-variant)" }}
              >
                Motion
              </span>

              <div
                className="p-0.5 rounded-full inline-flex items-center gap-0.5"
                style={{
                  backgroundColor: "var(--md-sys-color-surface-container-lowest)",
                  border: "1px solid var(--md-sys-color-outline-variant)",
                }}
              >
                {(
                  [
                    { value: "auto", label: "System" },
                    { value: "full", label: "Full" },
                    { value: "reduced", label: "Reduced" },
                  ] as const
                ).map((opt) => {
                  const active = motionMode === opt.value;
                  return (
                    <button
                      key={opt.value}
                      type="button"
                      onClick={() =>
                        onUpdatePrefs({
                          ...prefs,
                          reducedMotionOverride: prefFromMotionMode(opt.value),
                        })
                      }
                      className="relative px-3 py-1 rounded-full text-xs font-medium cursor-pointer transition-colors"
                      style={{
                        color: active
                          ? "var(--md-sys-color-on-surface)"
                          : "var(--md-sys-color-on-surface-variant)",
                      }}
                    >
                      {active && (
                        <motion.span
                          layoutId="appearance-motion-pill"
                          transition={springTransition}
                          className="absolute inset-0 rounded-full"
                          style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
                        />
                      )}
                      <span className="relative z-10">{opt.label}</span>
                    </button>
                  );
                })}
              </div>
            </div>

            {/* Version & Updates Footer */}
            <div
              className="mt-3.5 pt-3.5 flex items-center justify-between gap-3"
              style={{ borderTop: "1px solid var(--md-sys-color-outline-variant)" }}
            >
              <div className="min-w-0">
                <div className="text-xs font-medium">
                  Foldblock {updateStatus ? `v${updateStatus.current_version}` : ""}
                </div>
                <div
                  className="text-[11px] truncate"
                  style={{ color: "var(--md-sys-color-on-surface-variant)" }}
                >
                  {checkingUpdates
                    ? "Checking GitHub Releases..."
                    : !updateStatus || updateStatus.checked_at_unix === 0
                      ? "Release check ready"
                      : updateStatus.source === "disabled"
                        ? "Disabled via FOLDBLOCK_NO_UPDATE_CHECK"
                        : updateStatus.source === "offline"
                          ? "Offline or GitHub unreachable"
                          : updateStatus.update_available && updateStatus.latest_version
                            ? `v${updateStatus.latest_version} available`
                            : "Up to date"}
                </div>
              </div>

              <div className="flex flex-col items-end gap-1.5 shrink-0">
                <div className="flex items-center gap-1.5">
                  {updateStatus?.update_available && updateStatus.release_url && (
                    <button
                      type="button"
                      onClick={() => onOpenReleasePage?.(updateStatus.release_url!)}
                      className="h-8 px-3 rounded-full inline-flex items-center gap-1 text-xs font-medium cursor-pointer transition-colors hover:brightness-110"
                      style={{
                        backgroundColor: "var(--md-sys-color-primary-container)",
                        color: "var(--md-sys-color-on-primary-container)",
                      }}
                    >
                      <span>Release</span>
                      <ArrowUpRight size={12} />
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => onCheckForUpdates?.()}
                    disabled={checkingUpdates || updateStatus?.source === "disabled"}
                    className="h-8 px-3 rounded-full inline-flex items-center gap-1.5 text-xs font-medium cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)] disabled:opacity-55"
                    style={{
                      backgroundColor: "var(--md-sys-color-surface-container)",
                      color: "var(--md-sys-color-on-surface)",
                      border: "1px solid var(--md-sys-color-outline-variant)",
                    }}
                  >
                    <RefreshCw size={12} className={checkingUpdates ? "animate-spin" : ""} />
                    <span>Check for updates</span>
                  </button>
                </div>
                <button
                  type="button"
                  onClick={() => setChangelogOpen(true)}
                  className="h-7 px-3 rounded-full inline-flex items-center gap-1.5 text-[11.5px] font-medium cursor-pointer transition-colors hover:bg-[var(--md-sys-color-surface-container-high)]"
                  style={{
                    color: "var(--md-sys-color-on-surface-variant)",
                  }}
                >
                  <History size={12} />
                  <span>View changelog</span>
                </button>
              </div>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
    <DesktopChangelogSheet
      open={changelogOpen}
      onClose={() => setChangelogOpen(false)}
    />
    </>
  );
}

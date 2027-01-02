import { ArrowUpRight, FolderLock, History, RefreshCw, ShieldAlert } from "lucide-react";
import { useState } from "react";
import type { UpdateCheckResult } from "../api/types";
import { THEME_MOOD_PRESETS, type ThemePreferences } from "../theme/m3Theme";
import { AndroidChangelogSheet } from "./AndroidChangelogSheet";

interface AndroidSettingsViewProps {
  prefs: ThemePreferences;
  onUpdatePrefs: (next: ThemePreferences) => void;
  updateStatus: UpdateCheckResult | null;
  checkingUpdates: boolean;
  onCheckForUpdates: () => void;
  onOpenReleasePage: (url: string) => void;
  onRequestAllFilesAccess: () => void;
  onRegisterBackHandler?: (fn: (() => boolean) | null) => void;
}

export function AndroidSettingsView({
  prefs,
  onUpdatePrefs,
  updateStatus,
  checkingUpdates,
  onCheckForUpdates,
  onOpenReleasePage,
  onRequestAllFilesAccess,
  onRegisterBackHandler,
}: AndroidSettingsViewProps) {
  const [changelogOpen, setChangelogOpen] = useState(false);

  return (
    <div className="flex-1 min-h-0 overflow-y-auto px-4 pt-2 pb-6 space-y-4">
      {/* Theme Section */}
      <section
        className="rounded-[24px] p-4 space-y-3"
        style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
      >
        <h2 className="text-sm font-semibold">Theme &amp; Motion</h2>
        <div className="grid grid-cols-4 gap-2">
          {THEME_MOOD_PRESETS.map((preset) => {
            const active = prefs.seedHex.toLowerCase() === preset.hex.toLowerCase();
            return (
              <button
                key={preset.id}
                type="button"
                onClick={() =>
                  onUpdatePrefs({
                    ...prefs,
                    mode: "custom",
                    presetId: preset.id,
                    seedHex: preset.hex,
                  })
                }
                className="flex flex-col items-center gap-1.5 py-1.5 rounded-2xl cursor-pointer"
                style={{
                  backgroundColor: active
                    ? "var(--md-sys-color-surface-container-high)"
                    : "transparent",
                }}
              >
                <span
                  className="w-8 h-8 rounded-full"
                  style={{
                    backgroundColor: preset.hex,
                    boxShadow: active
                      ? "0 0 0 2px var(--md-sys-color-surface-container-low), 0 0 0 4px var(--md-sys-color-on-surface)"
                      : "none",
                  }}
                />
                <span className="text-[11px] font-medium">{preset.label}</span>
              </button>
            );
          })}
        </div>

        <button
          type="button"
          onClick={() =>
            onUpdatePrefs({
              ...prefs,
              reducedMotionOverride: prefs.reducedMotionOverride === true ? null : true,
            })
          }
          className="w-full h-11 px-3.5 rounded-2xl flex items-center justify-between text-xs font-medium cursor-pointer"
          style={{ backgroundColor: "var(--md-sys-color-surface-container)" }}
        >
          <span>Reduce motion</span>
          <span
            className="px-2.5 py-0.5 rounded-full text-[11px]"
            style={{
              backgroundColor:
                prefs.reducedMotionOverride === true
                  ? "var(--md-sys-color-primary)"
                  : "var(--md-sys-color-surface-container-highest)",
              color:
                prefs.reducedMotionOverride === true
                  ? "var(--md-sys-color-on-primary)"
                  : "var(--md-sys-color-on-surface-variant)",
            }}
          >
            {prefs.reducedMotionOverride === true ? "On" : "Auto"}
          </span>
        </button>
      </section>

      {/* Update Check */}
      <section
        className="rounded-[24px] p-4 space-y-3"
        style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
      >
        <div className="flex items-center justify-between gap-2">
          <div className="min-w-0">
            <h2 className="text-sm font-semibold">Updates</h2>
            <p className="text-[11px]" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              Current version: v{updateStatus?.current_version ?? "0.6.1"}
            </p>
          </div>
          <button
            type="button"
            disabled={checkingUpdates}
            onClick={onCheckForUpdates}
            className="h-9 px-3.5 rounded-full inline-flex items-center gap-1.5 text-xs font-medium cursor-pointer shrink-0 active:scale-95 transition-transform disabled:opacity-70"
            style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
          >
            <RefreshCw size={13} className={checkingUpdates ? "animate-spin" : ""} />
            <span>{checkingUpdates ? "Checking..." : "Check for updates"}</span>
          </button>
        </div>

        {!checkingUpdates &&
          updateStatus?.update_available &&
          updateStatus.latest_version &&
          updateStatus.release_url && (
            <button
              type="button"
              onClick={() => onOpenReleasePage(updateStatus.release_url!)}
              className="w-full h-11 px-3.5 rounded-2xl flex items-center justify-between text-xs font-semibold cursor-pointer active:scale-[0.99] transition-transform"
              style={{
                backgroundColor: "var(--md-sys-color-primary-container)",
                color: "var(--md-sys-color-on-primary-container)",
              }}
            >
              <span>Update v{updateStatus.latest_version} available</span>
              <ArrowUpRight size={15} />
            </button>
          )}

        {!checkingUpdates &&
          updateStatus &&
          !updateStatus.update_available &&
          updateStatus.checked_at_unix > 0 && (
            <div
              role="status"
              className="rounded-2xl px-3 py-2 text-[11.5px] font-medium flex items-center gap-2"
              style={{
                backgroundColor: "var(--md-sys-color-surface-container-high)",
                color:
                  updateStatus.source === "offline"
                    ? "var(--md-sys-color-warning)"
                    : "var(--md-sys-color-success)",
              }}
            >
              <span
                className="w-2 h-2 rounded-full shrink-0"
                style={{
                  backgroundColor:
                    updateStatus.source === "offline"
                      ? "var(--md-sys-color-warning)"
                      : "var(--md-sys-color-success)",
                }}
              />
              <span>
                {updateStatus.source === "offline"
                  ? "Couldn't check for updates (offline)"
                  : updateStatus.source === "disabled"
                    ? "Update checks disabled"
                    : `Up to date (v${updateStatus.current_version})`}
              </span>
            </div>
          )}

        <button
          type="button"
          onClick={() => setChangelogOpen(true)}
          className="w-full h-10 px-3.5 rounded-2xl flex items-center justify-center gap-2 text-xs font-medium cursor-pointer active:scale-[0.99] transition-transform"
          style={{
            backgroundColor: "var(--md-sys-color-surface-container)",
            color: "var(--md-sys-color-on-surface)",
          }}
        >
          <History size={14} style={{ color: "var(--md-sys-color-primary)" }} />
          <span>View changelog</span>
        </button>
      </section>

      {/* Storage Permission Shortcut */}
      <section
        className="rounded-[24px] p-4 flex items-center justify-between gap-3"
        style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
      >
        <div className="flex items-center gap-3 min-w-0">
          <FolderLock size={19} style={{ color: "var(--md-sys-color-primary)" }} className="shrink-0" />
          <div className="min-w-0">
            <div className="text-sm font-semibold">All files access</div>
            <div className="text-[11px]" style={{ color: "var(--md-sys-color-on-surface-variant)" }}>
              MANAGE_EXTERNAL_STORAGE (sideload APK)
            </div>
          </div>
        </div>
        <button
          type="button"
          onClick={onRequestAllFilesAccess}
          className="h-9 px-3 rounded-full text-xs font-medium cursor-pointer shrink-0"
          style={{ backgroundColor: "var(--md-sys-color-surface-container-high)" }}
        >
          Manage
        </button>
      </section>

      {/* Single Static Root & Restrictions Explanation Card */}
      <section
        className="rounded-[24px] p-4 space-y-2.5"
        style={{ backgroundColor: "var(--md-sys-color-surface-container-low)" }}
      >
        <div className="flex items-center gap-2">
          <ShieldAlert size={17} style={{ color: "var(--md-sys-color-tertiary)" }} />
          <h2 className="text-sm font-semibold">What Android hides without root</h2>
        </div>
        <p
          className="text-xs leading-relaxed"
          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
        >
          On non-rooted Android 11+ devices, the operating system strictly blocks unprivileged apps from inspecting:
        </p>
        <ul
          className="text-xs space-y-1.5 list-disc pl-5 leading-relaxed"
          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
        >
          <li>
            <strong>Other apps&apos; private data:</strong>{" "}
            <code className="font-mono">Android/data</code>,{" "}
            <code className="font-mono">Android/obb</code>, and{" "}
            <code className="font-mono">/data/data</code>.
          </li>
          <li>
            <strong>System &amp; vendor partitions:</strong>{" "}
            <code className="font-mono">/system</code>,{" "}
            <code className="font-mono">/vendor</code>,{" "}
            <code className="font-mono">/proc</code>, and{" "}
            <code className="font-mono">/sys</code>.
          </li>
          <li>
            <strong>Raw block devices &amp; SMART telemetry:</strong> Kernel disk nodes and flash wear counters.
          </li>
        </ul>
        <p
          className="text-[11px] leading-relaxed pt-1"
          style={{ color: "var(--md-sys-color-on-surface-variant)" }}
        >
          Foldblock hard-skips these folders to stay fast and shows the partition gap honestly on Overview and Analyzer.
        </p>
      </section>

      {/* About */}
      <section
        className="rounded-[24px] p-4 space-y-1 text-xs"
        style={{
          backgroundColor: "var(--md-sys-color-surface-container-low)",
          color: "var(--md-sys-color-on-surface-variant)",
        }}
      >
        <div className="text-sm font-semibold" style={{ color: "var(--md-sys-color-on-surface)" }}>
          About Foldblock
        </div>
        <p>Isolated Android v1 GUI build (pure shared-storage analyzer, no background daemons or CLI).</p>
        <p className="text-[11px]">License: MIT OR Apache-2.0</p>
      </section>

      <AndroidChangelogSheet
        open={changelogOpen}
        onClose={() => setChangelogOpen(false)}
        onRegisterBackHandler={onRegisterBackHandler}
      />
    </div>
  );
}

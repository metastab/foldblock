export interface DesktopChangelogEntry {
  version: string;
  date: string;
  summary: string[];
  details: string;
}

/** Bundled offline release notes shared in format with Foldblock Android (newest first). */
export const DESKTOP_CHANGELOG: DesktopChangelogEntry[] = [
  {
    version: "v0.5.1",
    date: "Dec 29, 2026",
    summary: [
      "Desktop: Docked pure-quad (0px radius) Local Treemap below the Files table in Analyzer Standard mode with hover sync.",
      "Desktop: Replaced Table | Treemap below Rescan with Standard | Advanced Map (fullscreen DPR-scaled HTML5 canvas).",
      "Desktop: Added noise-filtered Recent Files on Overview from the existing scan index (zero second disk walk).",
      "Desktop: Added lazy media thumbnails, custom color-coded format icons, cached app/installer icons, and 75vh View changelog sheet.",
    ],
    details:
      "Brought the proven Android v2 visualization and UX upgrades to Foldblock Desktop (Windows & Linux) while keeping the Android build and fast NTFS/Linux backends completely intact. Analyzer Standard mode now stacks the Files table above a strictly contained pure-quad Local Treemap synchronized on hover and selection. Fullscreen Advanced Map uses an offscreen cached canvas, bounded traversal (25,000 visits/folder), and 16 px² leaf quad budgeting for ~850k-file drives with floating hover tooltips, double-click zoom, and Esc exit. Overview adds Recent files with a View all modal and desktop action menu, Apps/Analyzer/Recent load icons and thumbnails lazily via IntersectionObserver, and Settings adds this animated 75vh Changelog sheet.",
  },
  {
    version: "v0.4.7",
    date: "Dec 29, 2026",
    summary: [
      "Android: Added fullscreen WinDirStat-style Advanced Treemap mode (`<canvas>`).",
      "Android: Added Recent Files section on Overview with quick file actions.",
      "Android: Added real app/APK icons in Cleanup and lazy media thumbnails in Analyzer & Recent.",
      "Android: Added custom color-coded file-format icons, offline 75vh Changelog sheet, and removed redundant top banners.",
    ],
    details:
      "Replaced Gap Breakdown with a DPR-scaled HTML5 canvas Advanced Map featuring nested folder borders, color-coded inner file quads, leaf quad budgeting, diagonal-hatched Apps/System gap block, legend popover, and tap inspection pill. Piggybacked a bounded top-20 Recent Files heap directly on the existing Android scan index (zero second disk walk). Added thread-safe Kotlin LruCaches and background extraction for app icons, uninstalled APK archive icons, and 128×128 WebP media thumbnails loaded lazily via IntersectionObserver.",
  },
  {
    version: "v0.4.5",
    date: "Dec 28, 2026",
    summary: [
      "Replaced default Android launcher icon & splash screen with Foldblock's split-block logo.",
      "Fixed Settings update check on Android with native TLS and clear status pills.",
      "Eliminated Android Cleanup tab freeze with background threads, caching, and pagination.",
      "Fixed Analyzer treemap bottom clipping with strict bounds clamping.",
    ],
    details:
      "Generated adaptive foreground/background/monochrome icons and Android 12+ splash drawables strictly inside the 66dp safe zone. Offloaded StorageStatsManager, PackageManager, and MediaStore bridge calls onto a daemon thread pool, lifted Cleanup state across tab switches with post-paint loading skeletons, replaced curl with native HttpsURLConnection on Android, and removed the hardcoded 300px minimum height that cropped compact treemap tiles.",
  },
  {
    version: "v0.4.3",
    date: "Dec 27, 2026",
    summary: [
      "Added Android Pass 1 Public Storage Junk Scanner across 7 safe categories.",
      "Added Pass 2 3-tier exact duplicate finder (size -> 24 KB BLAKE3 -> full BLAKE3).",
      "Added MediaStore Gallery sync after deletions to prevent ghost thumbnails.",
      "Added read-only App Caches card inside Cleanup with Usage Access support.",
    ],
    details:
      "Expanded the isolated Android cleanup engine with safeguards protecting active WhatsApp msgstore databases, the newest dated backup, .nomedia files, standard root directories, and Download PDFs/ZIPs. Duplicate grouping uses pure-Rust BLAKE3 with smart keep ranking and per-group keep overrides.",
  },
  {
    version: "v0.4.0",
    date: "Dec 27, 2026",
    summary: [
      "Initial isolated Foldblock Android v1 GUI APK (arm64-v8a).",
      "Added honest Scanned vs. Apps / System / Restricted partition gap breakdown.",
      "Built bounded iterative public-storage walker with hard-skip safety.",
      "Added Material 3 mobile-first 4-tab layout with hardware back support.",
    ],
    details:
      "Introduced a standalone mobile-first Tauri v2 shell scoped strictly to public shared storage (/storage/emulated/0) via MANAGE_EXTERNAL_STORAGE. Hard-skips restricted system directories without root while keeping desktop Linux and Windows builds completely isolated.",
  },
];

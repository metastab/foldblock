export interface AndroidChangelogEntry {
  version: string;
  date: string;
  summary: string[];
  details: string;
}

/** Bundled offline release notes for Foldblock Android (newest first). */
export const ANDROID_CHANGELOG: AndroidChangelogEntry[] = [
  {
    version: "v0.5.3",
    date: "Jan 1, 2027",
    summary: [
      "Redesigned landing page: removed bottom nav bar and added top pill search bar + left slide-out drawer.",
      "Added instant real-time file search over the cached scan index with lazy thumbnails and file actions.",
      "Rounded storage header up to marketed flash tiers (e.g., 128 GB) while keeping Free space honest and untouched.",
      "Redesigned Recent into a horizontally scrollable square (~30vw) carousel with stricter dotfile/cache filtering.",
      "Added clamped-scale 6-category pure-quad treemap (Downloads, Images, Videos, Audio, Documents, Apps).",
    ],
    details:
      "Removed the bottom navigation bar to reclaim vertical space and introduced a full-width top search bar pill (`≡` left, `Search files...`, `🔍` right) with a swipe-to-dismiss left navigation drawer and an instant search overlay querying the cached in-memory scan index. Cleaned up Overview by removing the \"Public storage only\" banner and analyzer launch button, snapping total storage up to standard marketed flash tiers (32 GB–2 TB) while absorbing the rounding delta into Restricted / System / App. Upgraded Recent to up to 20 square 30vw cards with stricter filtering against dotfiles, hidden dot-directories, cache dirs, and temp/log/backup/.nomedia files. Added a 6-category pure-quad treemap using [0.3, 1.0] clamped weights with real byte sizes and tap-to-browse filtered lists (or deep-link to App Caches for Apps).",
  },
  {
    version: "v0.5.1",
    date: "Dec 29, 2026",
    summary: [
      "Switched Android CI release signing to a persistent keystore with SHA-256 verification.",
      "Added signing certificate mismatch detection to APK inspection.",
    ],
    details:
      "Replaced ephemeral CI keystores with persistent release signing so future APK updates install seamlessly in place without signature conflicts. Desktop (Windows & Linux) also received UI v2 & Advanced Treemap in this release.",
  },
  {
    version: "v0.4.7",
    date: "Dec 29, 2026",
    summary: [
      "Added fullscreen WinDirStat-style Advanced Treemap mode (`<canvas>`).",
      "Added Recent Files section on Overview with quick file actions.",
      "Added real app/APK icons in Cleanup and lazy media thumbnails in Analyzer & Recent.",
      "Added custom color-coded file-format icons and offline 75vh Changelog bottom sheet.",
      "Removed the redundant \"Public storage only\" top banner from Analyzer and Cleanup.",
    ],
    details:
      "Replaced Gap Breakdown with a DPR-scaled HTML5 canvas Advanced Map featuring nested folder borders, color-coded inner file quads, leaf quad budgeting, diagonal-hatched Apps/System gap block, legend popover, and tap inspection pill. Piggybacked a bounded top-20 Recent Files heap directly on the existing Android scan index (zero second disk walk). Added thread-safe Kotlin LruCaches and background extraction for app icons, uninstalled APK archive icons, and 128×128 WebP media thumbnails loaded lazily via IntersectionObserver.",
  },
  {
    version: "v0.4.5",
    date: "Dec 28, 2026",
    summary: [
      "Replaced default launcher icon & Android 12+ splash with Foldblock's split-block logo.",
      "Fixed Settings update check on Android with native TLS and clear status pills.",
      "Eliminated Cleanup tab UI freeze with background threads, caching, and pagination.",
      "Fixed Analyzer treemap bottom clipping with pure quad tiles and strict bounds clamping.",
    ],
    details:
      "Generated adaptive foreground/background/monochrome icons and Android 12+ splash drawables strictly inside the 66dp safe zone. Offloaded StorageStatsManager, PackageManager, and MediaStore bridge calls onto a daemon thread pool, lifted Cleanup state across tab switches with post-paint loading skeletons, replaced curl with Android's native HttpsURLConnection for update checks, and removed the hardcoded 300px minimum height that cropped mobile treemap tiles.",
  },
  {
    version: "v0.4.3",
    date: "Dec 27, 2026",
    summary: [
      "Added Pass 1 Public Storage Junk Scanner across 7 safe, toggleable categories.",
      "Added Pass 2 3-tier exact duplicate finder (size -> 24 KB BLAKE3 -> full BLAKE3).",
      "Added MediaStore Gallery sync after deletions to prevent ghost thumbnails.",
      "Added read-only App Caches card inside Cleanup with Usage Access support.",
    ],
    details:
      "Expanded the isolated Android cleanup engine with strict safeguards protecting active WhatsApp msgstore databases, the newest dated backup, .nomedia files, standard root directories, and Download PDFs/ZIPs. Duplicate grouping uses pure-Rust BLAKE3 with smart keep ranking (Camera > Screenshots > Pictures > Documents > Download > Telegram > Sent) and per-group keep overrides. The App Caches card opens Android's native App Info screen and falls back gracefully when Usage Access is denied.",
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
      "Introduced a standalone mobile-first Tauri v2 shell scoped strictly to public shared storage (/storage/emulated/0) via MANAGE_EXTERNAL_STORAGE. Hard-skips Android/data, Android/obb, /data, /proc, /sys, /system, and /vendor without root. Features Overview storage telemetry, read-only removable volume detection, Analyzer touch cards with FileProvider Open/Share bottom sheets, and adaptive Material 3 dark themes.",
  },
];

export interface AndroidChangelogEntry {
  version: string;
  date: string;
  headline: string;
  changes: string[];
}

/** Simple, plain-English offline changelog for Foldblock Android (newest first). */
export const ANDROID_CHANGELOG: AndroidChangelogEntry[] = [
  {
    version: "v0.6.1",
    date: "Jan 2, 2027",
    headline: "Fixed pop-up sheets, Advanced Map, and cleaner category tiles",
    changes: [
      "Fixed What's New and file action menus opening off-screen.",
      "Fixed Advanced Map stretching across multiple screens—now fits fullscreen cleanly.",
      "Simplified Category tiles to show just a crisp centered icon (with an Android bot for Apps) and size.",
      "Added breathing room below the top search bar on Overview.",
    ],
  },
  {
    version: "v0.6.0",
    date: "Jan 2, 2027",
    headline: "Sharper look, smooth swipes, and instant launch",
    changes: [
      "Opens right away with your latest photos, downloads, and categories ready immediately.",
      "Swipe left or right to glide between Overview, Analyzer, Cleanup, and Settings.",
      "Swipe right from the left edge to pull open the menu smoothly.",
      "Sharp, solid-color file icons and storage bar with clean square swatches.",
      "Tap anywhere on the Internal Storage card to jump straight into Analyzer.",
      "Long filenames trim in the middle so file extensions always stay visible.",
      "Scrollbars are completely hidden for a cleaner look.",
    ],
  },
  {
    version: "v0.5.3",
    date: "Jan 1, 2027",
    headline: "A brand-new home screen",
    changes: [
      "Replaced the bottom bar with a top search bar and slide-out menu.",
      "Added instant search across your scanned files.",
      "Added a sideways-scrolling row of square Recent file cards.",
      "Added the 6-category colored map (Downloads, Images, Videos, Audio, Documents, Apps).",
      "Rounded total storage to your phone's real capacity while keeping Free space accurate.",
    ],
  },
  {
    version: "v0.5.1",
    date: "Dec 29, 2026",
    headline: "Smoother updates in place",
    changes: [
      "Locked future Android releases to one permanent signing key so updates install cleanly.",
      "Detects older mismatched APK copies before installing.",
    ],
  },
  {
    version: "v0.4.7",
    date: "Dec 29, 2026",
    headline: "Advanced Map and real icons",
    changes: [
      "Added fullscreen Advanced Map view to see every folder and file type at a glance.",
      "Added Recent Files on Overview with quick open, share, and delete actions.",
      "Added real app icons, APK icons, photo/video thumbnails, and custom file icons.",
      "Added this in-app Changelog sheet under Settings.",
    ],
  },
  {
    version: "v0.4.5",
    date: "Dec 28, 2026",
    headline: "Faster cleanup and new icon",
    changes: [
      "Added the Foldblock app icon and Android 12+ splash screen.",
      "Fixed Check for Updates in Settings.",
      "Fixed Cleanup freezing when opening or expanding large lists.",
      "Fixed the bottom of the Analyzer map getting cut off.",
    ],
  },
  {
    version: "v0.4.3",
    date: "Dec 27, 2026",
    headline: "Junk cleaner and duplicates",
    changes: [
      "Added safe Junk Cleaner covering thumbnails, trash, logs, old backups, and APKs.",
      "Added exact Duplicate File Finder that suggests which copy to keep.",
      "Added the App Caches card inside Cleanup.",
      "Gallery refreshes automatically after you delete media files.",
    ],
  },
  {
    version: "v0.4.0",
    date: "Dec 27, 2026",
    headline: "First Foldblock Android release",
    changes: [
      "Initial Android app for browsing and analyzing shared phone storage.",
      "Shows scanned public files honestly alongside System and Free space.",
      "Includes Analyzer folder drill-down with Open, Share, Details, and Delete.",
    ],
  },
];

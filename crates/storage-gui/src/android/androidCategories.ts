import type { FsNode, ScanReport } from "../api/types";
import { getExtensionLower } from "./androidFileTypes";
import {
  ANDROID_PRIMARY_ROOT,
  nodeIsRestricted,
  normalizePosixPath,
  type AndroidAppCachesResponse,
  type AndroidMediaStoreOverview,
} from "./androidHelpers";

const DECIMAL_GB = 1_000_000_000;
const DECIMAL_TB = 1_000 * DECIMAL_GB;

/** Standard Android marketed flash-storage tiers in decimal bytes. */
const MARKETED_FLASH_TIERS_BYTES = [
  32 * DECIMAL_GB,
  64 * DECIMAL_GB,
  128 * DECIMAL_GB,
  256 * DECIMAL_GB,
  512 * DECIMAL_GB,
  DECIMAL_TB,
  2 * DECIMAL_TB,
] as const;

export interface MarketedStorageBreakdown {
  marketedTotal: number;
  reportedTotal: number;
  roundingDelta: number;
  displayedUsed: number;
  scannedPublic: number;
  restrictedBytes: number;
  freeBytes: number;
  scannedPct: number;
  restrictedPct: number;
  freePct: number;
  usedPctRounded: number;
}

/**
 * Snaps `reportedTotal` up to the nearest marketed flash tier while keeping `Free`
 * space untouched and absorbing the rounding delta into `Restricted / System / App`.
 *
 * Invariant: `scannedPublic + restrictedBytes + freeBytes === marketedTotal`.
 */
export function computeMarketedStorage(
  reportedTotalRaw: number,
  reportedUsedRaw: number,
  reportedFreeRaw: number,
  scannedPublicRaw: number,
  hasScan: boolean,
): MarketedStorageBreakdown {
  const reportedTotal = Math.max(0, reportedTotalRaw);
  const freeBytes = Math.max(0, Math.min(reportedFreeRaw, reportedTotal > 0 ? reportedTotal : reportedFreeRaw));
  const effectiveUsed =
    reportedTotal > 0
      ? Math.max(0, reportedTotal - freeBytes)
      : Math.max(0, reportedUsedRaw);

  const marketedTotal =
    reportedTotal <= 0
      ? 0
      : (MARKETED_FLASH_TIERS_BYTES.find((tier) => tier >= reportedTotal) ?? reportedTotal);

  const roundingDelta = Math.max(0, marketedTotal - reportedTotal);
  const displayedUsed = effectiveUsed + roundingDelta;
  const scannedPublic = hasScan ? Math.max(0, Math.min(scannedPublicRaw, effectiveUsed)) : 0;
  const restrictedBytes = Math.max(0, effectiveUsed - scannedPublic) + roundingDelta;

  const scannedPct =
    marketedTotal > 0 && hasScan ? Math.min(100, (scannedPublic / marketedTotal) * 100) : 0;
  const restrictedPct =
    marketedTotal > 0 ? Math.min(100 - scannedPct, (restrictedBytes / marketedTotal) * 100) : 0;
  const freePct = marketedTotal > 0 ? Math.max(0, 100 - scannedPct - restrictedPct) : 0;
  const usedPctRounded = marketedTotal > 0 ? Math.round((displayedUsed / marketedTotal) * 100) : 0;

  return {
    marketedTotal,
    reportedTotal,
    roundingDelta,
    displayedUsed,
    scannedPublic,
    restrictedBytes,
    freeBytes,
    scannedPct,
    restrictedPct,
    freePct,
    usedPctRounded,
  };
}

export function formatMarketedTier(bytes: number): string {
  if (bytes <= 0) return "0 GB";
  if (bytes >= DECIMAL_TB) {
    const tb = bytes / DECIMAL_TB;
    return Number.isInteger(tb) ? `${tb} TB` : `${tb.toFixed(1)} TB`;
  }
  const gb = bytes / DECIMAL_GB;
  return Number.isInteger(gb) ? `${gb} GB` : `${gb.toFixed(1)} GB`;
}

export type AndroidCategoryId =
  | "downloads"
  | "images"
  | "videos"
  | "audio"
  | "documents"
  | "apps";

export type AndroidFileCategoryId = Exclude<AndroidCategoryId, "apps">;

export interface AndroidCategoryMeta {
  id: AndroidCategoryId;
  label: string;
  color: string;
  iconBg: string;
}

export const ANDROID_CATEGORIES: readonly AndroidCategoryMeta[] = [
  { id: "downloads", label: "Downloads", color: "#C85A17", iconBg: "rgba(0,0,0,0.24)" },
  { id: "images", label: "Images", color: "#0F8A64", iconBg: "rgba(0,0,0,0.24)" },
  { id: "videos", label: "Videos", color: "#3B3E9E", iconBg: "rgba(0,0,0,0.24)" },
  { id: "audio", label: "Audio", color: "#6D2FA3", iconBg: "rgba(0,0,0,0.24)" },
  { id: "documents", label: "Documents", color: "#B57C14", iconBg: "rgba(0,0,0,0.24)" },
  { id: "apps", label: "Apps", color: "#0E7B9F", iconBg: "rgba(0,0,0,0.24)" },
] as const;

const CAT_IMAGE_EXTS = new Set(["jpg", "jpeg", "png", "webp", "gif", "heic", "bmp", "svg"]);
const CAT_VIDEO_EXTS = new Set(["mp4", "mkv", "mov", "avi", "webm", "3gp"]);
const CAT_AUDIO_EXTS = new Set(["mp3", "m4a", "flac", "wav", "ogg", "aac", "opus"]);
const CAT_DOC_EXTS = new Set([
  "pdf",
  "doc",
  "docx",
  "ppt",
  "pptx",
  "xls",
  "xlsx",
  "csv",
  "txt",
  "md",
  "rtf",
  "odt",
]);

export interface AndroidIndexedFile {
  path: string;
  name: string;
  nameLower: string;
  parentFolder: string;
  sizeBytes: number;
  mtimeEpochMs: number;
  extension: string | null;
  extLower: string;
}

export interface AndroidCategoryEntry {
  id: AndroidCategoryId;
  label: string;
  color: string;
  /** Real byte size for display (`null` when unavailable, e.g. Apps without Usage Access). */
  realBytes: number | null;
  /** Clamped weight in `[0.3, 1.0]` used strictly for treemap layout math. */
  weight: number;
  fileCount: number | null;
  subtitle?: string;
}

export interface AndroidScanFileIndex {
  allFiles: AndroidIndexedFile[];
  byCategory: Record<AndroidFileCategoryId, AndroidIndexedFile[]>;
  categoryBytes: Record<AndroidFileCategoryId, number>;
}

const EMPTY_INDEX: AndroidScanFileIndex = {
  allFiles: [],
  byCategory: {
    downloads: [],
    images: [],
    videos: [],
    audio: [],
    documents: [],
  },
  categoryBytes: {
    downloads: 0,
    images: 0,
    videos: 0,
    audio: 0,
    documents: 0,
  },
};

function parentLabelFromRoot(normRoot: string, fullPath: string): string {
  const idx = fullPath.lastIndexOf("/");
  if (idx <= 0) return "Shared Storage";
  const parent = fullPath.slice(0, idx);
  if (parent === normRoot) return "Shared Storage";
  if (parent.startsWith(`${normRoot}/`)) {
    return parent.slice(normRoot.length + 1);
  }
  return parent.split("/").pop() || "Shared Storage";
}

/**
 * Single-pass in-memory indexer over the already-scanned `ScanReport.tree`.
 * Performs zero disk I/O and powers both instant search and the 6-category treemap.
 */
export function buildAndroidFileIndex(report: ScanReport | null): AndroidScanFileIndex {
  if (!report) return EMPTY_INDEX;
  const normRoot = normalizePosixPath(report.root || ANDROID_PRIMARY_ROOT);
  const downloadPrefix = `${normalizePosixPath(`${normRoot}/Download`).toLowerCase()}/`;
  const downloadDirExact = normalizePosixPath(`${normRoot}/Download`).toLowerCase();
  const skipped = new Set(report.skipped_paths ?? []);

  const allFiles: AndroidIndexedFile[] = [];
  const byCategory: Record<AndroidFileCategoryId, AndroidIndexedFile[]> = {
    downloads: [],
    images: [],
    videos: [],
    audio: [],
    documents: [],
  };
  const categoryBytes: Record<AndroidFileCategoryId, number> = {
    downloads: 0,
    images: 0,
    videos: 0,
    audio: 0,
    documents: 0,
  };

  const stack: FsNode[] = [report.tree];
  while (stack.length > 0) {
    const node = stack.pop()!;
    if (nodeIsRestricted(node, skipped)) continue;
    if (node.is_dir) {
      for (let i = 0; i < node.children.length; i += 1) {
        stack.push(node.children[i]);
      }
      continue;
    }

    const sizeBytes = Math.max(node.allocated_bytes, node.apparent_bytes);
    const extLower = getExtensionLower(node.name, node.extension);
    const item: AndroidIndexedFile = {
      path: node.path,
      name: node.name,
      nameLower: node.name.toLowerCase(),
      parentFolder: parentLabelFromRoot(normRoot, node.path),
      sizeBytes,
      mtimeEpochMs: node.mtime_epoch > 0 ? node.mtime_epoch * 1000 : 0,
      extension: node.extension,
      extLower,
    };
    allFiles.push(item);

    const pathLower = node.path.toLowerCase();
    if (pathLower.startsWith(downloadPrefix) || pathLower === downloadDirExact) {
      byCategory.downloads.push(item);
      categoryBytes.downloads += sizeBytes;
    }
    if (CAT_IMAGE_EXTS.has(extLower)) {
      byCategory.images.push(item);
      categoryBytes.images += sizeBytes;
    } else if (CAT_VIDEO_EXTS.has(extLower)) {
      byCategory.videos.push(item);
      categoryBytes.videos += sizeBytes;
    } else if (CAT_AUDIO_EXTS.has(extLower)) {
      byCategory.audio.push(item);
      categoryBytes.audio += sizeBytes;
    } else if (CAT_DOC_EXTS.has(extLower)) {
      byCategory.documents.push(item);
      categoryBytes.documents += sizeBytes;
    }
  }

  return { allFiles, byCategory, categoryBytes };
}

/**
 * Computes the 6 category tiles with `[0.3, 1.0]` clamped-scale weights so small
 * categories stay legible and tappable alongside multi-GB media categories.
 */
export function computeClampedCategoryEntries(
  index: AndroidScanFileIndex,
  hasScan: boolean,
  appsSummary: AndroidAppCachesResponse | null,
  liveMediaStore?: AndroidMediaStoreOverview | null,
): AndroidCategoryEntry[] {
  const appsHasSizes = Boolean(appsSummary?.hasUsageStats && appsSummary?.statsSupported);
  const appsTotalBytes = appsHasSizes
    ? (appsSummary?.apps ?? []).reduce(
        (sum, app) => sum + app.appBytes + app.dataBytes + app.cacheBytes,
        0,
      )
    : null;

  const raw: { id: AndroidCategoryId; label: string; color: string; realBytes: number | null; fileCount: number | null; subtitle?: string }[] =
    ANDROID_CATEGORIES.map((meta) => {
      if (meta.id === "apps") {
        return {
          id: meta.id,
          label: meta.label,
          color: meta.color,
          realBytes: appsTotalBytes,
          fileCount: appsSummary?.totalApps ?? null,
          subtitle: appsHasSizes
            ? appsSummary && appsSummary.totalApps > 0
              ? `${appsSummary.totalApps} apps`
              : undefined
            : "Tap to inspect",
        };
      }
      const liveStat = liveMediaStore?.categories?.[meta.id];
      const useLive = liveStat !== undefined && liveStat !== null;
      const list = index.byCategory[meta.id];
      const realBytes = useLive
        ? liveStat.bytes
        : hasScan
          ? index.categoryBytes[meta.id]
          : null;
      const fileCount = useLive
        ? liveStat.count
        : hasScan
          ? list.length
          : null;
      return {
        id: meta.id,
        label: meta.label,
        color: meta.color,
        realBytes,
        fileCount,
        subtitle:
          fileCount !== null
            ? `${fileCount.toLocaleString()} ${fileCount === 1 ? "file" : "files"}`
            : "Tap to scan",
      };
    });

  const sMax = raw.reduce((m, entry) => Math.max(m, entry.realBytes ?? 0), 0);

  return raw.map((entry) => {
    const s = entry.realBytes ?? 0;
    const weight = sMax <= 0 ? 1.0 : Math.max(0.3, s / sMax);
    return {
      ...entry,
      weight,
    };
  });
}

export function filterIndexedFiles(
  allFiles: AndroidIndexedFile[],
  rawQuery: string,
  limit = 120,
): { matches: AndroidIndexedFile[]; totalMatches: number } {
  const q = rawQuery.trim().toLowerCase();
  if (!q) {
    const top = [...allFiles]
      .sort((a, b) => b.mtimeEpochMs - a.mtimeEpochMs || b.sizeBytes - a.sizeBytes)
      .slice(0, limit);
    return { matches: top, totalMatches: allFiles.length };
  }

  const extQuery = q.startsWith(".") ? q.slice(1) : q;
  const matched: AndroidIndexedFile[] = [];
  for (let i = 0; i < allFiles.length; i += 1) {
    const f = allFiles[i];
    if (
      f.nameLower.includes(q) ||
      (extQuery.length > 0 && f.extLower === extQuery) ||
      (q.startsWith(".") && f.extLower.startsWith(extQuery))
    ) {
      matched.push(f);
    }
  }
  matched.sort((a, b) => b.sizeBytes - a.sizeBytes || b.mtimeEpochMs - a.mtimeEpochMs);
  return {
    matches: matched.slice(0, limit),
    totalMatches: matched.length,
  };
}

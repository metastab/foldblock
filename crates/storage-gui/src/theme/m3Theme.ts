import {
  Blend,
  Hct,
  MaterialDynamicColors,
  SchemeTonalSpot,
  argbFromHex,
  hexFromArgb,
} from "@material/material-color-utilities";
import { createContext, useContext, useEffect, useState } from "react";

export interface ThemeMoodPreset {
  id: string;
  label: string;
  description: string;
  hex: string;
}

export const THEME_MOOD_PRESETS: ThemeMoodPreset[] = [
  {
    id: "slate",
    label: "Slate Periwinkle",
    description: "Cool architectural focus",
    hex: "#5B82C4",
  },
  {
    id: "burgundy",
    label: "Burgundy Coral",
    description: "Metrolist editorial warmth",
    hex: "#C45B5B",
  },
  {
    id: "emerald",
    label: "Emerald Moss",
    description: "Muted botanical calm",
    hex: "#4E9A7A",
  },
  {
    id: "amber",
    label: "Amber Clay",
    description: "Sunlit mineral earth",
    hex: "#C2854B",
  },
];

export const DEFAULT_SEED_HEX = "#5B82C4";

export type ThemeMode = "dynamic" | "custom";

export interface ThemePreferences {
  mode: ThemeMode;
  seedHex: string;
  presetId: string;
  reducedMotionOverride: boolean | null;
}

const STORAGE_KEY = "storagemgr.gui.theme.v2";
const LEGACY_STORAGE_KEY = "storagemgr.gui.theme.v1";

export function normalizeHex(input: string): string {
  const cleaned = input.trim().replace(/^#/, "");
  if (/^[0-9a-fA-F]{6}$/.test(cleaned)) {
    return `#${cleaned.toLowerCase()}`;
  }
  if (/^[0-9a-fA-F]{3}$/.test(cleaned)) {
    const expanded = cleaned
      .split("")
      .map((c) => c + c)
      .join("");
    return `#${expanded.toLowerCase()}`;
  }
  return DEFAULT_SEED_HEX;
}

export function loadThemePreferences(): ThemePreferences {
  const defaults: ThemePreferences = {
    mode: "dynamic",
    seedHex: DEFAULT_SEED_HEX,
    presetId: "wallpaper",
    reducedMotionOverride: null,
  };
  try {
    const raw =
      localStorage.getItem(STORAGE_KEY) ?? localStorage.getItem(LEGACY_STORAGE_KEY);
    if (!raw) {
      return defaults;
    }
    const parsed = JSON.parse(raw) as Partial<ThemePreferences>;
    const inferredMode: ThemeMode =
      parsed.mode === "custom" || parsed.mode === "dynamic"
        ? parsed.mode
        : parsed.presetId && parsed.presetId !== "wallpaper" && parsed.presetId !== "slate"
          ? "custom"
          : "dynamic";
    return {
      mode: inferredMode,
      seedHex: normalizeHex(parsed.seedHex ?? DEFAULT_SEED_HEX),
      presetId: parsed.presetId ?? (inferredMode === "dynamic" ? "wallpaper" : "slate"),
      reducedMotionOverride:
        typeof parsed.reducedMotionOverride === "boolean"
          ? parsed.reducedMotionOverride
          : null,
    };
  } catch {
    return defaults;
  }
}

export function saveThemePreferences(prefs: ThemePreferences): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // Ignore storage quota errors in sandboxed webviews.
  }
}

function harmonizeSemantic(
  baseHex: string,
  seedArgb: number,
): { fg: string; container: string } {
  const harmonized = Blend.harmonize(argbFromHex(baseHex), seedArgb);
  const hct = Hct.fromInt(harmonized);
  const fg = hexFromArgb(Hct.from(hct.hue, Math.min(hct.chroma, 50), 82).toInt());
  const container = hexFromArgb(
    Hct.from(hct.hue, Math.min(hct.chroma, 38), 26).toInt(),
  );
  return { fg, container };
}

export function applyM3DarkTheme(seedHex: string): void {
  const normalized = normalizeHex(seedHex);
  const seedArgb = argbFromHex(normalized);
  const scheme = new SchemeTonalSpot(Hct.fromInt(seedArgb), true, 0.0);

  const warning = harmonizeSemantic("#F0BA63", seedArgb);
  const success = harmonizeSemantic("#64C28E", seedArgb);

  const tokens: Record<string, string> = {
    "--md-sys-color-primary": hexFromArgb(MaterialDynamicColors.primary.getArgb(scheme)),
    "--md-sys-color-on-primary": hexFromArgb(MaterialDynamicColors.onPrimary.getArgb(scheme)),
    "--md-sys-color-primary-container": hexFromArgb(
      MaterialDynamicColors.primaryContainer.getArgb(scheme),
    ),
    "--md-sys-color-on-primary-container": hexFromArgb(
      MaterialDynamicColors.onPrimaryContainer.getArgb(scheme),
    ),
    "--md-sys-color-secondary": hexFromArgb(MaterialDynamicColors.secondary.getArgb(scheme)),
    "--md-sys-color-on-secondary": hexFromArgb(
      MaterialDynamicColors.onSecondary.getArgb(scheme),
    ),
    "--md-sys-color-secondary-container": hexFromArgb(
      MaterialDynamicColors.secondaryContainer.getArgb(scheme),
    ),
    "--md-sys-color-on-secondary-container": hexFromArgb(
      MaterialDynamicColors.onSecondaryContainer.getArgb(scheme),
    ),
    "--md-sys-color-tertiary": hexFromArgb(MaterialDynamicColors.tertiary.getArgb(scheme)),
    "--md-sys-color-on-tertiary": hexFromArgb(
      MaterialDynamicColors.onTertiary.getArgb(scheme),
    ),
    "--md-sys-color-tertiary-container": hexFromArgb(
      MaterialDynamicColors.tertiaryContainer.getArgb(scheme),
    ),
    "--md-sys-color-on-tertiary-container": hexFromArgb(
      MaterialDynamicColors.onTertiaryContainer.getArgb(scheme),
    ),
    "--md-sys-color-error": hexFromArgb(MaterialDynamicColors.error.getArgb(scheme)),
    "--md-sys-color-on-error": hexFromArgb(MaterialDynamicColors.onError.getArgb(scheme)),
    "--md-sys-color-error-container": hexFromArgb(
      MaterialDynamicColors.errorContainer.getArgb(scheme),
    ),
    "--md-sys-color-on-error-container": hexFromArgb(
      MaterialDynamicColors.onErrorContainer.getArgb(scheme),
    ),
    "--md-sys-color-warning": warning.fg,
    "--md-sys-color-warning-container": warning.container,
    "--md-sys-color-success": success.fg,
    "--md-sys-color-success-container": success.container,
    "--md-sys-color-surface": hexFromArgb(MaterialDynamicColors.surface.getArgb(scheme)),
    "--md-sys-color-surface-dim": hexFromArgb(MaterialDynamicColors.surfaceDim.getArgb(scheme)),
    "--md-sys-color-surface-container-lowest": hexFromArgb(
      MaterialDynamicColors.surfaceContainerLowest.getArgb(scheme),
    ),
    "--md-sys-color-surface-container-low": hexFromArgb(
      MaterialDynamicColors.surfaceContainerLow.getArgb(scheme),
    ),
    "--md-sys-color-surface-container": hexFromArgb(
      MaterialDynamicColors.surfaceContainer.getArgb(scheme),
    ),
    "--md-sys-color-surface-container-high": hexFromArgb(
      MaterialDynamicColors.surfaceContainerHigh.getArgb(scheme),
    ),
    "--md-sys-color-surface-container-highest": hexFromArgb(
      MaterialDynamicColors.surfaceContainerHighest.getArgb(scheme),
    ),
    "--md-sys-color-on-surface": hexFromArgb(MaterialDynamicColors.onSurface.getArgb(scheme)),
    "--md-sys-color-on-surface-variant": hexFromArgb(
      MaterialDynamicColors.onSurfaceVariant.getArgb(scheme),
    ),
    "--md-sys-color-outline": hexFromArgb(MaterialDynamicColors.outline.getArgb(scheme)),
    "--md-sys-color-outline-variant": hexFromArgb(
      MaterialDynamicColors.outlineVariant.getArgb(scheme),
    ),
  };

  const root = document.documentElement;
  for (const [key, value] of Object.entries(tokens)) {
    root.style.setProperty(key, value);
  }
}

/** Generate cohesive, M3-harmonized dark tonal fills for treemap tiles. */
export function buildHarmonizedTreemapPalette(seedHex: string): string[] {
  const seedArgb = argbFromHex(normalizeHex(seedHex));
  const seedHct = Hct.fromInt(seedArgb);
  const hueOffsets = [0, 26, -26, 54, -54, 96, -96, 148];
  return hueOffsets.map((offset, idx) => {
    const hue = (seedHct.hue + offset + 360) % 360;
    const raw = Hct.from(hue, idx === 0 ? 34 : 28, idx % 2 === 0 ? 34 : 30).toInt();
    const harmonized = Blend.hctHue(raw, seedArgb, 0.36);
    const hct = Hct.fromInt(harmonized);
    return hexFromArgb(
      Hct.from(hct.hue, Math.min(hct.chroma, 34), idx % 2 === 0 ? 33 : 29).toInt(),
    );
  });
}

export function useOsReducedMotion(): boolean {
  const [matches, setMatches] = useState(() =>
    typeof window !== "undefined"
      ? window.matchMedia("(prefers-reduced-motion: reduce)").matches
      : false,
  );

  useEffect(() => {
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setMatches(media.matches);
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);

  return matches;
}

export const ReducedMotionContext = createContext<boolean>(false);

export function useEffectiveReducedMotion(): boolean {
  return useContext(ReducedMotionContext);
}

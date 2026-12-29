import {
  AppWindow,
  Archive,
  BookOpen,
  Code2,
  File,
  FileImage,
  FileSpreadsheet,
  FileText,
  Film,
  Music,
  Package,
  Play,
  Presentation,
  Terminal,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api } from "../../api/tauri";
import {
  classifyDesktopFileIconKind,
  type DesktopFileIconKind,
  isDesktopExecutableIcon,
  isDesktopMediaPreviewable,
} from "../../utils/desktopFileTypes";

// Bounded in-memory LRU caches avoid re-fetching thumbnails or icons while scrolling or switching tabs.
const MAX_UI_CACHE = 240;
const thumbCache = new Map<string, string | null>();
const fileIconCache = new Map<string, string | null>();
const appIconCache = new Map<string, string | null>();

function cacheSet(map: Map<string, string | null>, key: string, value: string | null) {
  if (map.has(key)) map.delete(key);
  if (map.size >= MAX_UI_CACHE) {
    const oldest = map.keys().next().value;
    if (oldest !== undefined) map.delete(oldest);
  }
  map.set(key, value);
}

function useInViewport<T extends HTMLElement>() {
  const ref = useRef<T | null>(null);
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    const el = ref.current;
    if (!el || visible) return;
    if (typeof IntersectionObserver === "undefined") {
      setVisible(true);
      return;
    }
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setVisible(true);
          io.disconnect();
        }
      },
      { rootMargin: "160px" },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [visible]);

  return { ref, visible };
}

function renderCustomVector(kind: DesktopFileIconKind, size: number) {
  switch (kind) {
    case "presentation":
      return <Presentation size={size} />;
    case "word":
      return <FileText size={size} />;
    case "spreadsheet":
      return <FileSpreadsheet size={size} />;
    case "pdf":
      return <BookOpen size={size} />;
    case "code":
      return <Code2 size={size} />;
    case "archive":
      return <Archive size={size} />;
    case "installer":
      return <Package size={size} />;
    case "dotfile":
      return <Terminal size={size} />;
    case "video":
      return <Film size={size} />;
    case "image":
      return <FileImage size={size} />;
    case "audio":
      return <Music size={size} />;
    case "text":
      return <FileText size={size} />;
    default:
      return <File size={size} />;
  }
}

interface DesktopFileThumbProps {
  path: string;
  name: string;
  extension?: string | null;
  size?: number;
  platform?: "linux" | "windows";
}

export function DesktopFileThumb({
  path,
  name,
  extension,
  size = 32,
  platform = "linux",
}: DesktopFileThumbProps) {
  const media = isDesktopMediaPreviewable(name, extension);
  const exeIcon = platform === "windows" && isDesktopExecutableIcon(name, extension);
  const iconMeta = classifyDesktopFileIconKind(name, extension);
  const { ref, visible } = useInViewport<HTMLSpanElement>();
  const [dataUri, setDataUri] = useState<string | null>(() => {
    if (media.previewable) return thumbCache.get(path) ?? null;
    if (exeIcon) return fileIconCache.get(path) ?? null;
    return null;
  });
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
    if (!visible) return;
    let cancelled = false;

    if (media.previewable) {
      if (thumbCache.has(path)) {
        setDataUri(thumbCache.get(path) ?? null);
        return;
      }
      void api
        .getDesktopMediaThumbnail(path, media.isVideo)
        .then((uri) => {
          cacheSet(thumbCache, path, uri ?? null);
          if (!cancelled) setDataUri(uri ?? null);
        })
        .catch(() => {
          cacheSet(thumbCache, path, null);
        });
      return () => {
        cancelled = true;
      };
    }

    if (exeIcon) {
      if (fileIconCache.has(path)) {
        setDataUri(fileIconCache.get(path) ?? null);
        return;
      }
      void api
        .getDesktopFileIcon(path)
        .then((uri) => {
          cacheSet(fileIconCache, path, uri ?? null);
          if (!cancelled) setDataUri(uri ?? null);
        })
        .catch(() => {
          cacheSet(fileIconCache, path, null);
        });
      return () => {
        cancelled = true;
      };
    }

    setDataUri(null);
  }, [exeIcon, media.isVideo, media.previewable, path, visible]);

  const showImg = (media.previewable || exeIcon) && dataUri && !failed;
  const glyphSize = Math.max(13, Math.round(size * 0.48));

  return (
    <span
      ref={ref}
      className="relative rounded-xl shrink-0 flex items-center justify-center overflow-hidden"
      style={{
        width: size,
        height: size,
        backgroundColor: showImg
          ? exeIcon
            ? "transparent"
            : "var(--md-sys-color-surface-container-highest)"
          : iconMeta.bg,
        color: iconMeta.fg,
      }}
    >
      {showImg ? (
        <>
          <img
            src={dataUri}
            alt=""
            className={exeIcon ? "w-full h-full object-contain" : "w-full h-full object-cover"}
            loading="lazy"
            onError={() => setFailed(true)}
          />
          {media.isVideo && (
            <span
              className="absolute bottom-0.5 right-0.5 w-3.5 h-3.5 rounded-full flex items-center justify-center"
              style={{ backgroundColor: "rgba(0,0,0,0.72)", color: "#fff" }}
            >
              <Play size={7} fill="currentColor" />
            </span>
          )}
        </>
      ) : (
        renderCustomVector(iconMeta.kind, glyphSize)
      )}
    </span>
  );
}

interface DesktopAppIconProps {
  appId: string;
  desktopFiles: string[];
  size?: number;
}

export function DesktopAppIcon({
  appId,
  desktopFiles,
  size = 36,
}: DesktopAppIconProps) {
  const { ref, visible } = useInViewport<HTMLSpanElement>();
  const [dataUri, setDataUri] = useState<string | null>(() => appIconCache.get(appId) ?? null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
    if (!visible) return;
    if (appIconCache.has(appId)) {
      setDataUri(appIconCache.get(appId) ?? null);
      return;
    }
    let cancelled = false;
    void api
      .getDesktopAppIcon(appId, desktopFiles)
      .then((uri) => {
        cacheSet(appIconCache, appId, uri ?? null);
        if (!cancelled) setDataUri(uri ?? null);
      })
      .catch(() => {
        cacheSet(appIconCache, appId, null);
      });
    return () => {
      cancelled = true;
    };
  }, [appId, desktopFiles, visible]);

  return (
    <span
      ref={ref}
      className="rounded-xl shrink-0 flex items-center justify-center overflow-hidden"
      style={{
        width: size,
        height: size,
        backgroundColor: dataUri && !failed ? "transparent" : "var(--md-sys-color-surface-container)",
        color: "var(--md-sys-color-primary)",
      }}
    >
      {dataUri && !failed ? (
        <img
          src={dataUri}
          alt=""
          className="w-full h-full object-contain"
          loading="lazy"
          onError={() => setFailed(true)}
        />
      ) : (
        <AppWindow size={Math.round(size * 0.52)} />
      )}
    </span>
  );
}

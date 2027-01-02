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
import { api } from "../api/tauri";
import {
  classifyFileIconKind,
  type FileIconKind,
  isMediaPreviewable,
} from "./androidFileTypes";

// Module-level caches prevent re-invoking Kotlin IPC when scrolling or switching tabs.
const mediaThumbCache = new Map<string, string | null>();
const appIconCache = new Map<string, string | null>();
const apkIconCache = new Map<string, string | null>();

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
      { rootMargin: "120px" },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [visible]);

  return { ref, visible };
}

function renderCustomVector(kind: FileIconKind, size: number) {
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
    case "apk":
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

interface AndroidFileThumbProps {
  path: string;
  name: string;
  extension?: string | null;
  size?: number;
  fill?: boolean;
}

export function AndroidFileThumb({
  path,
  name,
  extension,
  size = 38,
  fill = false,
}: AndroidFileThumbProps) {
  const media = isMediaPreviewable(name, extension);
  const iconMeta = classifyFileIconKind(name, extension);
  const { ref, visible } = useInViewport<HTMLSpanElement>();
  const [thumbUri, setThumbUri] = useState<string | null>(() =>
    media.previewable ? (mediaThumbCache.get(path) ?? null) : null,
  );
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!media.previewable || !visible) return;
    if (mediaThumbCache.has(path)) {
      setThumbUri(mediaThumbCache.get(path) ?? null);
      return;
    }
    let cancelled = false;
    void api
      .androidGetMediaThumbnail(path, media.isVideo)
      .then((uri) => {
        mediaThumbCache.set(path, uri ?? null);
        if (!cancelled) setThumbUri(uri ?? null);
      })
      .catch(() => {
        mediaThumbCache.set(path, null);
      });
    return () => {
      cancelled = true;
    };
  }, [media.isVideo, media.previewable, path, visible]);

  const showImg = media.previewable && thumbUri && !failed;
  const glyphSize = fill ? 30 : Math.max(14, Math.round(size * 0.46));

  return (
    <span
      ref={ref}
      className={`relative shrink-0 flex items-center justify-center overflow-hidden ${
        fill ? "w-full h-full" : ""
      }`}
      style={{
        width: fill ? "100%" : size,
        height: fill ? "100%" : size,
        borderRadius: "0px",
        backgroundColor: showImg ? "var(--md-sys-color-surface-container-highest)" : iconMeta.bg,
        color: iconMeta.fg,
      }}
    >
      {showImg ? (
        <>
          <img
            src={thumbUri}
            alt=""
            className="w-full h-full object-cover"
            loading="lazy"
            onError={() => setFailed(true)}
          />
          {media.isVideo && (
            <span
              className={`absolute w-5 h-5 flex items-center justify-center ${
                fill ? "top-1.5 right-1.5" : "bottom-0.5 right-0.5 w-4 h-4"
              }`}
              style={{
                borderRadius: "0px",
                backgroundColor: "rgba(0,0,0,0.78)",
                color: "#fff",
              }}
            >
              <Play size={fill ? 9 : 8} fill="currentColor" />
            </span>
          )}
        </>
      ) : (
        <span className={fill ? "pb-6 flex items-center justify-center" : "flex items-center justify-center"}>
          {renderCustomVector(iconMeta.kind, glyphSize)}
        </span>
      )}
    </span>
  );
}

export function AndroidAppIcon({
  packageName,
  size = 36,
}: {
  packageName: string;
  size?: number;
}) {
  const { ref, visible } = useInViewport<HTMLSpanElement>();
  const [dataUri, setDataUri] = useState<string | null>(() => appIconCache.get(packageName) ?? null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!visible) return;
    if (appIconCache.has(packageName)) {
      setDataUri(appIconCache.get(packageName) ?? null);
      return;
    }
    let cancelled = false;
    void api
      .androidGetAppIcon(packageName)
      .then((uri) => {
        appIconCache.set(packageName, uri ?? null);
        if (!cancelled) setDataUri(uri ?? null);
      })
      .catch(() => {
        appIconCache.set(packageName, null);
      });
    return () => {
      cancelled = true;
    };
  }, [packageName, visible]);

  return (
    <span
      ref={ref}
      className="rounded-xl shrink-0 flex items-center justify-center overflow-hidden"
      style={{
        width: size,
        height: size,
        backgroundColor: "var(--md-sys-color-surface-container)",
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
        <AppWindow size={Math.round(size * 0.5)} />
      )}
    </span>
  );
}

export function AndroidApkIcon({
  path,
  name,
  size = 32,
}: {
  path: string;
  name: string;
  size?: number;
}) {
  const isApk = name.toLowerCase().endsWith(".apk");
  const { ref, visible } = useInViewport<HTMLSpanElement>();
  const [dataUri, setDataUri] = useState<string | null>(() =>
    isApk ? (apkIconCache.get(path) ?? null) : null,
  );
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!isApk || !visible) return;
    if (apkIconCache.has(path)) {
      setDataUri(apkIconCache.get(path) ?? null);
      return;
    }
    let cancelled = false;
    void api
      .androidGetApkIcon(path)
      .then((uri) => {
        apkIconCache.set(path, uri ?? null);
        if (!cancelled) setDataUri(uri ?? null);
      })
      .catch(() => {
        apkIconCache.set(path, null);
      });
    return () => {
      cancelled = true;
    };
  }, [isApk, path, visible]);

  return (
    <span
      ref={ref}
      className="shrink-0 flex items-center justify-center overflow-hidden"
      style={{
        width: size,
        height: size,
        borderRadius: "0px",
        backgroundColor: dataUri && !failed ? "transparent" : "#0E7454",
        color: "#FFFFFF",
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
        <Package size={Math.round(size * 0.52)} />
      )}
    </span>
  );
}

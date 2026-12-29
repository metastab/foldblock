import { EyeOff, Folder, Layers } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { formatBytesIec } from "../api/tauri";
import type { FsNode } from "../api/types";
import { buildHarmonizedTreemapPalette } from "../theme/m3Theme";

export interface TreemapItem {
  id: string;
  label: string;
  bytes: number;
  isDir: boolean;
  isRemainder: boolean;
  isHiddenGroup: boolean;
  node: FsNode | null;
  remainderCount?: number;
}

interface LayoutRect {
  item: TreemapItem;
  x: number;
  y: number;
  w: number;
  h: number;
  color: string;
}

function worstAspect(row: number[], shortSide: number): number {
  if (row.length === 0 || shortSide <= 0) return Number.POSITIVE_INFINITY;
  const sum = row.reduce((a, b) => a + b, 0);
  const max = Math.max(...row);
  const min = Math.min(...row);
  if (min <= 0) return Number.POSITIVE_INFINITY;
  const s2 = shortSide * shortSide;
  return Math.max((s2 * max) / (sum * sum), (sum * sum) / (s2 * min));
}

function computeSquarifiedLayout(
  items: TreemapItem[],
  width: number,
  height: number,
  palette: string[],
): LayoutRect[] {
  const positive = items.filter((i) => i.bytes > 0).sort((a, b) => b.bytes - a.bytes);
  if (positive.length === 0 || width < 40 || height < 40) return [];

  const totalBytes = positive.reduce((s, i) => s + i.bytes, 0);
  if (totalBytes <= 0) return [];

  const totalArea = width * height;
  const areas = positive.map((i) => (i.bytes / totalBytes) * totalArea);

  const rects: LayoutRect[] = [];
  let rx = 0;
  let ry = 0;
  let rw = width;
  let rh = height;

  let rowItems: { item: TreemapItem; area: number; index: number }[] = [];

  const commitRow = (row: { item: TreemapItem; area: number; index: number }[]) => {
    if (row.length === 0) return;
    const rowSum = row.reduce((s, r) => s + r.area, 0);
    const horizontalCut = rw >= rh;

    if (horizontalCut) {
      const stripW = rh > 0 ? rowSum / rh : 0;
      let cy = ry;
      for (const entry of row) {
        const tileH = stripW > 0 ? entry.area / stripW : 0;
        const color = entry.item.isHiddenGroup
          ? "var(--md-sys-color-tertiary-container)"
          : entry.item.isRemainder
            ? "var(--md-sys-color-surface-container-highest)"
            : palette[entry.index % palette.length];
        rects.push({
          item: entry.item,
          x: rx,
          y: cy,
          w: stripW,
          h: tileH,
          color,
        });
        cy += tileH;
      }
      rx += stripW;
      rw = Math.max(0, rw - stripW);
    } else {
      const stripH = rw > 0 ? rowSum / rw : 0;
      let cx = rx;
      for (const entry of row) {
        const tileW = stripH > 0 ? entry.area / stripH : 0;
        const color = entry.item.isHiddenGroup
          ? "var(--md-sys-color-tertiary-container)"
          : entry.item.isRemainder
            ? "var(--md-sys-color-surface-container-highest)"
            : palette[entry.index % palette.length];
        rects.push({
          item: entry.item,
          x: cx,
          y: ry,
          w: tileW,
          h: stripH,
          color,
        });
        cx += tileW;
      }
      ry += stripH;
      rh = Math.max(0, rh - stripH);
    }
  };

  for (let i = 0; i < positive.length; i += 1) {
    const candidate = { item: positive[i], area: areas[i], index: i };
    if (rowItems.length === 0) {
      rowItems.push(candidate);
      continue;
    }
    const shortSide = Math.max(1, Math.min(rw, rh));
    const currentAreas = rowItems.map((r) => r.area);
    const nextAreas = [...currentAreas, candidate.area];
    if (worstAspect(nextAreas, shortSide) <= worstAspect(currentAreas, shortSide)) {
      rowItems.push(candidate);
    } else {
      commitRow(rowItems);
      rowItems = [candidate];
    }
  }
  commitRow(rowItems);

  // Strictly clamp every rectangle inside [0, width] x [0, height] so no floating-point
  // drift or bottom/right rounding can ever push a tile outside the container.
  return rects.map((r) => {
    const x1 = Math.max(0, Math.min(width, r.x));
    const y1 = Math.max(0, Math.min(height, r.y));
    const x2 = Math.max(x1, Math.min(width, r.x + r.w));
    const y2 = Math.max(y1, Math.min(height, r.y + r.h));
    return {
      ...r,
      x: x1,
      y: y1,
      w: x2 - x1,
      h: y2 - y1,
    };
  });
}

interface TreemapProps {
  nodes: FsNode[];
  hiddenAggregate?: { count: number; bytes: number } | null;
  apparentSize: boolean;
  totalParentBytes: number;
  selectedPath: string | null;
  highlightedPath?: string | null;
  seedHex: string;
  compact?: boolean;
  quadMode?: boolean;
  pureQuad?: boolean;
  onSelect: (node: FsNode) => void;
  onOpenDir: (node: FsNode) => void;
  onHover?: (node: FsNode | null) => void;
  onOpenHiddenGroup?: () => void;
  onInspectRemainder: () => void;
}

export function Treemap({
  nodes,
  hiddenAggregate,
  apparentSize,
  totalParentBytes,
  selectedPath,
  highlightedPath = null,
  seedHex,
  compact = false,
  quadMode = false,
  pureQuad = false,
  onSelect,
  onOpenDir,
  onHover,
  onOpenHiddenGroup,
  onInspectRemainder,
}: TreemapProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const useQuad = quadMode || pureQuad;
  const [box, setBox] = useState({
    width: compact || pureQuad ? 0 : 900,
    height: compact || pureQuad ? 0 : 540,
  });

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const updateSize = (w: number, h: number) => {
      if (w > 40 && h > 40) {
        const nextW = Math.floor(w);
        const nextH = Math.floor(h);
        setBox((prev) =>
          prev.width === nextW && prev.height === nextH
            ? prev
            : { width: nextW, height: nextH },
        );
      }
    };
    const ro = new ResizeObserver((entries) => {
      for (const entry of entries) {
        updateSize(entry.contentRect.width, entry.contentRect.height);
      }
    });
    ro.observe(el);
    const rect = el.getBoundingClientRect();
    updateSize(rect.width, rect.height);
    return () => ro.disconnect();
  }, []);

  const palette = useMemo(() => buildHarmonizedTreemapPalette(seedHex), [seedHex]);

  const rects = useMemo(() => {
    if (box.width <= 40 || box.height <= 40) return [];
    const sorted = nodes
      .map((node) => ({
        node,
        bytes: apparentSize ? node.apparent_bytes : node.allocated_bytes,
      }))
      .filter((n) => n.bytes > 0)
      .sort((a, b) => b.bytes - a.bytes);

    const hiddenBytes = hiddenAggregate?.bytes ?? 0;
    const totalBytes = sorted.reduce((sum, n) => sum + n.bytes, 0) + hiddenBytes;
    const totalArea = box.width * box.height;
    const minVisibleBytes = useQuad
      ? Math.max(totalBytes * 0.015, totalArea > 0 ? (totalBytes * 900) / totalArea : 0)
      : totalArea > 0
        ? (totalBytes * 2500) / totalArea
        : 0;

    const visible: TreemapItem[] = [];
    if (hiddenAggregate && hiddenAggregate.count > 0 && hiddenAggregate.bytes > 0) {
      visible.push({
        id: "__hidden_system_aggregate__",
        label: `Hidden & System Items (${hiddenAggregate.count})`,
        bytes: hiddenAggregate.bytes,
        isDir: true,
        isRemainder: false,
        isHiddenGroup: true,
        node: null,
      });
    }

    let remainderBytes = 0;
    let remainderItems: { node: FsNode; bytes: number }[] = [];

    for (let idx = 0; idx < sorted.length; idx += 1) {
      const entry = sorted[idx];
      const shouldKeep = useQuad
        ? visible.length < 24 && entry.bytes >= minVisibleBytes
        : visible.length < 28 && (entry.bytes >= minVisibleBytes || visible.length < 6);
      if (shouldKeep) {
        visible.push({
          id: entry.node.path,
          label: entry.node.name,
          bytes: entry.bytes,
          isDir: entry.node.is_dir,
          isRemainder: false,
          isHiddenGroup: false,
          node: entry.node,
        });
      } else {
        remainderBytes += entry.bytes;
        remainderItems.push(entry);
      }
    }

    if (remainderItems.length === 1) {
      const only = remainderItems[0];
      visible.push({
        id: only.node.path,
        label: only.node.name,
        bytes: only.bytes,
        isDir: only.node.is_dir,
        isRemainder: false,
        isHiddenGroup: false,
        node: only.node,
      });
    } else if (remainderItems.length > 1 && remainderBytes > 0) {
      visible.push({
        id: "__treemap_remainder__",
        label: useQuad
          ? `Other (${remainderItems.length} items)`
          : `${remainderItems.length} smaller items`,
        bytes: remainderBytes,
        isDir: false,
        isRemainder: true,
        isHiddenGroup: false,
        node: null,
        remainderCount: remainderItems.length,
      });
    }

    return computeSquarifiedLayout(visible, box.width, box.height, palette);
  }, [apparentSize, box.height, box.width, hiddenAggregate, nodes, palette, useQuad]);

  return (
    <div
      ref={containerRef}
      onMouseLeave={() => onHover?.(null)}
      className={
        pureQuad
          ? "relative w-full h-full overflow-hidden"
          : compact
            ? "relative w-full h-full rounded-[16px] overflow-hidden"
            : "relative w-full h-full min-h-[300px] flex-1 rounded-[24px] overflow-hidden"
      }
      style={{ backgroundColor: "var(--md-sys-color-surface-container-lowest)" }}
    >
      {rects.map(({ item, x, y, w, h, color }) => {
        const gap = useQuad ? 0 : 2;
        const innerW = Math.max(0, w - gap * 2);
        const innerH = Math.max(0, h - gap * 2);
        if (innerW < (useQuad ? 2 : 6) || innerH < (useQuad ? 2 : 6)) return null;

        const isSelected = !item.isRemainder && !item.isHiddenGroup && selectedPath === item.id;
        const isHighlighted =
          !item.isRemainder && !item.isHiddenGroup && highlightedPath === item.id;
        const pct = totalParentBytes > 0 ? (item.bytes / totalParentBytes) * 100 : 0;

        const tier = pureQuad
          ? innerW >= 100 && innerH >= 52
            ? "large"
            : innerW >= 68 && innerH >= 36
              ? "medium"
              : innerW >= 42 && innerH >= 18
                ? "compact"
                : "tiny"
          : quadMode
            ? innerW >= 90 && innerH >= 54
              ? "large"
              : innerW >= 48 && innerH >= 22
                ? "compact"
                : "tiny"
            : innerW > 135 && innerH > 72
              ? "large"
              : innerW > 72 && innerH > 38
                ? "medium"
                : innerW > 42 && innerH > 20
                  ? "compact"
                  : "tiny";

        return (
          <button
            key={item.id}
            type="button"
            onMouseEnter={() => onHover?.(item.node)}
            onMouseLeave={() => onHover?.(null)}
            onClick={() => {
              if (item.isHiddenGroup && onOpenHiddenGroup) {
                onOpenHiddenGroup();
              } else if (item.isRemainder) {
                onInspectRemainder();
              } else if (item.node) {
                onSelect(item.node);
              }
            }}
            onDoubleClick={() => {
              if (item.isHiddenGroup && onOpenHiddenGroup) {
                onOpenHiddenGroup();
              } else if (item.isRemainder) {
                onInspectRemainder();
              } else if (item.node?.is_dir) {
                onOpenDir(item.node);
              }
            }}
            title={`${item.label} — ${formatBytesIec(item.bytes)} (${pct.toFixed(1)}%)${
              item.isHiddenGroup
                ? " • Click to zoom into Hidden & System Items"
                : item.isRemainder
                  ? " • Click to inspect all in Table view"
                  : ""
            }`}
            className="absolute text-left flex flex-col justify-between overflow-hidden cursor-pointer transition-all hover:brightness-110 focus:outline-none"
            style={{
              boxSizing: "border-box",
              left: `${x + gap}px`,
              top: `${y + gap}px`,
              width: `${innerW}px`,
              height: `${innerH}px`,
              padding:
                tier === "large"
                  ? useQuad
                    ? "8px 9px"
                    : "10px 12px"
                  : tier === "medium"
                    ? "5px 7px"
                    : "2px 4px",
              borderRadius: pureQuad
                ? "0px"
                : quadMode
                  ? "2px"
                  : innerW < 64 || innerH < 44
                    ? "10px"
                    : "15px",
              backgroundColor: color,
              color: item.isHiddenGroup
                ? "var(--md-sys-color-on-tertiary-container)"
                : item.isRemainder
                  ? "var(--md-sys-color-on-surface)"
                  : "#f4f1f8",
              border: pureQuad
                ? "1.5px solid var(--md-sys-color-surface-container-lowest)"
                : quadMode
                  ? "1px solid var(--md-sys-color-surface-container-lowest)"
                  : item.isHiddenGroup
                    ? "1.5px dashed var(--md-sys-color-tertiary)"
                    : item.isRemainder
                      ? "1px dashed var(--md-sys-color-outline-variant)"
                      : "none",
              boxShadow: isSelected
                ? "inset 0 0 0 2px #ffffff"
                : isHighlighted
                  ? "inset 0 0 0 2px var(--md-sys-color-primary)"
                  : "none",
              filter: isHighlighted ? "brightness(1.14)" : undefined,
            }}
          >
            {tier === "large" && (
              <>
                <div className="flex items-center gap-1.5 min-w-0">
                  {item.isHiddenGroup ? (
                    <EyeOff size={14} className="shrink-0 opacity-90" />
                  ) : item.isRemainder ? (
                    <Layers size={14} className="shrink-0 opacity-85" />
                  ) : item.isDir ? (
                    <Folder size={14} className="shrink-0 opacity-85" />
                  ) : null}
                  <span className="text-[13px] font-semibold truncate">
                    {item.label}
                  </span>
                </div>
                <div className="flex items-baseline justify-between gap-2 text-xs tabular-nums opacity-90">
                  <span className="font-semibold">{formatBytesIec(item.bytes)}</span>
                  <span>{pct.toFixed(1)}%</span>
                </div>
              </>
            )}

            {tier === "medium" && (
              <>
                <div className="flex items-center gap-1 min-w-0">
                  {item.isHiddenGroup ? (
                    <EyeOff size={11} className="shrink-0 opacity-85" />
                  ) : item.isDir ? (
                    <Folder size={11} className="shrink-0 opacity-80" />
                  ) : null}
                  <span className="text-[11px] font-semibold truncate">
                    {item.label}
                  </span>
                </div>
                <div className="text-[10px] font-medium tabular-nums opacity-85 truncate">
                  {formatBytesIec(item.bytes)} · {pct.toFixed(0)}%
                </div>
              </>
            )}

            {tier === "compact" && (
              <span className="text-[10px] font-medium truncate leading-tight">
                {item.label}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}

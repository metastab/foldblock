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
  return rects;
}

interface TreemapProps {
  nodes: FsNode[];
  hiddenAggregate?: { count: number; bytes: number } | null;
  apparentSize: boolean;
  totalParentBytes: number;
  selectedPath: string | null;
  seedHex: string;
  onSelect: (node: FsNode) => void;
  onOpenDir: (node: FsNode) => void;
  onOpenHiddenGroup?: () => void;
  onInspectRemainder: () => void;
}

export function Treemap({
  nodes,
  hiddenAggregate,
  apparentSize,
  totalParentBytes,
  selectedPath,
  seedHex,
  onSelect,
  onOpenDir,
  onOpenHiddenGroup,
  onInspectRemainder,
}: TreemapProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ width: 900, height: 540 });

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      for (const entry of entries) {
        if (entry.contentRect.width > 40 && entry.contentRect.height > 40) {
          setBox({
            width: Math.floor(entry.contentRect.width),
            height: Math.floor(entry.contentRect.height),
          });
        }
      }
    });
    ro.observe(el);
    const rect = el.getBoundingClientRect();
    if (rect.width > 40 && rect.height > 40) {
      setBox({ width: Math.floor(rect.width), height: Math.floor(rect.height) });
    }
    return () => ro.disconnect();
  }, []);

  const palette = useMemo(() => buildHarmonizedTreemapPalette(seedHex), [seedHex]);

  const rects = useMemo(() => {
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
    const minVisibleBytes = totalArea > 0 ? (totalBytes * 2500) / totalArea : 0;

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
    let remainderCount = 0;

    for (let idx = 0; idx < sorted.length; idx += 1) {
      const entry = sorted[idx];
      const shouldKeep =
        visible.length < 28 && (entry.bytes >= minVisibleBytes || visible.length < 6);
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
        remainderCount += 1;
      }
    }

    if (remainderCount === 1 && sorted.length > 0) {
      const only = sorted[sorted.length - 1];
      visible.push({
        id: only.node.path,
        label: only.node.name,
        bytes: only.bytes,
        isDir: only.node.is_dir,
        isRemainder: false,
        isHiddenGroup: false,
        node: only.node,
      });
    } else if (remainderCount > 1 && remainderBytes > 0) {
      visible.push({
        id: "__treemap_remainder__",
        label: `${remainderCount} smaller items`,
        bytes: remainderBytes,
        isDir: false,
        isRemainder: true,
        isHiddenGroup: false,
        node: null,
        remainderCount,
      });
    }

    return computeSquarifiedLayout(visible, box.width, box.height, palette);
  }, [apparentSize, box.height, box.width, hiddenAggregate, nodes, palette]);

  return (
    <div
      ref={containerRef}
      className="relative w-full h-full min-h-[300px] flex-1 rounded-[24px] overflow-hidden"
      style={{ backgroundColor: "var(--md-sys-color-surface-container-lowest)" }}
    >
      {rects.map(({ item, x, y, w, h, color }) => {
        const gap = 2;
        const innerW = Math.max(0, w - gap * 2);
        const innerH = Math.max(0, h - gap * 2);
        if (innerW < 6 || innerH < 6) return null;

        const isSelected = !item.isRemainder && !item.isHiddenGroup && selectedPath === item.id;
        const pct = totalParentBytes > 0 ? (item.bytes / totalParentBytes) * 100 : 0;

        const tier =
          innerW > 135 && innerH > 72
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
              left: `${x + gap}px`,
              top: `${y + gap}px`,
              width: `${innerW}px`,
              height: `${innerH}px`,
              padding: tier === "large" ? "10px 12px" : tier === "medium" ? "6px 8px" : "3px 6px",
              borderRadius: innerW < 64 || innerH < 44 ? "10px" : "15px",
              backgroundColor: color,
              color: item.isHiddenGroup
                ? "var(--md-sys-color-on-tertiary-container)"
                : item.isRemainder
                  ? "var(--md-sys-color-on-surface)"
                  : "#f4f1f8",
              border: item.isHiddenGroup
                ? "1.5px dashed var(--md-sys-color-tertiary)"
                : item.isRemainder
                  ? "1px dashed var(--md-sys-color-outline-variant)"
                  : "none",
              boxShadow: isSelected ? "inset 0 0 0 2.5px #ffffff" : "none",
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

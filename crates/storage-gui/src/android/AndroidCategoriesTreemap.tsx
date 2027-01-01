import {
  AppWindow,
  Download,
  FileText,
  Film,
  Image as ImageIcon,
  Music,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { AndroidCategoryEntry, AndroidCategoryId } from "./androidCategories";
import { formatBytesDecimalOrIec } from "./androidHelpers";

interface LayoutRect {
  entry: AndroidCategoryEntry;
  x: number;
  y: number;
  w: number;
  h: number;
}

function worstAspect(row: number[], shortSide: number): number {
  if (row.length === 0 || shortSide <= 0) return Number.POSITIVE_INFINITY;
  let sum = 0;
  let max = 0;
  let min = Number.POSITIVE_INFINITY;
  for (const v of row) {
    sum += v;
    if (v > max) max = v;
    if (v < min) min = v;
  }
  if (min <= 0 || sum <= 0) return Number.POSITIVE_INFINITY;
  const s2 = shortSide * shortSide;
  return Math.max((s2 * max) / (sum * sum), (sum * sum) / (s2 * min));
}

function squarifyCategories(
  entries: AndroidCategoryEntry[],
  width: number,
  height: number,
): LayoutRect[] {
  const sorted = [...entries]
    .filter((e) => e.weight > 0)
    .sort((a, b) => b.weight - a.weight);
  if (sorted.length === 0 || width < 20 || height < 20) return [];

  const totalWeight = sorted.reduce((s, e) => s + e.weight, 0);
  if (totalWeight <= 0) return [];

  const totalArea = width * height;
  const areas = sorted.map((e) => (e.weight / totalWeight) * totalArea);

  const out: LayoutRect[] = [];
  let rx = 0;
  let ry = 0;
  let rw = width;
  let rh = height;
  let row: { entry: AndroidCategoryEntry; area: number }[] = [];

  const commit = (batch: { entry: AndroidCategoryEntry; area: number }[]) => {
    if (batch.length === 0) return;
    const rowSum = batch.reduce((s, b) => s + b.area, 0);
    const horizontalCut = rw >= rh;
    if (horizontalCut) {
      const stripW = rh > 0 ? rowSum / rh : 0;
      let cy = ry;
      for (const b of batch) {
        const tileH = stripW > 0 ? b.area / stripW : 0;
        out.push({ entry: b.entry, x: rx, y: cy, w: stripW, h: tileH });
        cy += tileH;
      }
      rx += stripW;
      rw = Math.max(0, rw - stripW);
    } else {
      const stripH = rw > 0 ? rowSum / rw : 0;
      let cx = rx;
      for (const b of batch) {
        const tileW = stripH > 0 ? b.area / stripH : 0;
        out.push({ entry: b.entry, x: cx, y: ry, w: tileW, h: stripH });
        cx += tileW;
      }
      ry += stripH;
      rh = Math.max(0, rh - stripH);
    }
  };

  for (let i = 0; i < sorted.length; i += 1) {
    const cand = { entry: sorted[i], area: areas[i] };
    if (row.length === 0) {
      row.push(cand);
      continue;
    }
    const shortSide = Math.max(1, Math.min(rw, rh));
    const curAreas = row.map((r) => r.area);
    const nextAreas = [...curAreas, cand.area];
    if (worstAspect(nextAreas, shortSide) <= worstAspect(curAreas, shortSide)) {
      row.push(cand);
    } else {
      commit(row);
      row = [cand];
    }
  }
  commit(row);

  return out.map((r) => {
    const x1 = Math.max(0, Math.min(width, r.x));
    const y1 = Math.max(0, Math.min(height, r.y));
    const x2 = Math.max(x1, Math.min(width, r.x + r.w));
    const y2 = Math.max(y1, Math.min(height, r.y + r.h));
    return { entry: r.entry, x: x1, y: y1, w: x2 - x1, h: y2 - y1 };
  });
}

function CategoryGlyph({ id, size }: { id: AndroidCategoryId; size: number }) {
  switch (id) {
    case "downloads":
      return <Download size={size} />;
    case "images":
      return <ImageIcon size={size} />;
    case "videos":
      return <Film size={size} />;
    case "audio":
      return <Music size={size} />;
    case "documents":
      return <FileText size={size} />;
    case "apps":
      return <AppWindow size={size} />;
  }
}

interface AndroidCategoriesTreemapProps {
  entries: AndroidCategoryEntry[];
  onSelectCategory: (id: AndroidCategoryId) => void;
}

export function AndroidCategoriesTreemap({
  entries,
  onSelectCategory,
}: AndroidCategoriesTreemapProps) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const [box, setBox] = useState({ width: 0, height: 0 });

  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;
    const sync = (w: number, h: number) => {
      const nw = Math.floor(w);
      const nh = Math.floor(h);
      if (nw > 20 && nh > 20) {
        setBox((prev) =>
          prev.width === nw && prev.height === nh ? prev : { width: nw, height: nh },
        );
      }
    };
    const ro = new ResizeObserver((list) => {
      for (const e of list) sync(e.contentRect.width, e.contentRect.height);
    });
    ro.observe(el);
    const r = el.getBoundingClientRect();
    sync(r.width, r.height);
    return () => ro.disconnect();
  }, []);

  const rects = useMemo(
    () => squarifyCategories(entries, box.width, box.height),
    [box.height, box.width, entries],
  );

  return (
    <div
      ref={hostRef}
      className="relative w-full h-[236px] overflow-hidden"
      style={{ backgroundColor: "#0C0E12" }}
      aria-label="Storage categories treemap"
    >
      {rects.map(({ entry, x, y, w, h }) => {
        const compact = w < 96 || h < 66;
        const sizeLabel =
          entry.realBytes !== null ? formatBytesDecimalOrIec(entry.realBytes) : "—";

        return (
          <button
            key={entry.id}
            type="button"
            onClick={() => onSelectCategory(entry.id)}
            className="absolute text-left flex flex-col justify-between overflow-hidden cursor-pointer active:brightness-110 transition-all focus:outline-none"
            style={{
              boxSizing: "border-box",
              left: `${x}px`,
              top: `${y}px`,
              width: `${w}px`,
              height: `${h}px`,
              padding: compact ? "7px 8px" : "10px 11px",
              borderRadius: "0px",
              backgroundColor: entry.color,
              border: "1.5px solid #0C0E12",
              color: "#FFFFFF",
            }}
          >
            <div className="flex items-center justify-between gap-1 min-w-0">
              <span
                className="inline-flex items-center justify-center rounded-md shrink-0"
                style={{
                  width: compact ? 22 : 26,
                  height: compact ? 22 : 26,
                  backgroundColor: "rgba(0,0,0,0.22)",
                }}
              >
                <CategoryGlyph id={entry.id} size={compact ? 13 : 15} />
              </span>
            </div>

            <div className="min-w-0 space-y-0.5">
              <div
                className={`${compact ? "text-[11px]" : "text-xs"} font-semibold truncate leading-tight`}
              >
                {entry.label}
              </div>
              <div
                className={`${compact ? "text-[10.5px]" : "text-[12px]"} font-bold tabular-nums truncate leading-tight`}
                style={{ color: "rgba(255,255,255,0.92)" }}
              >
                {sizeLabel}
              </div>
              {!compact && entry.subtitle && (
                <div
                  className="text-[9.5px] truncate leading-tight"
                  style={{ color: "rgba(255,255,255,0.78)" }}
                >
                  {entry.subtitle}
                </div>
              )}
            </div>
          </button>
        );
      })}
    </div>
  );
}

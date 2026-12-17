import { useEffect, useRef } from "react";
import { useEffectiveReducedMotion } from "../../theme/m3Theme";

interface MorphingLoaderProps {
  size?: number;
  className?: string;
  color?: string;
  label?: string;
}

const SAMPLE_POINTS = 48;
const CENTER = 50;

const CYCLE_SEC = 0.88;
const MORPH_FRAC = 0.36; // ~315ms fast morph & spin burst window
const BASE_DEG_PER_SEC = 54;
const BURST_DEG = 68;

type RadiusFn = (theta: number) => number;

const SHAPES: RadiusFn[] = [
  (t) => 36 + 6.0 * Math.cos(7 * t), // 7-lobe blossom
  (t) => 38.5 - 3.8 * Math.cos(4 * t), // soft squircle
  (t) => 36.5 + 6.2 * Math.cos(5 * t), // 5-petal cookie
  (t) => 37 + 5.2 * Math.cos(4 * t), // rounded clover
];

function catmullRomClosedPath(pts: [number, number][]): string {
  const n = pts.length;
  if (n < 3) return "";
  const cmds: string[] = [`M${pts[0][0].toFixed(2)},${pts[0][1].toFixed(2)}`];
  for (let i = 0; i < n; i += 1) {
    const p0 = pts[(i - 1 + n) % n];
    const p1 = pts[i];
    const p2 = pts[(i + 1) % n];
    const p3 = pts[(i + 2) % n];

    const c1x = p1[0] + (p2[0] - p0[0]) / 6;
    const c1y = p1[1] + (p2[1] - p0[1]) / 6;
    const c2x = p2[0] - (p3[0] - p1[0]) / 6;
    const c2y = p2[1] - (p3[1] - p1[1]) / 6;

    cmds.push(
      `C${c1x.toFixed(2)},${c1y.toFixed(2)} ${c2x.toFixed(2)},${c2y.toFixed(2)} ${p2[0].toFixed(2)},${p2[1].toFixed(2)}`,
    );
  }
  cmds.push("Z");
  return cmds.join(" ");
}

function buildInterpolatedShape(fromIdx: number, toIdx: number, blend: number): string {
  const fnA = SHAPES[fromIdx % SHAPES.length];
  const fnB = SHAPES[toIdx % SHAPES.length];
  const wA = 1 - blend;
  const pts: [number, number][] = [];

  for (let i = 0; i < SAMPLE_POINTS; i += 1) {
    const theta = (i / SAMPLE_POINTS) * Math.PI * 2;
    const r = wA * fnA(theta) + blend * fnB(theta);
    pts.push([CENTER + r * Math.cos(theta), CENTER + r * Math.sin(theta)]);
  }

  return catmullRomClosedPath(pts);
}

/**
 * Unified M3 Expressive C1-smooth Catmull-Rom morphing loader across all views.
 * Accelerates rotation and shape morph sharply during transition beats, then
 * settles seamlessly back to default steady spin once each new shape lands.
 */
export function MorphingLoader({
  size = 44,
  className = "",
  color = "var(--md-sys-color-primary)",
  label = "Loading",
}: MorphingLoaderProps) {
  const reducedMotion = useEffectiveReducedMotion();
  const groupRef = useRef<SVGGElement>(null);
  const pathRef = useRef<SVGPathElement>(null);

  useEffect(() => {
    const pathEl = pathRef.current;
    const groupEl = groupRef.current;
    if (!pathEl || !groupEl) return;

    if (reducedMotion) {
      pathEl.setAttribute("d", buildInterpolatedShape(0, 0, 0));
      groupEl.setAttribute("transform", "rotate(0 50 50)");
      return;
    }

    let rafId = 0;
    const tick = (nowMs: number) => {
      const sec = nowMs / 1000;
      const beat = Math.floor(sec / CYCLE_SEC);
      const frac = (sec % CYCLE_SEC) / CYCLE_SEC;

      const u = Math.min(1, frac / MORPH_FRAC);
      // Fast emphasized ease-out snap during morph window, then steady hold.
      const blend = u >= 1 ? 1 : 1 - Math.pow(1 - u, 3);
      // C1-continuous integral: rapid speed burst strictly inside [0, MORPH_FRAC], returning to BASE_DEG_PER_SEC at u = 1.
      const burstDeg = BURST_DEG * (u - Math.sin(2 * Math.PI * u) / (2 * Math.PI));
      const basePerBeat = CYCLE_SEC * BASE_DEG_PER_SEC + BURST_DEG;
      const totalDeg =
        beat * basePerBeat + frac * CYCLE_SEC * BASE_DEG_PER_SEC + burstDeg;

      pathEl.setAttribute("d", buildInterpolatedShape(beat, beat + 1, blend));
      groupEl.setAttribute("transform", `rotate(${(totalDeg % 360).toFixed(2)} 50 50)`);
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, [reducedMotion]);

  return (
    <div
      role="status"
      aria-label={label}
      className={`inline-flex items-center justify-center shrink-0 ${className}`}
      style={{ width: size, height: size }}
    >
      <svg viewBox="0 0 100 100" width={size} height={size}>
        <g ref={groupRef}>
          <path ref={pathRef} d={buildInterpolatedShape(0, 0, 0)} fill={color} />
        </g>
      </svg>
    </div>
  );
}

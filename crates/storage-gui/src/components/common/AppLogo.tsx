import { useId } from "react";

export function AppLogo({ size = 28 }: { size?: number }) {
  const clipId = useId();
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 32 32"
      fill="none"
      aria-hidden="true"
      className="shrink-0"
    >
      <defs>
        <clipPath id={clipId}>
          <rect x="2" y="2" width="28" height="28" rx="9.5" />
        </clipPath>
      </defs>
      <g clipPath={`url(#${clipId})`}>
        <rect x="2" y="2" width="12.5" height="28" rx="3" fill="var(--md-primary)" />
        <rect x="17" y="2" width="13" height="12.75" rx="3" fill="var(--md-tertiary)" />
        <rect
          x="17"
          y="17.25"
          width="13"
          height="12.75"
          rx="3"
          fill="var(--md-primary-container)"
        />
      </g>
    </svg>
  );
}

interface FisiltiMarkProps {
  width?: number | string;
  height?: number | string;
  className?: string;
}

/**
 * The Fısıltı mark: an "f" whose bar trails off as sound, a voice getting
 * quieter. Drawn in the current text colour. The app and tray icons use the
 * same shape (scripts/generate-icons.py).
 */
const FisiltiMark = ({ width, height, className }: FisiltiMarkProps) => (
  <svg
    width={width || 126}
    height={height || 126}
    viewBox="172 166 680 680"
    className={`text-logo-primary ${className ?? ""}`.trim()}
    fill="none"
    xmlns="http://www.w3.org/2000/svg"
    aria-hidden
  >
    <g stroke="currentColor" strokeLinecap="round" strokeLinejoin="round">
      <path
        d="M600 284C570 238 526 230 492 240C442 254 424 300 424 356V776"
        strokeWidth="104"
      />
      <path d="M290 500H424" strokeWidth="100" />
    </g>
    <g fill="currentColor">
      <rect x="534" y="375" width="92" height="250" rx="46" />
      <rect x="684" y="435" width="92" height="130" rx="46" opacity="0.8" />
    </g>
  </svg>
);

export default FisiltiMark;

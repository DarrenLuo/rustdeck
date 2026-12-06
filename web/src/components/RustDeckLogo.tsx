import { useId } from "react";

interface RustDeckLogoProps {
  className?: string;
  title?: string;
}

export function RustDeckLogo({
  className = "h-9 w-9",
  title = "RustDeck",
}: RustDeckLogoProps) {
  const uid = useId().replace(/:/g, "");
  const bgId = `rd-bg-${uid}`;
  const borderId = `rd-border-${uid}`;
  const glowId = `rd-glow-${uid}`;
  const rustId = `rd-rust-${uid}`;
  const cyanMidId = `rd-cyan-mid-${uid}`;
  const cyanLowId = `rd-cyan-low-${uid}`;
  const deckTopId = `rd-deck-top-${uid}`;

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 64 64"
      fill="none"
      className={className}
      role="img"
      aria-label={title}
    >
      <defs>
        <linearGradient id={bgId} x1="6" y1="4" x2="58" y2="60" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#13203A" />
          <stop offset="55%" stopColor="#0B1220" />
          <stop offset="100%" stopColor="#060A14" />
        </linearGradient>

        <linearGradient id={borderId} x1="8" y1="6" x2="56" y2="58" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#FB923C" stopOpacity="0.55" />
          <stop offset="50%" stopColor="#38BDF8" stopOpacity="0.35" />
          <stop offset="100%" stopColor="#06B6D4" stopOpacity="0.5" />
        </linearGradient>

        <radialGradient id={glowId} cx="32" cy="22" r="14" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#FB923C" stopOpacity="0.6" />
          <stop offset="50%" stopColor="#22D3EE" stopOpacity="0.24" />
          <stop offset="100%" stopColor="#22D3EE" stopOpacity="0" />
        </radialGradient>

        <linearGradient id={rustId} x1="14" y1="10" x2="50" y2="24" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#FDBA74" />
          <stop offset="50%" stopColor="#F97316" />
          <stop offset="100%" stopColor="#EA580C" />
        </linearGradient>

        <linearGradient id={deckTopId} x1="12" y1="12" x2="52" y2="32" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#1B2B4B" />
          <stop offset="100%" stopColor="#0D172B" />
        </linearGradient>

        <linearGradient id={cyanMidId} x1="12" y1="29" x2="52" y2="43" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#38BDF8" />
          <stop offset="55%" stopColor="#06B6D4" />
          <stop offset="100%" stopColor="#0891B2" />
        </linearGradient>

        <linearGradient id={cyanLowId} x1="12" y1="39" x2="52" y2="53" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#0EA5E9" stopOpacity="0.85" />
          <stop offset="100%" stopColor="#0369A1" stopOpacity="0.92" />
        </linearGradient>
      </defs>

      {/* Rounded obsidian container */}
      <rect
        x="2"
        y="2"
        width="60"
        height="60"
        rx="15"
        fill={`url(#${bgId})`}
        stroke={`url(#${borderId})`}
        strokeWidth="1.75"
      />

      {/* Ambient center signal aura */}
      <circle cx="32" cy="22" r="14" fill={`url(#${glowId})`} />

      {/* Bottom command deck plate */}
      <path
        d="M12 42.2L32 53L52 42.2L46.4 39L32 46.8L17.6 39L12 42.2Z"
        fill={`url(#${cyanLowId})`}
      />

      {/* Middle command deck plate */}
      <path
        d="M11.5 32.8L32 43.8L52.5 32.8L46.6 29.5L32 37.4L17.4 29.5L11.5 32.8Z"
        fill={`url(#${cyanMidId})`}
      />

      {/* Top main deck plate */}
      <path
        d="M32 10.5L52.5 21.5L32 32.5L11.5 21.5L32 10.5Z"
        fill={`url(#${deckTopId})`}
        stroke="#38BDF8"
        strokeOpacity="0.65"
        strokeWidth="1.5"
        strokeLinejoin="round"
      />

      {/* Rust-amber upper command crown */}
      <path
        d="M15.2 19.5L32 10.5L48.8 19.5"
        stroke={`url(#${rustId})`}
        strokeWidth="3"
        strokeLinecap="round"
        strokeLinejoin="round"
      />

      {/* Lateral deck telemetry nodes */}
      <circle cx="20.5" cy="21.5" r="1.5" fill="#38BDF8" fillOpacity="0.9" />
      <circle cx="43.5" cy="21.5" r="1.5" fill="#38BDF8" fillOpacity="0.9" />

      {/* Central glowing signal node */}
      <circle
        cx="32"
        cy="21.5"
        r="5.6"
        fill="#0B1220"
        stroke="#22D3EE"
        strokeWidth="1.8"
      />
      <circle cx="32" cy="21.5" r="3.2" fill={`url(#${rustId})`} />
      <circle cx="32" cy="21.5" r="1.25" fill="#FFF7ED" />
    </svg>
  );
}

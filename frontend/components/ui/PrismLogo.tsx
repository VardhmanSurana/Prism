import React, { useId } from 'react';

interface PrismLogoProps {
  /** Additional CSS classes for the root SVG element. */
  className?: string;
  /** Accessible label for screen readers. */
  alt?: string;
  /** When true, wraps the mark inside the dark obsidian rounded-tile backing. */
  framed?: boolean;
}

/**
 * PrismLogo - Crisp vector Optical Spectral brand mark usable at any UI size.
 */
export const PrismLogo: React.FC<PrismLogoProps> = ({
  className = 'w-full h-full',
  alt = 'Prism Logo',
  framed = false,
}) => {
  const rawId = useId().replace(/:/g, '');
  const bgId = `${rawId}-bg`;
  const borderId = `${rawId}-border`;
  const stemId = `${rawId}-stem`;
  const upperId = `${rawId}-upper`;
  const lowerId = `${rawId}-lower`;
  const stemEdgeId = `${rawId}-stem-edge`;
  const upperEdgeId = `${rawId}-upper-edge`;
  const lowerEdgeId = `${rawId}-lower-edge`;

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 256 256"
      fill="none"
      role="img"
      aria-label={alt}
      className={className}
    >
      <defs>
        {framed && (
          <>
            <radialGradient id={bgId} cx="50%" cy="35%" r="70%">
              <stop offset="0%" stopColor="#201E1C" />
              <stop offset="100%" stopColor="#11100F" />
            </radialGradient>
            <linearGradient id={borderId} x1="0" y1="0" x2="256" y2="256" gradientUnits="userSpaceOnUse">
              <stop offset="0%" stopColor="#FFFFFF" stopOpacity="0.16" />
              <stop offset="50%" stopColor="#FFFFFF" stopOpacity="0.06" />
              <stop offset="100%" stopColor="#E5A93C" stopOpacity="0.18" />
            </linearGradient>
          </>
        )}
        <linearGradient id={stemId} x1="106" y1="24" x2="62" y2="232" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#2AF5D2" />
          <stop offset="42%" stopColor="#12B5E5" />
          <stop offset="100%" stopColor="#1B45D6" />
        </linearGradient>
        <linearGradient id={upperId} x1="106" y1="28" x2="194" y2="122" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#D99B26" />
          <stop offset="52%" stopColor="#ED7D45" />
          <stop offset="100%" stopColor="#FF5F5E" />
        </linearGradient>
        <linearGradient id={lowerId} x1="106" y1="168" x2="188" y2="120" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#CE278D" />
          <stop offset="52%" stopColor="#7B2CBF" />
          <stop offset="100%" stopColor="#372B8A" />
        </linearGradient>
        <linearGradient id={stemEdgeId} x1="62" y1="24" x2="106" y2="232" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#B8FFF3" stopOpacity="0.9" />
          <stop offset="55%" stopColor="#5EEAD4" stopOpacity="0.45" />
          <stop offset="100%" stopColor="#60A5FA" stopOpacity="0.55" />
        </linearGradient>
        <linearGradient id={upperEdgeId} x1="106" y1="24" x2="194" y2="125.6" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#FDE68A" stopOpacity="0.85" />
          <stop offset="100%" stopColor="#FDA4AF" stopOpacity="0.65" />
        </linearGradient>
        <linearGradient id={lowerEdgeId} x1="106" y1="176.4" x2="194" y2="125.6" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#F472B6" stopOpacity="0.7" />
          <stop offset="100%" stopColor="#818CF8" stopOpacity="0.4" />
        </linearGradient>
      </defs>

      {framed && (
        <rect
          x="4"
          y="4"
          width="248"
          height="248"
          rx="56"
          fill={`url(#${bgId})`}
          stroke={`url(#${borderId})`}
          strokeWidth="3.5"
        />
      )}

      <g transform={framed ? 'translate(128,128) scale(0.76) translate(-128,-128)' : undefined}>
        <polygon
          points="106,125.614 150,100.21 194,125.614 106,176.421"
          fill={`url(#${lowerId})`}
          stroke={`url(#${lowerEdgeId})`}
          strokeWidth="1.35"
          strokeLinejoin="round"
        />
        <polygon
          points="106,24 194,74.807 194,125.614 106,74.807"
          fill={`url(#${upperId})`}
          stroke={`url(#${upperEdgeId})`}
          strokeWidth="1.35"
          strokeLinejoin="round"
        />
        <polygon
          points="62,49.403 106,24 106,232 62,206.597"
          fill={`url(#${stemId})`}
          stroke={`url(#${stemEdgeId})`}
          strokeWidth="1.35"
          strokeLinejoin="round"
        />
        <line
          x1="106"
          y1="24.5"
          x2="106"
          y2="231.5"
          stroke="#CFFAFE"
          strokeOpacity="0.75"
          strokeWidth="1.35"
          strokeLinecap="round"
        />
      </g>
    </svg>
  );
};

import React, { useState } from 'react';
import { motion, useReducedMotion } from 'framer-motion';

interface SwitchProps {
  label: string;
  checked: boolean;
  onToggle: () => void;
  disabled?: boolean;
  ariaLabel?: string;
  compact?: boolean;
}

/**
 * Switch - Astryx-inspired pill toggle switch with circular thumb, spring
 * motion, and reduced-motion support.
 */
export const Switch: React.FC<SwitchProps> = ({
  label,
  checked,
  onToggle,
  disabled = false,
  ariaLabel,
  compact = false,
}) => {
  const [isHovered, setIsHovered] = useState(false);
  const [isPressed, setIsPressed] = useState(false);
  const prefersReducedMotion = useReducedMotion();

  const trackWidth = 36;
  const trackHeight = 20;
  const padding = 2;
  const thumbSize = trackHeight - padding * 2; // 16px circle
  const travel = trackWidth - padding * 2 - thumbSize; // 16px

  const trackBg = checked
    ? isHovered && !disabled
      ? '#f5f0ed'
      : '#e5e2e0'
    : isHovered && !disabled
      ? '#3a3634'
      : '#2c2928';

  const thumbBg = checked ? '#151312' : '#a8a29e';

  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel || label}
      disabled={disabled}
      onClick={onToggle}
      onMouseEnter={() => setIsHovered(true)}
      onMouseLeave={() => {
        setIsHovered(false);
        setIsPressed(false);
      }}
      onPointerDown={() => !disabled && setIsPressed(true)}
      onPointerUp={() => setIsPressed(false)}
      onPointerCancel={() => setIsPressed(false)}
      className={`group flex items-center justify-between rounded-md text-left outline-none transition-colors focus-visible:ring-2 focus-visible:ring-[#e5a93c] focus-visible:ring-offset-2 focus-visible:ring-offset-[#151312] ${
        compact || !label ? 'gap-0 px-0 py-0' : 'w-full px-1 py-2'
      } ${disabled ? 'cursor-not-allowed opacity-40' : 'cursor-pointer'}`}
    >
      {label ? (
        <span
          className={`text-[13px] font-bold transition-colors duration-150 ${
            checked ? 'text-[#f7f8f8]' : 'text-[#8a8f98]'
          }`}
        >
          {label}
        </span>
      ) : null}

      <span
        aria-hidden="true"
        className="relative inline-flex shrink-0 items-center rounded-full border border-white/10 transition-colors duration-150"
        style={{
          width: trackWidth,
          height: trackHeight,
          padding,
          backgroundColor: trackBg,
        }}
      >
        <motion.span
          className="pointer-events-none block rounded-full shadow-sm"
          initial={false}
          animate={{
            x: checked ? travel : 0,
            scale: !disabled && isPressed && !prefersReducedMotion ? 1.12 : 1,
          }}
          transition={
            prefersReducedMotion
              ? { duration: 0 }
              : { type: 'spring', stiffness: 520, damping: 32 }
          }
          style={{
            width: thumbSize,
            height: thumbSize,
            backgroundColor: thumbBg,
            willChange: 'transform',
          }}
        />
      </span>
    </button>
  );
};

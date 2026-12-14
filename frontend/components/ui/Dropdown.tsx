import React, { useState, useRef, useEffect } from 'react';

interface DropdownProps<T> {
  value: T;
  onChange: (value: T) => void;
  options: { value: T; label: string }[];
  className?: string;
  triggerClassName?: string;
  style?: React.CSSProperties;
  optionStyle?: (value: T) => React.CSSProperties;
  placement?: 'down' | 'up';
  compact?: boolean;
}

export function Dropdown<T extends string | number>({
  value,
  onChange,
  options,
  className,
  triggerClassName,
  style,
  optionStyle,
  placement = 'down',
  compact = false,
}: DropdownProps<T>) {
  const [isOpen, setIsOpen] = useState(false);
  const containerRef = useRef<HTMLDivElement>(null);

  const selectedOption = options.find((opt) => opt.value === value);

  useEffect(() => {
    const handleClickOutside = (event: MouseEvent) => {
      if (containerRef.current && !containerRef.current.contains(event.target as Node)) {
        setIsOpen(false);
      }
    };
    const handleEscape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setIsOpen(false);
    };
    document.addEventListener('mousedown', handleClickOutside);
    document.addEventListener('keydown', handleEscape);
    return () => {
      document.removeEventListener('mousedown', handleClickOutside);
      document.removeEventListener('keydown', handleEscape);
    };
  }, []);

  return (
    <div ref={containerRef} className={`relative inline-block ${className || ''}`} style={style}>
      {/* Trigger Button */}
      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          setIsOpen((prev) => !prev);
        }}
        className={`w-full flex items-center justify-between gap-2 bg-[#171615] hover:bg-[#22201e] text-[#f5f0ed] border border-white/10 rounded-xl cursor-pointer transition-colors outline-none focus:border-[#e5a93c] ${
          compact ? 'px-2.5 py-1 text-[11px]' : 'px-3 py-2 text-xs'
        } ${triggerClassName || ''}`}
      >
        <span className="truncate select-none" style={optionStyle?.(value)}>
          {selectedOption?.label ?? String(value)}
        </span>
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth={2}
          className={`w-3.5 h-3.5 text-zinc-400 shrink-0 transition-transform duration-200 ${
            isOpen ? 'rotate-180' : ''
          }`}
        >
          <path strokeLinecap="round" strokeLinejoin="round" d="M19 9l-7 7-7-7" />
        </svg>
      </button>

      {/* Popover Content */}
      {isOpen && (
        <div
          className={`absolute left-0 w-full min-w-[140px] max-h-60 overflow-y-auto bg-[#1d1b1a] border border-white/10 rounded-xl shadow-2xl py-1.5 z-50 ${
            placement === 'up' ? 'bottom-full mb-1.5 origin-bottom' : 'top-full mt-1.5 origin-top'
          }`}
          style={{ animation: 'dropdownFadeIn 0.14s cubic-bezier(0.23, 1, 0.32, 1) forwards' }}
        >
          <style>{`
            @keyframes dropdownFadeIn {
              from {
                opacity: 0;
                transform: scaleY(0.95);
              }
              to {
                opacity: 1;
                transform: scaleY(1);
              }
            }
          `}</style>
          {options.map((opt) => {
            const isSelected = opt.value === value;
            return (
              <button
                key={String(opt.value)}
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onChange(opt.value);
                  setIsOpen(false);
                }}
                className={`w-full text-left px-3 py-1.5 text-xs flex items-center justify-between cursor-pointer transition-colors select-none ${
                  isSelected
                    ? 'bg-[#e5a93c]/15 text-[#e5a93c] font-medium'
                    : 'text-zinc-300 hover:bg-white/5 hover:text-white'
                }`}
              >
                <span className="truncate" style={optionStyle?.(opt.value)}>
                  {opt.label}
                </span>
                {isSelected && (
                  <svg
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    strokeWidth={2.5}
                    className="w-3.5 h-3.5 text-[#e5a93c] shrink-0 ml-1.5"
                  >
                    <path strokeLinecap="round" strokeLinejoin="round" d="M5 13l4 4L19 7" />
                  </svg>
                )}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

export default Dropdown;

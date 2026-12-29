import React, { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { SearchField } from "./SearchField";

export interface DropdownOption {
  value: string;
  label: string;
  disabled?: boolean;
}

interface DropdownProps {
  options: DropdownOption[];
  className?: string;
  selectedValue: string | null;
  onSelect: (value: string) => void;
  placeholder?: string;
  disabled?: boolean;
  onRefresh?: () => void;
  /** Puts a search field with this prompt on top, for long lists. */
  searchPlaceholder?: string;
}

export const Dropdown: React.FC<DropdownProps> = ({
  options,
  selectedValue,
  onSelect,
  className = "",
  placeholder,
  disabled = false,
  onRefresh,
  searchPlaceholder,
}) => {
  const { t, i18n } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const [query, setQuery] = useState("");
  const dropdownRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);

  const fold = (text: string) => text.toLocaleLowerCase(i18n.language);
  const shown = options.filter((option) =>
    fold(option.label).includes(fold(query.trim())),
  );

  useEffect(() => {
    const handleClickOutside = (event: MouseEvent) => {
      if (
        dropdownRef.current &&
        !dropdownRef.current.contains(event.target as Node)
      ) {
        setIsOpen(false);
      }
    };
    document.addEventListener("mousedown", handleClickOutside);
    return () => document.removeEventListener("mousedown", handleClickOutside);
  }, []);

  const selectedOption = options.find(
    (option) => option.value === selectedValue,
  );

  const handleSelect = (value: string) => {
    onSelect(value);
    setIsOpen(false);
    buttonRef.current?.focus();
  };

  const handleKeyDown = (event: React.KeyboardEvent) => {
    if (!isOpen) return;
    if (event.key === "Escape") {
      event.stopPropagation();
      setIsOpen(false);
      buttonRef.current?.focus();
    } else if (
      event.key === "Enter" &&
      event.target instanceof HTMLInputElement &&
      shown.length > 0
    ) {
      event.preventDefault();
      handleSelect(shown[0].value);
    }
  };

  const handleToggle = () => {
    if (disabled) return;
    if (!isOpen && onRefresh) onRefresh();
    setQuery("");
    setIsOpen(!isOpen);
  };

  return (
    <div
      className={`relative ${className}`}
      ref={dropdownRef}
      role="presentation"
      onKeyDown={handleKeyDown}
    >
      <button
        ref={buttonRef}
        type="button"
        aria-expanded={isOpen}
        className={`flex min-w-[180px] items-center justify-between rounded-md bg-chip py-1 ps-2.5 pe-2 text-start text-[13px] transition-colors duration-150 focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary/50 ${
          disabled
            ? "cursor-not-allowed opacity-50"
            : "cursor-pointer hover:bg-mid-gray/20"
        }`}
        onClick={handleToggle}
        disabled={disabled}
      >
        <span className="truncate">
          {selectedOption?.label || placeholder || t("common.choose")}
        </span>
        <svg
          className={`ms-2 h-3 w-3 shrink-0 text-sub transition-transform duration-200 ${isOpen ? "rotate-180" : ""}`}
          fill="none"
          stroke="currentColor"
          viewBox="0 0 24 24"
        >
          <path
            strokeLinecap="round"
            strokeLinejoin="round"
            strokeWidth={2}
            d="M19 9l-7 7-7-7"
          />
        </svg>
      </button>
      {isOpen && !disabled && (
        <div className="absolute top-full right-0 left-0 z-50 mt-1 flex max-h-60 flex-col rounded-lg bg-surface p-1 shadow-[0_0_0_1px_var(--color-line),0_10px_30px_-8px_rgb(0_0_0/0.25)]">
          {searchPlaceholder && (
            <SearchField
              value={query}
              onChange={setQuery}
              placeholder={searchPlaceholder}
              label={searchPlaceholder}
              className="mb-1 shrink-0"
              // Opened to pick from: typing starts at once.
              // eslint-disable-next-line jsx-a11y/no-autofocus
              autoFocus
            />
          )}
          <div className="overflow-y-auto">
            {shown.length === 0 ? (
              <div className="px-2 py-1 text-[13px] text-sub">
                {t("common.noOptionsFound")}
              </div>
            ) : (
              shown.map((option) => (
                <button
                  key={option.value}
                  type="button"
                  className={`w-full rounded-md px-2 py-1 text-start text-[13px] transition-colors duration-150 hover:bg-chip ${
                    selectedValue === option.value
                      ? "font-medium text-brand-text"
                      : ""
                  } ${option.disabled ? "cursor-not-allowed opacity-50" : ""}`}
                  onClick={() => handleSelect(option.value)}
                  disabled={option.disabled}
                >
                  <span className="truncate">{option.label}</span>
                </button>
              ))
            )}
          </div>
        </div>
      )}
    </div>
  );
};

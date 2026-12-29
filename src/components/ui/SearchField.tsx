import React from "react";
import { useTranslation } from "react-i18next";
import { Search, X } from "lucide-react";
import { IconButton } from "./IconButton";

interface SearchFieldProps {
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
  /** Accessible name. */
  label: string;
  className?: string;
  /** For a field that opens on request. */
  autoFocus?: boolean;
}

/** The one search box: magnifier, field and a clear button. */
export const SearchField: React.FC<SearchFieldProps> = ({
  value,
  onChange,
  placeholder,
  label,
  className = "",
  autoFocus = false,
}) => {
  const { t } = useTranslation();
  return (
    <div className={`relative ${className}`}>
      <Search
        width={15}
        height={15}
        className="absolute start-3 top-1/2 -translate-y-1/2 text-faint pointer-events-none"
        aria-hidden
      />
      <input
        type="search"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        aria-label={label}
        // eslint-disable-next-line jsx-a11y/no-autofocus
        autoFocus={autoFocus}
        className="w-full rounded-lg border-0 bg-chip py-1.5 ps-9 pe-8 text-[13px] text-text placeholder:text-faint focus:outline-none focus:ring-2 focus:ring-logo-primary/40 [&::-webkit-search-cancel-button]:hidden"
      />
      {value.length > 0 && (
        <IconButton
          onClick={() => onChange("")}
          label={t("common.clear")}
          size="sm"
          className="absolute end-2 top-1/2 -translate-y-1/2"
        >
          <X width={14} height={14} />
        </IconButton>
      )}
    </div>
  );
};

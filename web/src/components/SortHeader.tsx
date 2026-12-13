import { ArrowDown, ArrowUp, ArrowUpDown } from "lucide-react";

export type SortDirection = "asc" | "desc";

export interface SortState<K extends string> {
  key: K;
  dir: SortDirection;
}

export function toggleSort<K extends string>(
  prev: SortState<K>,
  key: K,
  defaultDir: SortDirection = "asc",
): SortState<K> {
  if (prev.key === key) {
    return { key, dir: prev.dir === "asc" ? "desc" : "asc" };
  }
  return { key, dir: defaultDir };
}

interface SortHeaderProps<K extends string> {
  label: string;
  sortKey: K;
  current: SortState<K>;
  onSort: (key: K) => void;
  className?: string;
  align?: "left" | "right";
  compact?: boolean;
}

export function SortHeader<K extends string>({
  label,
  sortKey,
  current,
  onSort,
  className = "",
  align = "left",
  compact = false,
}: SortHeaderProps<K>) {
  const active = current.key === sortKey;
  const ariaSort = active
    ? current.dir === "asc"
      ? "ascending"
      : "descending"
    : "none";

  return (
    <th
      scope="col"
      aria-sort={ariaSort}
      className={`${compact ? "px-3" : "px-4"} py-3 font-medium ${align === "right" ? "text-right" : "text-left"} ${className}`}
    >
      <button
        type="button"
        onClick={() => onSort(sortKey)}
        className={`inline-flex items-center gap-1 rounded px-1 py-0.5 text-[13px] font-medium transition-colors hover:bg-[var(--surface-2)] hover:text-slate-100 ${
          active ? "text-[var(--brand-ink)]" : "text-slate-400"
        }`}
      >
        <span>{label}</span>
        {active ? (
          current.dir === "asc" ? (
            <ArrowUp className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          ) : (
            <ArrowDown className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          )
        ) : (
          <ArrowUpDown className="h-3 w-3 shrink-0 opacity-45" aria-hidden="true" />
        )}
      </button>
    </th>
  );
}

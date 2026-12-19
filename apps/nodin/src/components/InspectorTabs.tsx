import { ReactNode, useId } from "react";

export type TabId = "editor" | "runs" | "access";
const TABS: { id: TabId; label: string }[] = [
  { id: "editor", label: "Editor" },
  { id: "runs", label: "Executions" },
  { id: "access", label: "Access" },
];

/**
 * Accessible tabs for the right-hand panel. Inactive panels stay mounted
 * (hidden) so their state and controls persist while switching.
 */
export function InspectorTabs({
  tab,
  onChange,
  children,
}: {
  tab: TabId;
  onChange: (tab: TabId) => void;
  children: Record<TabId, ReactNode>;
}) {
  const base = useId();
  const move = (delta: number) => {
    const i = TABS.findIndex((t) => t.id === tab);
    const next = TABS[(i + delta + TABS.length) % TABS.length].id;
    onChange(next);
    document.getElementById(`${base}-tab-${next}`)?.focus();
  };
  return (
    <>
      <div
        className="tabs"
        role="tablist"
        aria-label="Inspector sections"
        onKeyDown={(e) => {
          if (e.key === "ArrowRight") move(1);
          if (e.key === "ArrowLeft") move(-1);
        }}
      >
        {TABS.map((t) => (
          <button
            key={t.id}
            id={`${base}-tab-${t.id}`}
            role="tab"
            aria-selected={tab === t.id}
            aria-controls={`${base}-panel-${t.id}`}
            tabIndex={tab === t.id ? 0 : -1}
            onClick={() => onChange(t.id)}
          >
            {t.label}
          </button>
        ))}
      </div>
      {TABS.map((t) => (
        <div
          key={t.id}
          id={`${base}-panel-${t.id}`}
          role="tabpanel"
          aria-labelledby={`${base}-tab-${t.id}`}
          hidden={tab !== t.id}
          className="tabpanel"
        >
          {children[t.id]}
        </div>
      ))}
    </>
  );
}

import { useState } from "react";

/**
 * An amount in dollars, committed when the field loses focus or Enter is pressed. It holds its own draft: give it a
 * `key` that changes with the saved value so a value that changes from outside (going back to the global one) shows.
 */
export function UsdInput({ value, label, hint, onSave }: { value: number; label: string; hint?: string; onSave: (n: number) => void }) {
  const [draft, setDraft] = useState(String(value));
  const commit = () => {
    const n = Number(draft.replace(",", "."));
    if (Number.isFinite(n) && n >= 0 && n !== value) onSave(n);
    else setDraft(String(value));
  };
  return (
    <div className="row">
      <input
        type="number"
        min="0"
        step="any"
        inputMode="decimal"
        aria-label={label}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && commit()}
      />
      {hint && <span className="muted small">{hint}</span>}
    </div>
  );
}

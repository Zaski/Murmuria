import type { Phase } from "./api";
import { t } from "./i18n";

/** The two phases a project can be worked in, each with what it means. */
export function PhasePick({ value, onPick }: { value: Phase; onPick: (p: Phase) => void }) {
  return (
    <div className="phase-pick">
      <div className="pick-row" role="radiogroup" aria-label={t("phase.label")}>
        {(["prototype", "product"] as const).map((v) => (
          <button key={v} type="button" role="radio" aria-checked={value === v} className={`pick ${value === v ? "on" : ""}`} onClick={() => value !== v && onPick(v)}>
            <b>{t(`phase.${v}`)}</b>
            <span>{t(`phase.${v}.hint`)}</span>
          </button>
        ))}
      </div>
      <p className="muted small">{t("phase.same")}</p>
    </div>
  );
}

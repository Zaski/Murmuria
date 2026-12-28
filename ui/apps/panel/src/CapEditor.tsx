// How far the team may go with Claude's plan: one cap per window, for good or only until the window starts again.
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api, type Cap, type UsageWindow } from "./api";
import { at, fmt, t, tx } from "./i18n";

const WINDOWS = ["weekly", "five_hour"] as const;

/** Every project's caps, or one project's own. */
export function Caps({ project }: { project?: number }) {
  const caps = useQuery({ queryKey: ["caps", project ?? 0], queryFn: () => (project === undefined ? api.globalCaps() : api.caps(project)) });
  const now = useQuery({ queryKey: ["usage-now"], queryFn: api.usageNow, refetchInterval: 30_000 });
  const claude = now.data?.providers.find((p) => p.provider === "claude");
  if (!caps.data) return null;
  return (
    <div className="caps">
      {WINDOWS.map((w) => (
        <CapCard key={w} project={project} window={w} cap={caps.data[w]} used={claude?.windows[w].used_pct ?? null} resets={claude?.windows[w].resets_at ?? null} />
      ))}
    </div>
  );
}

function CapCard({ project, window, cap, used, resets }: { project?: number; window: UsageWindow; cap: Cap; used: number | null; resets: number | null }) {
  const client = useQueryClient();
  const [draft, setDraft] = useState<number | null>(null);
  const [once, setOnce] = useState(false);
  const set = useMutation({
    mutationFn: () =>
      api.addCap({ project_id: project ?? null, window, pct: draft!, may_exceed_global: project !== undefined, ends_at: once && resets !== null ? resets : null }),
    onSuccess: () => setDraft(null),
    onSettled: () => {
      for (const key of ["caps", "usage", "usage-now"]) void client.invalidateQueries({ queryKey: [key] });
    },
  });
  const pct = Math.round(cap.pct);
  const shown = draft ?? pct;
  const temporary = cap.source.kind === "temporary" ? cap.source : null;
  const name = tx(`usage.window.${window}`);
  return (
    <section className="tile cap-card" aria-label={name}>
      <h3>{name}</h3>
      <p className="cap-now">
        <b>{shown} %</b> <span>{used === null ? t("caps.of") : fmt("caps.usedNow", { pct: Math.round(used) })}</span>
      </p>
      <span className="cap-track">
        {used !== null && <i style={{ width: `${Math.min(100, used)}%` }} className={used >= shown ? "bad" : ""} aria-hidden="true" />}
        <input type="range" min={0} max={100} step={5} value={shown} aria-label={fmt("caps.set", { window: name })} onChange={(e) => setDraft(Number(e.target.value))} />
      </span>
      {draft === null || draft === pct ? (
        <p>
          {temporary
            ? temporary.ends_at
              ? fmt("caps.until", { when: at(temporary.ends_at), pct: Math.round(cap.fixed) })
              : fmt("caps.untilEvent", { pct: Math.round(cap.fixed) })
            : project !== undefined && cap.source.kind !== "project"
              ? t("caps.fromAll")
              : t("caps.always")}
          {(cap.above_global || cap.clamped) && ` ${t(cap.clamped ? "caps.clamped" : "caps.above")}`}
        </p>
      ) : (
        <div className="tile-acts">
          {resets !== null && (
            <label className="switch-row">
              <span className="switch">
                <input type="checkbox" checked={once} onChange={(e) => setOnce(e.target.checked)} />
                <span aria-hidden="true" />
              </span>
              {fmt("caps.once", { when: at(resets) })}
            </label>
          )}
          <button className="small" onClick={() => setDraft(null)}>
            {t("money.cancel")}
          </button>
          <button className="small primary" disabled={set.isPending} onClick={() => set.mutate()}>
            {fmt("caps.save", { pct: draft })}
          </button>
        </div>
      )}
      {draft !== null && draft !== pct && temporary && !once && temporary.ends_at && <p>{fmt("caps.afterTemporary", { when: at(temporary.ends_at) })}</p>}
      {set.isError && <p className="field-error">{t("settings.failed")}</p>}
    </section>
  );
}

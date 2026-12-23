import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useRef, useState } from "react";
import { api, type UsageTotals, type WindowUse } from "./api";
import { Avatar } from "./Avatar";
import { capText } from "./caps";
import { count, fmt, lang, t, tx, usd } from "./i18n";
import { ROLES, type Role, roleName } from "./people";
import { hasUsage, meter, RANGES, type Range, rangeFrom, shares, usageError } from "./usageView";

const compact = new Intl.NumberFormat(lang, { notation: "compact", maximumFractionDigits: 1 });

/** The project's usage: what it cost in a range, by role and by task, and where it stands against its caps now. */
export function Usage({ id }: { id: number }) {
  // The range's start is fixed when it is picked, so the query's key stays the same between renders.
  const [range, setRange] = useState<{ range: Range; from: number | undefined }>(() => ({
    range: "week",
    from: rangeFrom("week", Date.now()),
  }));
  const summary = useQuery({
    queryKey: ["usage-summary", id, range.from],
    queryFn: () => api.usageSummary(id, range.from),
    placeholderData: keepPreviousData,
  });
  const usage = useQuery({ queryKey: ["usage", id], queryFn: () => api.usage(id), refetchInterval: 30_000 });
  const caps = useQuery({ queryKey: ["caps", id], queryFn: () => api.caps(id) });
  // While the new range loads and after it lands, the part below keeps at least the height it had: a shorter
  // list never pulls the page up under the reader.
  const body = useRef<HTMLDivElement>(null);
  const [minHeight, setMinHeight] = useState<number | undefined>(undefined);
  const pick = (r: Range) => {
    if (r === range.range) return;
    setMinHeight(body.current?.offsetHeight || undefined);
    setRange({ range: r, from: rangeFrom(r, Date.now()) });
  };
  const s = summary.data;
  const roleShares = shares(s?.by_role ?? []);
  const taskShares = shares(s?.by_task ?? []);
  return (
    <div className="usage">
      <section className="usage-windows" aria-label={t("usage.windows")}>
        {(["five_hour", "weekly"] as const).map((w) =>
          usage.data ? <WindowMeter key={w} window={w} use={usage.data[w]} cap={caps.data?.[w].pct} /> : null,
        )}
      </section>
      <div className="usage-bar">
        <h2>{t("usage.spent")}</h2>
        <div className="segmented" role="radiogroup" aria-label={t("usage.range")}>
          {RANGES.map((r) => (
            <button
              key={r}
              type="button"
              role="radio"
              aria-checked={range.range === r}
              className={range.range === r ? "on" : ""}
              onClick={() => pick(r)}
            >
              {tx(`usage.range.${r}`)}
            </button>
          ))}
        </div>
      </div>
      <div ref={body} className={`usage-body ${summary.isPlaceholderData ? "loading" : ""}`} style={{ minHeight }} aria-busy={summary.isFetching}>
        {summary.isError && !s ? (
          <p className="field-error">{usageError(summary.error)}</p>
        ) : !s ? null : !hasUsage(s) ? (
          <p className="empty-line">{t("usage.empty")}</p>
        ) : (
          <>
            <Totals totals={s.totals} />
            <Breakdown title={t("usage.byRole")} n={s.by_role.length}>
              <ul className="usage-rows">
                {s.by_role.map((r, i) => (
                  <li key={r.role} className="usage-row">
                    <span className="usage-who">
                      {r.role in ROLES && <Avatar role={r.role as Role} size={22} />}
                      {roleName(r.role)}
                    </span>
                    <Share pct={roleShares[i]} />
                    <RowCost totals={r} />
                  </li>
                ))}
              </ul>
            </Breakdown>
            {s.by_task.length > 0 && (
              <Breakdown title={t("usage.byTask")} n={s.by_task.length}>
                <ul className="usage-rows">
                  {s.by_task.map((x, i) => (
                    <li key={x.task_id}>
                      <Link
                        className="usage-row link"
                        to="/p/$projectId/$tab"
                        params={{ projectId: String(id), tab: "board" }}
                        search={{ task: x.task_id }}
                      >
                        <span className="usage-who">
                          <span className="faint">#{x.task_id}</span> <span className="usage-title">{x.title || `#${x.task_id}`}</span>
                        </span>
                        <Share pct={taskShares[i]} />
                        <RowCost totals={x} />
                      </Link>
                    </li>
                  ))}
                </ul>
              </Breakdown>
            )}
          </>
        )}
      </div>
    </div>
  );
}

/** One window now: the share of the budget used, the project's cap marked on the bar, and what this project spent. */
function WindowMeter({ window, use, cap }: { window: "five_hour" | "weekly"; use: WindowUse; cap?: number }) {
  const capPct = cap ?? use.cap_pct;
  const m = meter(use.used_pct, capPct);
  const label = tx(`usage.window.${window}`);
  return (
    <div className="card usage-window">
      <div className="usage-window-head">
        <h3>{label}</h3>
        {use.over && (
          <span
            className="chip bad"
            title={capText({ window: use.over.window, used: Math.floor(use.over.used_pct), cap: Math.round(use.over.cap_pct), resumesAt: use.over.resumes_at })}
          >
            {t("caps.reached")}
          </span>
        )}
      </div>
      {m.measured ? (
        <>
          <p className="usage-big">
            {fmt("usage.of", { used: Math.round(use.used_pct!), cap: Math.round(capPct) })}
          </p>
          <div
            className="usage-meter"
            role="meter"
            aria-label={label}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(m.width)}
          >
            <span className={`fill ${m.tone}`} style={{ width: `${m.width}%` }} />
            {m.cap < 100 && <span className="cap" style={{ left: `${m.cap}%` }} title={fmt("usage.capMark", { cap: Math.round(capPct) })} />}
          </div>
        </>
      ) : (
        <p className="usage-big muted">{t("usage.noBudget")}</p>
      )}
      <p className="small muted">{fmt("usage.project", { usd: usd(use.project_usd) })}</p>
    </div>
  );
}

/** The range at a glance: what it cost, how many runs, and the tokens they moved. */
function Totals({ totals }: { totals: UsageTotals }) {
  const tokens = totals.tokens_in + totals.tokens_out + totals.tokens_cache;
  return (
    <div className="usage-totals">
      <div className="card usage-stat">
        <span className="muted small">{t("usage.cost")}</span>
        <strong>{usd(totals.cost_usd)}</strong>
      </div>
      <div className="card usage-stat">
        <span className="muted small">{t("usage.runs")}</span>
        <strong>{totals.runs}</strong>
      </div>
      {tokens > 0 && (
        <div className="card usage-stat">
          <span className="muted small">{t("usage.tokens")}</span>
          <strong>{compact.format(tokens)}</strong>
          <span className="faint small">
            {fmt("usage.tokensSplit", {
              in: compact.format(totals.tokens_in),
              out: compact.format(totals.tokens_out),
              cache: compact.format(totals.tokens_cache),
            })}
          </span>
        </div>
      )}
    </div>
  );
}

function Breakdown({ title, n, children }: { title: string; n: number; children: React.ReactNode }) {
  return (
    <details className="card usage-breakdown">
      <summary>
        {title} <span className="count">{n}</span>
      </summary>
      {children}
    </details>
  );
}

function Share({ pct }: { pct: number }) {
  return (
    <span className="usage-share" aria-hidden="true">
      <span style={{ width: `${pct}%` }} />
    </span>
  );
}

function RowCost({ totals }: { totals: UsageTotals }) {
  return (
    <span className="usage-cost">
      <b>{usd(totals.cost_usd)}</b>
      <span className="faint small">{count("task.runs", totals.runs)}</span>
    </span>
  );
}

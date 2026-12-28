import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useRef, useState } from "react";
import { api, type ChosenTask, type UsageEvent, type UsageSummary, type UsageTotals, type WindowUse } from "./api";
import { Avatar } from "./Avatar";
import { capText, eventText, lastEvents } from "./caps";
import { at, count, est, fmt, lang, t, tx, usd } from "./i18n";
import { Icon } from "./icons";
import { ROLES, type Role, roleName, useDepartments } from "./people";
import {
  axisLabel,
  bucketLabel,
  chosenText,
  departmentTitle,
  direction,
  hasUsage,
  meter,
  modelTitle,
  movedText,
  RANGES,
  type Range,
  rangeFrom,
  requestTitle,
  shares,
  tokensOf,
  trendBars,
  usageError,
  usedText,
} from "./usageView";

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
    // The range travels with its numbers, so the comparison line never names another range while the old data shows.
    queryFn: async () => ({ summary: await api.usageSummary(id, range.from), range: range.range }),
    placeholderData: keepPreviousData,
  });
  const usage = useQuery({ queryKey: ["usage", id], queryFn: () => api.usage(id), refetchInterval: 30_000 });
  const caps = useQuery({ queryKey: ["caps", id], queryFn: () => api.caps(id) });
  const departments = useDepartments(id).data?.departments;
  // While the new range loads and after it lands, the part below keeps at least the height it had: a shorter
  // list never pulls the page up under the reader.
  const body = useRef<HTMLDivElement>(null);
  const [minHeight, setMinHeight] = useState<number | undefined>(undefined);
  const pick = (r: Range) => {
    if (r === range.range) return;
    setMinHeight(body.current?.offsetHeight || undefined);
    setRange({ range: r, from: rangeFrom(r, Date.now()) });
  };
  const events = lastEvents(caps.data?.events ?? []);
  const s = summary.data?.summary;
  const roleShares = shares(s?.by_role ?? []);
  const taskShares = shares(s?.by_task ?? []);
  const departmentShares = shares(s?.by_department ?? []);
  const modelShares = shares(s?.by_model ?? []);
  const requestShares = shares(s?.by_request ?? []);
  return (
    <div className="usage">
      <section className="usage-windows" aria-label={t("usage.windows")}>
        {(["five_hour", "weekly"] as const).map((w) =>
          usage.data ? (
            <WindowMeter key={w} project={id} window={w} use={usage.data[w]} cap={caps.data?.[w].pct} event={events[w]} />
          ) : null,
        )}
      </section>
      <section className="card usage-spent">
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
              <p className="hint">{t("money.estimated.legend")}</p>
              <Trend summary={s} range={summary.data!.range} />
              <Breakdown title={t("usage.byRole")} n={s.by_role.length}>
                <ul className="usage-rows">
                  {s.by_role.map((r, i) => (
                    <UsageLine key={r.role} pct={roleShares[i]} totals={r}>
                      {r.role in ROLES && <Avatar role={r.role as Role} size={22} />}
                      {roleName(r.role)}
                    </UsageLine>
                  ))}
                </ul>
              </Breakdown>
              {s.by_department.length > 0 && (
                <Breakdown title={t("usage.byDepartment")} n={s.by_department.length}>
                  <ul className="usage-rows">
                    {s.by_department.map((d, i) => (
                      <UsageLine key={d.department} pct={departmentShares[i]} totals={d}>
                        {departmentTitle(d.department, departments)}
                      </UsageLine>
                    ))}
                  </ul>
                </Breakdown>
              )}
              {s.by_model.length > 0 && (
                <Breakdown title={t("usage.byModel")} n={s.by_model.length}>
                  <ul className="usage-rows">
                    {s.by_model.map((m, i) => (
                      <UsageLine key={`${m.provider}/${m.model}`} pct={modelShares[i]} totals={m}>
                        {modelTitle(m)}
                      </UsageLine>
                    ))}
                  </ul>
                </Breakdown>
              )}
              {s.by_request.length > 0 && (
                <Breakdown title={t("usage.byRequest")} n={s.by_request.length}>
                  <ul className="usage-rows">
                    {s.by_request.map((r, i) => (
                      <li key={r.request_id}>
                        <Link
                          className="usage-row link"
                          to="/p/$projectId/requests/$number"
                          params={{ projectId: String(id), number: String(r.number) }}
                          resetScroll={false}
                        >
                          <span className="usage-who">
                            <span className="usage-title">{requestTitle(r)}</span>
                          </span>
                          <Share pct={requestShares[i]} />
                          <RowCost totals={r} />
                        </Link>
                      </li>
                    ))}
                  </ul>
                  {s.outside_request.runs > 0 && (
                    <p className="hint">
                      {fmt("usage.outsideRequest", { cost: est(s.outside_request.cost_usd), runs: count("task.runs", s.outside_request.runs) })}
                    </p>
                  )}
                </Breakdown>
              )}
              {s.by_task.length > 0 && (
                <Breakdown title={t("usage.byTask")} n={s.by_task.length}>
                  <ul className="usage-rows">
                    {s.by_task.map((x, i) => (
                      <TaskLine key={x.task_id} project={id} task={x}>
                        <Share pct={taskShares[i]} />
                        <RowCost totals={x} />
                      </TaskLine>
                    ))}
                  </ul>
                </Breakdown>
              )}
              {s.chosen.length > 0 && (
                <Breakdown title={t("usage.chosen")} n={s.chosen.length}>
                  <p className="hint">{t("usage.chosen.hint")}</p>
                  <ul className="usage-rows">
                    {s.chosen.map((d) => (
                      <li key={d.department}>
                        <details className="usage-chosen">
                          <summary>
                            <span className="usage-who">
                              <Icon name="right" size={14} />
                              {departmentTitle(d.department, departments)}
                            </span>
                            <ChosenLine models={d.chosen} used={d.used} group={d} />
                          </summary>
                          <ul className="usage-rows">
                            {d.tasks.map((x) => (
                              <TaskLine key={x.task_id} project={id} task={x} className="usage-chosen-task">
                                <ChosenLine models={x.chosen} used={x.used} group={x} effort={x.effort} />
                              </TaskLine>
                            ))}
                          </ul>
                        </details>
                      </li>
                    ))}
                  </ul>
                </Breakdown>
              )}
            </>
          )}
        </div>
      </section>
    </div>
  );
}

/** One window now: the share of the plan used, the project's cap marked on the bar, and what this project's work is worth. */
function WindowMeter({
  project,
  window,
  use,
  cap,
  event,
}: {
  project: number;
  window: "five_hour" | "weekly";
  use: WindowUse;
  cap?: number;
  event: UsageEvent | null;
}) {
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
        <Link className="link-pill" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "settings" }} hash="caps">
          {t("caps.change")}
        </Link>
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
      {use.resets_at && <p className="small muted">{fmt("usage.resets", { when: at(use.resets_at) })}</p>}
      {event && <LastEvent event={event} />}
      <p className="small muted">
        {fmt("usage.project", { paid: usd(use.project_paid_usd), saved: est(use.project_usd - use.project_paid_usd) })}
      </p>
    </div>
  );
}

/** The last reset or promotion of a window, as a quiet line; what showed it opens under the line. */
function LastEvent({ event }: { event: UsageEvent }) {
  if (!event.evidence) return <p className="small muted">{eventText(event)}</p>;
  return (
    <details className="usage-event small muted">
      <summary>{eventText(event)}</summary>
      <p lang="en">{event.evidence}</p>
    </details>
  );
}

/** The range at a glance: what was really charged, what the plan saved, how many runs, and the tokens they moved. */
function Totals({ totals }: { totals: UsageTotals }) {
  const tokens = totals.tokens_in + totals.tokens_out + totals.tokens_cache;
  return (
    <div className="usage-totals">
      <div className="card usage-stat">
        <span className="muted small">{t("usage.paid")}</span>
        <strong>{usd(totals.paid_usd)}</strong>
        <span className="faint small">{t(totals.paid_usd > 0 ? "usage.paid.some" : "usage.paid.none")}</span>
      </div>
      <div className="card usage-stat">
        <span className="muted small">{t("usage.saved")}</span>
        <strong>{est(totals.cost_usd - totals.paid_usd)}</strong>
        <span className="faint small">{t("usage.saved.hint")}</span>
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

/**
 * How the cost moved over the range, one bar per hour or day, and which way it went against the period before.
 * The plot is one focusable element: hover, a tap or the arrow keys pick a bucket, and the readout says what it
 * cost. The readout and the line keep their height when empty, so a new range never moves the page.
 */
function Trend({ summary: s, range }: { summary: UsageSummary; range: Range }) {
  const [picked, setPicked] = useState<number | null>(null);
  const n = s.series.length;
  const sel = picked !== null && picked < n ? picked : null;
  if (!s.series.some((b) => b.runs > 0)) return null;
  const { heights } = trendBars(s.series);
  const tokens = (v: number) => fmt("usage.trend.tokens", { n: compact.format(v) });
  const b = sel === null ? null : s.series[sel];
  const dir = range === "all" ? null : direction(s.totals, s.previous);
  const line =
    dir && s.previous
      ? fmt(`usage.trend.${dir.dir}`, {
          pct: dir.pct,
          before: tx(`usage.trend.before.${range}`),
          was: dir.by === "cost" ? est(s.previous.cost_usd) : tokens(tokensOf(s.previous)),
        })
      : "";
  const move = (e: React.KeyboardEvent) => {
    const last = n - 1;
    const at = sel ?? last;
    const to =
      e.key === "ArrowLeft" ? Math.max(0, at - 1) : e.key === "ArrowRight" ? Math.min(last, at + 1) : e.key === "Home" ? 0 : e.key === "End" ? last : null;
    if (to === null) return;
    e.preventDefault();
    setPicked(to);
  };
  return (
    <section className="card usage-trend">
      <div className="usage-trend-head">
        <h3>{t("usage.trend")}</h3>
        <p className="usage-trend-readout" role="status">
          {b && (
            <>
              <span>{bucketLabel(b, s.step)}</span>
              <b>{est(b.cost_usd)}</b>
              <span className="muted">{tokens(tokensOf(b))}</span>
            </>
          )}
        </p>
      </div>
      <div
        className="usage-trend-plot"
        tabIndex={0}
        role="group"
        aria-label={tx(`usage.trend.chart.${s.step}`)}
        onFocus={() => setPicked((p) => (p !== null && p < n ? p : n - 1))}
        onBlur={() => setPicked(null)}
        onKeyDown={move}
        onPointerLeave={(e) => e.pointerType === "mouse" && setPicked(null)}
      >
        <svg aria-hidden="true" viewBox={`0 0 ${n} 100`} preserveAspectRatio="none">
          {sel !== null && <rect className="col" x={sel} y={0} width={1} height={100} />}
          {heights.map((h, i) => (h > 0 ? <rect key={i} className="spend" x={i + 0.15} y={100 - h} width={0.7} height={h} /> : null))}
          <line className="base" x1={0} y1={100} x2={n} y2={100} vectorEffect="non-scaling-stroke" />
          {s.series.map((_, i) => (
            <rect
              key={`hit-${i}`}
              data-bucket={i}
              x={i}
              y={0}
              width={1}
              height={100}
              fill="transparent"
              pointerEvents="all"
              onPointerEnter={() => setPicked(i)}
              onClick={() => setPicked(i)}
            />
          ))}
        </svg>
      </div>
      <div className="usage-trend-axis">
        <span>{axisLabel(s.series[0].start, s.step)}</span>
        <span>{s.to === null ? t("usage.trend.now") : axisLabel(s.series[n - 1].end, s.step)}</span>
      </div>
      <p className="usage-trend-line">{line}</p>
    </section>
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

/** What the head chose for a group of orders against what its seats' runs used, and what was moved. */
function ChosenLine({
  models,
  used,
  group,
  effort,
}: {
  models: string[];
  used: ChosenTask["used"];
  group: Pick<ChosenTask, "runs" | "escalated" | "rerouted">;
  effort?: string;
}) {
  return (
    <span className="usage-chosen-line">
      <span>
        <span className="faint small">{t("usage.chosen.picked")}</span> {chosenText(models, effort)}
      </span>
      <span>
        <span className="faint small">{t("usage.chosen.ran")}</span> {usedText(used, group.runs)}
      </span>
      <span className="faint small">{movedText(group)}</span>
    </span>
  );
}

/** One row of a breakdown that opens nothing: who, their share of the range and what they cost. */
function UsageLine({ pct, totals, children }: { pct: number; totals: UsageTotals; children: React.ReactNode }) {
  return (
    <li className="usage-row">
      <span className="usage-who">{children}</span>
      <Share pct={pct} />
      <RowCost totals={totals} />
    </li>
  );
}

/** A row for one task that opens its card on the board without moving the page. */
function TaskLine({
  project,
  task,
  className = "",
  children,
}: {
  project: number;
  task: { task_id: number; title: string };
  className?: string;
  children: React.ReactNode;
}) {
  return (
    <li>
      <Link
        className={`usage-row link ${className}`}
        to="/p/$projectId/$tab"
        params={{ projectId: String(project), tab: "board" }}
        search={{ task: task.task_id }}
        resetScroll={false}
      >
        <span className="usage-who">
          <span className="faint">#{task.task_id}</span> <span className="usage-title">{task.title || `#${task.task_id}`}</span>
        </span>
        {children}
      </Link>
    </li>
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
      <b title={t("money.estimated.hint")}>{est(totals.cost_usd)}</b>
      <span className="faint small">{count("task.runs", totals.runs)}</span>
    </span>
  );
}

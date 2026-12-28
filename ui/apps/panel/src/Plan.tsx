// A request's plan, as Project direction made it: what the request is, who works on it and how, what it is expected
// to cost against the week, its tasks, and what Rumbo decided on the owner's behalf. A plan that waits at its kickoff
// shows the go-ahead first: go ahead, do not go on, or ask for another plan with a comment.
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import {
  api,
  type BehalfChoice,
  type CouncilEntry,
  type Decision,
  type DecisionOption,
  type DirectionBrief,
  type PlanMember,
  type PlanView,
  type RequestState,
} from "./api";
import { Avatar, Face } from "./Avatar";
import { est, fmt, t, tx } from "./i18n";
import { Icon } from "./icons";
import { deptHue } from "./people";

/** A department's name in the owner's language: the house's by key, a project's own as written. */
export function memberName(m: Pick<PlanMember, "department" | "name">): string {
  const key = `dept.${m.department}`;
  const word = tx(key);
  return word === key ? m.name || m.department : word;
}

/** The two answers of a kickoff: go ahead and do not go on. */
export function kickoffOptions(d: Pick<Decision, "options"> | undefined): { go?: DecisionOption; drop?: DecisionOption } {
  return { go: d?.options.find((o) => o.effect === "go"), drop: d?.options.find((o) => o.effect === "dropped") };
}

/** Rounded for people: 12.4 → 12, below 1 one decimal. */
export function pct(v: number): string {
  return v >= 1 || v === 0 ? String(Math.round(v)) : v.toFixed(1);
}

/** The tone of a plan's state: waiting for the owner (or stopped until they act), under way, finished, or stopped. */
export function stateTone(s: RequestState): "warn" | "busy" | "ok" | "info" {
  if (s === "kickoff" || s === "vetoed") return "warn";
  if (s === "planning" || s === "replanning" || s === "filed" || s === "fallback") return "busy";
  if (s === "done") return "ok";
  return "info";
}

/** One line under a receipt on what Project direction made of the request. */
export function planLine(state: RequestState, brief: DirectionBrief | null): string {
  if (!brief || state === "planning" || state === "replanning") return tx(`plan.state.${state}`);
  const progress = brief.task_count > 0 ? `, ${fmt("plan.progress", { done: brief.tasks_done, n: brief.task_count })}` : "";
  return `${tx(`plan.state.${state}`)}${progress}`;
}

export function PlanPage({ project, number }: { project: number; number: number }) {
  const q = useQuery({ queryKey: ["plan", project, number], queryFn: () => api.plan(project, number), retry: false });
  const requests = useQuery({ queryKey: ["requests", project], queryFn: () => api.requests(project) });
  const r = requests.data?.find((x) => x.number === number);
  if (q.isError) {
    return (
      <article className="decision-page plan-page">
        <p className="empty-line">{(q.error as { status?: number }).status === 404 ? t("plan.missing") : t("plan.failed")}</p>
      </article>
    );
  }
  if (!q.data) return <p className="empty-line">{t("plan.loading")}</p>;
  const { state, plan } = q.data;
  const code = r?.code ?? `R-${number}`;
  return (
    <article className="decision-page plan-page">
      <header className="decision-hero">
        <span className="asker">
          <Avatar role="direction" size={30} />
          {fmt("plan.title", { code })}
        </span>
        <h2>{r?.owner_title ?? code}</h2>
        {plan?.owner_summary && <p className="lead-line">{plan.owner_summary}</p>}
        <div className="hero-facts">
          <span className={`chip ${stateTone(state)}`} role="status">
            <Icon name={state === "kickoff" || state === "vetoed" ? "pause" : state === "done" ? "check" : "info"} /> {tx(`plan.state.${state}`)}
          </span>
          {plan && plan.version > 1 && <span className="chip">{fmt("plan.version", { n: plan.version })}</span>}
          {plan && (
            <>
              <span className="chip">{tx(`plan.size.${plan.size}`)}</span>
              {plan.types.map((k) => (
                <span key={k} className="chip">
                  {tx(`plan.type.${k}`)}
                </span>
              ))}
              <span className="chip">{tx(`plan.criticality.${plan.criticality}`)}</span>
              {plan.template && !plan.types.includes(plan.template) && (
                <span className="chip">{fmt("plan.template", { name: tx(`plan.template.${plan.template}`) })}</span>
              )}
            </>
          )}
        </div>
      </header>
      {state === "vetoed" && <Stopped project={project} />}
      {plan && state === "kickoff" && plan.decision_id && <Kickoff project={project} plan={plan} decision={plan.decision_id} />}
      {plan && <PlanBody project={project} plan={plan} />}
    </article>
  );
}

/**
 * A request Vigía stopped, by a veto it breaks or because it could not be judged (the plan does not say which; the
 * chat notice does): what that means and the way on, to the vetoes.
 */
function Stopped({ project }: { project: number }) {
  return (
    <section className="tile plan-stopped" aria-label={t("plan.stopped.title")}>
      <div className="verdict">
        <Icon name="pause" size={18} />
        <div>
          <strong>{t("plan.stopped.title")}</strong>
          <p>{t("plan.stopped.why")}</p>
        </div>
      </div>
      <Link className="link-pill" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "settings" }} hash="vetoes">
        {t("plan.stopped.toVetoes")} <Icon name="arrow" size={15} />
      </Link>
    </section>
  );
}

/** The go-ahead: the recommendation first, then the two answers, and a comment that asks for another plan. */
function Kickoff({ project, plan, decision }: { project: number; plan: PlanView; decision: number }) {
  const client = useQueryClient();
  const decisions = useQuery({ queryKey: ["decisions", project], queryFn: () => api.decisions(project) });
  const d = decisions.data?.find((x) => x.id === decision);
  const { go, drop } = kickoffOptions(d);
  const [comment, setComment] = useState("");
  const refresh = () => {
    for (const key of ["decisions", "tasks", "plan", "requests"]) client.invalidateQueries({ queryKey: [key, project] });
    client.invalidateQueries({ queryKey: ["projects"] });
  };
  const choose = useMutation({ mutationFn: (o: number) => api.choose(decision, o), onSettled: refresh });
  const again = useMutation({
    mutationFn: async (text: string) => {
      await api.comment(decision, text);
      return api.feedback(decision);
    },
    onSettled: refresh,
  });
  const busy = choose.isPending || again.isPending;
  return (
    <section className="tile kickoff" aria-label={t("plan.kickoff.title")}>
      <div className="verdict">
        <Icon name="star" size={18} />
        <div>
          <strong>{t("plan.kickoff.title")}</strong>
          <p>{d?.recommendation || t("plan.kickoff.why")}</p>
        </div>
      </div>
      <Estimate plan={plan} />
      <div className="actions kickoff-actions">
        {go && (
          <button className="primary" disabled={busy} onClick={() => choose.mutate(go.id)}>
            <Icon name="play" size={16} /> {t("plan.kickoff.go")}
          </button>
        )}
        {drop && (
          <button disabled={busy} onClick={() => choose.mutate(drop.id)}>
            <Icon name="x" size={16} /> {t("plan.kickoff.drop")}
          </button>
        )}
      </div>
      <label htmlFor={`kickoff-${decision}`}>{t("plan.kickoff.comment")}</label>
      <textarea
        id={`kickoff-${decision}`}
        value={comment}
        onChange={(e) => setComment(e.target.value)}
        placeholder={t("plan.kickoff.placeholder")}
        rows={3}
      />
      <div className="actions">
        {d?.feedback_sent_at && <span className="hint">{t("plan.kickoff.sent")}</span>}
        <button disabled={busy || !comment.trim()} onClick={() => again.mutate(comment.trim())}>
          <Icon name="send" size={16} /> {t("plan.kickoff.again")}
        </button>
      </div>
    </section>
  );
}

/** What the plan is expected to cost, as a share of the week next to what is left under the cap. */
function Estimate({ plan }: { plan: PlanView }) {
  const e = plan.estimate;
  const share = e.week_pct ?? 0;
  const left = e.left_pct ?? 100;
  const fill = Math.min(100, left > 0 ? (share / left) * 100 : 100);
  return (
    <div className={`plan-estimate ${e.fits ? "" : "over"}`}>
      <div className="plan-estimate-head">
        <strong>{t("plan.estimate")}</strong>
        <span title={t("money.estimated.hint")}>{est(e.usd)}</span>
        {e.week_pct !== null ? (
          <span className={`chip ${e.fits ? "ok" : "bad"}`}>{fmt("plan.estimate.week", { pct: pct(e.week_pct) })}</span>
        ) : (
          <span className="chip">{t("plan.estimate.noBudget")}</span>
        )}
      </div>
      {e.week_pct !== null && (
        <>
          <span className="bar wide" role="img" aria-label={fmt("plan.estimate.left", { pct: pct(left) })}>
            <span className={e.fits ? "" : "bad"} style={{ width: `${fill}%` }} />
          </span>
          <p className="muted small-text">
            {e.fits ? t("plan.estimate.fits") : t("plan.estimate.over")}. {fmt("plan.estimate.left", { pct: pct(left) })}
          </p>
        </>
      )}
      <p className="faint small-text">
        {tx(`plan.basis.${e.basis}`)}
        {e.spent_usd > 0 && ` ${fmt("plan.estimate.spent", { usd: est(e.spent_usd) })}`}
      </p>
    </div>
  );
}

function PlanBody({ project, plan }: { project: number; plan: PlanView }) {
  const convened = plan.team.filter((m) => m.state === "convened" || m.state === "dismissed");
  const rest = plan.team.filter((m) => m.state === "left_out" || m.state === "unavailable");
  return (
    <>
      {plan.state !== "kickoff" && <Estimate plan={plan} />}
      <section className="tile plan-section">
        <h3>{t("plan.team")}</h3>
        <p>{tx(`plan.coordination.${plan.coordination}`)}</p>
        <ol className="plan-team">
          {convened.map((m) => (
            <Member key={m.department} m={m} />
          ))}
        </ol>
        {rest.length > 0 && (
          <details className="more">
            <summary>
              <Icon name="right" /> {t("plan.leftOut")} ({rest.length})
            </summary>
            <ul className="plan-left">
              {rest.map((m) => (
                <li key={m.department}>
                  <strong>{memberName(m)}</strong>
                  <span className="muted">{m.state === "unavailable" ? t("plan.member.unavailable") : m.owner_why}</span>
                </li>
              ))}
            </ul>
          </details>
        )}
        {plan.uncovered.length > 0 && (
          <p className="chip warn">
            <Icon name="alert" /> {fmt("plan.uncovered", { codes: plan.uncovered.join(", ") })}
          </p>
        )}
      </section>
      {plan.tasks.length > 0 && (
        <section className="tile plan-section">
          <h3>
            {t("plan.tasks")} <span className="count">{plan.tasks.length}</span>
          </h3>
          <ol className="threads plan-tasks">
            {plan.tasks.map((x) => (
              <li key={x.position}>
                {x.task_id ? (
                  <Link className="thread" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "board" }} search={{ task: x.task_id }}>
                    <span className="plan-dept hued" style={{ ["--hue" as string]: deptHue(x.department) }} />
                    <span className="title">{x.title}</span>
                    <span className="thread-outcome">{x.task_state ? tx(`state.${x.task_state}`) : ""}</span>
                    <Icon name="right" size={16} />
                  </Link>
                ) : (
                  <span className="thread">
                    <span className="plan-dept hued" style={{ ["--hue" as string]: deptHue(x.department) }} />
                    <span className="title">{x.title}</span>
                    <span className="thread-outcome faint">{t("plan.task.notFiled")}</span>
                  </span>
                )}
              </li>
            ))}
          </ol>
        </section>
      )}
      {plan.decisions.length > 0 && (
        <section className="tile plan-section">
          <h3>{t("plan.decisions")}</h3>
          <ul className="threads">
            {plan.decisions.map((d) => (
              <Choice key={d.id} project={project} d={d} />
            ))}
          </ul>
        </section>
      )}
      <section className="tile plan-section" aria-label={t("plan.record")}>
        <h3>{t("plan.record")}</h3>
        {plan.unsettled.length > 0 && (
          <details className="more">
            <summary>
              <Icon name="right" /> {t("plan.unsettled")} ({plan.unsettled.length})
            </summary>
            <ul className="plan-left">
              {plan.unsettled.map((u) => (
                <li key={u}>{u}</li>
              ))}
            </ul>
          </details>
        )}
        {plan.council_rounds > 0 && <Council plan={plan} />}
        {plan.consults.length > 0 && (
          <details className="more">
            <summary>
              <Icon name="right" /> {t("plan.consults")} ({plan.consults.length})
            </summary>
            <ul className="plan-left">
              {plan.consults.map((c, i) => (
                <li key={i}>
                  <strong>
                    {tx(`dept.${c.department}`)}, {c.specialty}
                  </strong>
                  <span lang="en">
                    {c.question} {c.answer}
                  </span>
                </li>
              ))}
            </ul>
          </details>
        )}
        {plan.owner_note && (
          <details className="more">
            <summary>
              <Icon name="right" /> {t("plan.ownerNote")}
            </summary>
            <p className="pre">
              {plan.owner_note}
            </p>
          </details>
        )}
        <details className="more">
          <summary>
            <Icon name="right" /> {t("plan.forTeam")}
          </summary>
          <p className="pre" lang="en">
            {plan.summary}
          </p>
        </details>
      </section>
    </>
  );
}

/** A convened head: why, and behind the fold what it was told. The whole row opens it. */
function Member({ m }: { m: PlanMember }) {
  const [open, setOpen] = useState(false);
  const done = m.state === "dismissed";
  return (
    <li className="plan-member hued" style={{ ["--hue" as string]: deptHue(m.department) }}>
      <button type="button" className="plan-member-row" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Face head={m.head} portrait={m.portrait} hue={deptHue(m.department)} size={32} />
        <span className="plan-member-name">
          <strong>{memberName(m)}</strong>
          <span className="muted">{m.owner_why}</span>
        </span>
        {done && (
          <span className="chip ok">
            <Icon name="check" /> {t("plan.member.dismissed")}
          </span>
        )}
        {m.from_template && <span className="faint small-text">{t("plan.member.template")}</span>}
        <Icon name={open ? "down" : "right"} size={15} />
      </button>
      {open && (
        <dl className="plan-member-body">
          {m.assignment && (
            <>
              <dt>{t("plan.member.assignment")}</dt>
              <dd lang="en">{m.assignment}</dd>
            </>
          )}
          {m.context && (
            <>
              <dt>{t("plan.member.context")}</dt>
              <dd lang="en">{m.context}</dd>
            </>
          )}
          {m.points.length > 0 && (
            <>
              <dt>{t("plan.member.points")}</dt>
              <dd>{m.points.join(", ")}</dd>
            </>
          )}
        </dl>
      )}
    </li>
  );
}

/** A choice Rumbo took for the owner: what was chosen, how it was reached, and a way to it to change it. */
function Choice({ project, d }: { project: number; d: BehalfChoice }) {
  const pending = d.state !== "decided";
  return (
    <li>
      <Link className={`thread ${pending ? "pending" : "taken"}`} to="/p/$projectId/decisions/$decisionId" params={{ projectId: String(project), decisionId: String(d.id) }}>
        <Avatar role="direction" size={22} />
        <span className="title">{d.title}</span>
        <span className="thread-outcome">
          {pending ? t("plan.decision.pending") : d.chosen_label}
          {d.revoked && <span className="chip info">{t("plan.decision.revoked")}</span>}
        </span>
        <span className="faint small-text">{tx(`plan.decision.basis.${d.basis}`)}</span>
        <Icon name="right" size={16} />
      </Link>
    </li>
  );
}

/** The council: each round's objections with their evidence and Rumbo's ruling, behind one fold. */
function Council({ plan }: { plan: PlanView }) {
  const rounds = new Map<number, CouncilEntry[]>();
  for (const c of plan.council) rounds.set(c.round, [...(rounds.get(c.round) ?? []), c]);
  return (
    <details className="more">
      <summary>
        <Icon name="right" /> {fmt("plan.council", { n: plan.council_rounds })}
      </summary>
      {[...rounds].map(([n, list]) => (
        <div key={n} className="plan-round">
          <h4>{fmt("plan.council.round", { n })}</h4>
          <ul className="plan-left">
            {list.map((c, i) => (
              <li key={i}>
                {c.agreed ? (
                  <span>{fmt("plan.council.agreed", { who: tx(`dept.${c.department}`) })}</span>
                ) : (
                  <>
                    <strong>{fmt("plan.council.objects", { who: tx(`dept.${c.department}`), about: c.objection })}</strong>
                    <span className="muted" lang="en">
                      {t("plan.council.evidence")}: {c.evidence}
                    </span>
                    {c.change && (
                      <span className="muted" lang="en">
                        {t("plan.council.change")}: {c.change}
                      </span>
                    )}
                    {c.ruling && (
                      <span className={`chip ${c.ruling === "rejected" ? "" : "ok"}`}>
                        {tx(`plan.ruling.${c.ruling}`)}
                      </span>
                    )}
                  </>
                )}
              </li>
            ))}
          </ul>
        </div>
      ))}
    </details>
  );
}

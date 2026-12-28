import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api, type ImprovementChange, type Measure, type Measures } from "./api";
import { Avatar } from "./Avatar";
import { ago, est, fmt, num, t, tx } from "./i18n";
import { Icon } from "./icons";
import { deptName, useDepartments } from "./people";

const MEASURES: Measure[] = ["cost", "orders", "passes", "returned", "hours", "faults"];
/** How many finished features a change has to prove itself in. */
const TRIAL = 3;

function shown(m: Measure, v: number): string {
  if (m === "cost") return est(v);
  if (m === "returned") return `${Math.round(v)} %`;
  return m === "hours" ? `${num(v)} h` : num(v);
}

/** How the team works lately in six numbers, and what it is trying so that they get better. */
export function Improve({ id }: { id: number }) {
  const client = useQueryClient();
  const q = useQuery({ queryKey: ["improvement", id], queryFn: () => api.improvement(id) });
  const departments = useDepartments(id).data?.departments ?? [];
  const [asked, setAsked] = useState(false);
  const refresh = () => client.invalidateQueries({ queryKey: ["improvement", id] });
  const look = useMutation({ mutationFn: () => api.improveNow(id), onSuccess: () => setAsked(true) });
  const undo = useMutation({ mutationFn: (change: number) => api.undoImprovement(change), onSettled: refresh });
  const v = q.data;
  if (!v) return null;
  const who = (c: ImprovementChange) => {
    const d = departments.find((x) => x.key === c.department);
    return d ? deptName(d) : t("improve.everyone");
  };
  return (
    <section className="card improve" aria-labelledby={`improve-${id}`}>
      <header className="improve-head">
        <Avatar role="coach" size={40} />
        <div>
          <h3 id={`improve-${id}`}>{t("improve.title")}</h3>
          <p>{v.found || t("improve.none")}</p>
        </div>
        <button disabled={look.isPending || asked || v.now.features === 0} onClick={() => look.mutate()}>
          <Icon name="retry" size={15} /> {asked ? t("improve.looking") : t("improve.now")}
        </button>
      </header>
      {v.now.features > 0 && (
        <ul className="improve-numbers">
          {MEASURES.map((m) => (
            <Number_ key={m} m={m} now={v.now} before={v.before} />
          ))}
        </ul>
      )}
      <p className="improve-when">
        {v.last ? fmt("improve.last", { when: ago(v.last) }) : t("improve.first")}{" "}
        {v.next_in < 1 ? t("improve.nextNow") : fmt(v.next_in === 1 ? "improve.nextOne" : "improve.next", { n: v.next_in })}
      </p>
      {v.changes.length > 0 && (
        <ul className="improve-changes">
          {v.changes.map((c) => (
            <li key={c.id} className={c.state}>
              <span className={`tag ${c.state === "kept" ? "done" : c.state === "trying" ? "running" : "paused"}`}>
                {c.state === "trying" ? fmt("improve.trying", { n: c.seen, of: TRIAL }) : tx(`improve.${c.state}`)}
              </span>
              <div>
                <strong>{c.title}</strong>
                <small>{c.why}</small>
              </div>
              <span className="improve-proof" title={t("improve.proof")}>
                <b>{tx(`improve.m.${c.measure}`)}</b>
                <span>
                  {shown(c.measure, c.baseline)}
                  {c.result !== null && <> → {shown(c.measure, c.result)}</>}
                </span>
              </span>
              <span className="improve-who">{who(c)}</span>
              {c.state !== "undone" && (
                <button className="small" disabled={undo.isPending} onClick={() => undo.mutate(c.id)}>
                  {t("improve.undo")}
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/** One measure, with whether it got better than in the features before: lower always is. */
function Number_({ m, now, before }: { m: Measure; now: Measures; before: Measures }) {
  const gap = before.features > 0 && before[m] > 0 ? Math.round((100 * (now[m] - before[m])) / before[m]) : 0;
  const trend = gap < 0 ? "ok" : gap > 0 ? "bad" : "";
  return (
    <li title={tx(`improve.m.${m}.hint`)}>
      <span>{tx(`improve.m.${m}`)}</span>
      <b>{shown(m, now[m])}</b>
      {gap !== 0 && <em className={trend}>{fmt(gap < 0 ? "improve.less" : "improve.more", { n: Math.abs(gap) })}</em>}
    </li>
  );
}

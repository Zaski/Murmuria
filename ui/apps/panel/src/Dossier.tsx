// The dossier of a piece or a request: every agent call that worked for it, oldest first. The row says who was called,
// with which model and how much it was given and read; the rest of each call sits behind the row's own disclosure.

import { useQuery } from "@tanstack/react-query";
import { type KeyboardEvent, useState } from "react";
import { api, type Department, type DossierRow } from "./api";
import { est, fmt, num, t, tx, usd, whenShort } from "./i18n";
import { Icon } from "./icons";
import { deptName, roleName, specialtyName, useDepartments } from "./people";
import { modelName } from "./registry";

/** What a dossier is of: a piece (and its orders) or a request. */
export type DossierOf = { task: number } | { request: number };

export function Dossier({ project, of }: { project: number; of: DossierOf }) {
  const scope = "task" in of ? (["task", of.task] as const) : (["request", of.request] as const);
  const q = useQuery({
    queryKey: ["dossier", project, ...scope],
    queryFn: () => ("task" in of ? api.taskDossier(project, of.task) : api.requestDossier(project, of.request)),
  });
  const departments = useDepartments(project).data?.departments;
  // Which calls are opened, by the call's identity: a refresh never closes them.
  const [open, setOpen] = useState<Set<number>>(new Set());
  if (q.isError) return <p className="receipt-note">{t("dossier.failed")}</p>;
  if (!q.data) return <p className="receipt-note">{t("dossier.loading")}</p>;
  if (q.data.length === 0) return <p className="receipt-note">{t("dossier.empty")}</p>;
  const flip = (id: number) =>
    setOpen((now) => {
      const next = new Set(now);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  return (
    <div className="table-wrap dossier">
      <table className="dossier-table">
        <thead>
          <tr>
            <th>{t("dossier.col.when")}</th>
            <th>{t("dossier.col.who")}</th>
            <th>{t("dossier.col.order")}</th>
            <th>{t("dossier.col.model")}</th>
            <th className="num">{t("dossier.col.brief")}</th>
            <th className="num">{t("dossier.col.read")}</th>
            <th className="num">{t("dossier.col.cost")}</th>
          </tr>
        </thead>
        <tbody>
          {q.data.map((r) => (
            <Call key={r.run_id} r={r} departments={departments} open={open.has(r.run_id)} onFlip={() => flip(r.run_id)} />
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Call({ r, departments, open, onFlip }: { r: DossierRow; departments?: Department[]; open: boolean; onFlip: () => void }) {
  const dept = departments?.find((d) => d.key === r.department);
  const deptText = r.department ? (dept ? deptName(dept) : r.department) : "";
  const spec = dept?.specialties.find((s) => s.key === r.specialty);
  const specText = r.specialty_name || (spec && dept ? specialtyName(dept, spec) : r.specialty);
  const key = (e: KeyboardEvent) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      onFlip();
    }
  };
  const w = r.context_warning;
  const warned: [string, string][] = w
    ? [
        [t("dossier.d.contextWarn"), fmt("dossier.contextWarn.over", { n: num(w.chars), limit: num(w.threshold) })],
        [t("dossier.d.contextBlock"), fmt("dossier.contextWarn.block", { name: w.name || w.block, n: num(w.block_chars) })],
      ]
    : [];
  const facts: [string, string][] = [
    [t("dossier.d.task"), r.task_title],
    [t("dossier.d.department"), r.department ? (r.head ? `${r.head} (${deptText})` : deptText) : ""],
    [t("dossier.d.specialty"), specText],
    [t("dossier.d.provider"), r.provider],
    [t("dossier.d.songs"), r.songs.length ? r.songs.join(", ") : t("dossier.d.none")],
    [t("dossier.d.passed"), fmt("dossier.chars", { n: num(r.passed_chars) })],
    ...warned,
    [t("dossier.d.out"), num(r.tokens_out)],
    [t("dossier.d.duration"), fmt("dossier.seconds", { n: num(r.duration_ms / 1000) })],
    [t("dossier.d.paid"), usd(r.paid_usd)],
    [t("dossier.d.result"), r.ok ? "" : r.outcome || t("dossier.callFailed")],
    [t("dossier.d.escalated"), r.escalated_from],
    [t("dossier.d.rerouted"), r.rerouted_from],
  ];
  return (
    <>
      <tr
        className={`dossier-row ${open ? "open" : ""} ${r.ok ? "" : "failed"}`}
        tabIndex={0}
        aria-expanded={open}
        onClick={onFlip}
        onKeyDown={key}
      >
        <td>
          <span className="dossier-fold">
            <Icon name={open ? "down" : "right"} size={14} /> {whenShort(r.started_at)}
          </span>
        </td>
        <td>
          {roleName(r.role)}
          {r.member != null && <small> {fmt("dossier.seat", { n: r.member })}</small>}
          {!r.ok && <span className="chip warn"> {t("dossier.callFailed")}</span>}
          {w && <span className="chip warn"> {t("dossier.contextWarn")}</span>}
        </td>
        <td>{r.order_code || r.task_title}</td>
        <td>
          {modelName(r.model)}
          {r.effort && <small> {tx(`effort.word.${r.effort}`)}</small>}
        </td>
        <td className="num">
          {num(r.brief_chars)}
          {r.passed_chars > 0 && <small> {fmt("dossier.fromHead", { n: num(r.passed_chars) })}</small>}
        </td>
        <td className="num">{num(r.tokens_read)}</td>
        <td className="num">{est(r.cost_usd)}</td>
      </tr>
      {open && (
        <tr className="dossier-more">
          <td colSpan={7}>
            <dl>
              {facts
                .filter(([, v]) => v !== "")
                .map(([k, v]) => (
                  <div key={k}>
                    <dt>{k}</dt>
                    <dd>{v}</dd>
                  </div>
                ))}
            </dl>
          </td>
        </tr>
      )}
    </>
  );
}

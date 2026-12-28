import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { Dossier } from "./Dossier";
import { planLine } from "./Plan";
import { api, type RequestPoint, type RequestSummary, type RequestView } from "./api";
import { t } from "./i18n";
import { Icon } from "./icons";
import { kindLabel, receiptCount, receiptTone, requestName, requestOf } from "./receiptText";

/** The receipt under the reply of Trina's that carried a request, when it carried one. */
export function ReplyReceipt({ project, message }: { project: number; message: number }) {
  const q = useQuery({ queryKey: ["requests", project], queryFn: () => api.requests(project) });
  const r = requestOf(q.data, message);
  return r ? <Receipt project={project} summary={r} /> : null;
}

/**
 * What Trina took down from the owner's words: the request's code, its title and how many of its points the core
 * found in those words. Opened, each point shows the exact words it came from; the whole message, the English brief
 * and the glossary entries used sit behind their own folds.
 */
export function Receipt({ project, summary }: { project: number; summary: RequestSummary }) {
  const [open, setOpen] = useState(false);
  const tone = receiptTone(summary);
  return (
    <div className={`tile receipt ${open ? "open" : ""}`}>
      <button type="button" className="receipt-row" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="docs" size={16} />
        <span className="receipt-name">{requestName(summary)}</span>
        <span className="receipt-title">{summary.owner_title}</span>
        <span className={`chip ${tone}`}>
          <Icon name={tone === "ok" ? "check" : "alert"} /> {receiptCount(summary)}
        </span>
        <Icon name={open ? "down" : "right"} size={15} className="receipt-fold" />
      </button>
      <PlanLine project={project} summary={summary} />
      {open && <ReceiptDetail project={project} number={summary.number} />}
    </div>
  );
}

/** What Project direction made of the request: one quiet line and the button to its plan. */
export function PlanLine({ project, summary }: { project: number; summary: RequestSummary }) {
  if (summary.state === "received") return <p className="receipt-wait">{t("receipt.waiting")}</p>;
  const kickoff = summary.state === "kickoff";
  return (
    <p className={`receipt-wait plan-line ${kickoff ? "ask" : ""}`}>
      <span>{planLine(summary.state, summary.direction)}</span>
      <Link
        className={kickoff ? "button small" : "link-pill"}
        to="/p/$projectId/requests/$number"
        params={{ projectId: String(project), number: String(summary.number) }}
      >
        {kickoff ? t("notice.decideKickoff") : t("plan.see")} <Icon name="arrow" size={15} />
      </Link>
    </p>
  );
}

function ReceiptDetail({ project, number }: { project: number; number: number }) {
  const q = useQuery({ queryKey: ["request", project, number], queryFn: () => api.request(project, number) });
  if (q.isError) return <p className="receipt-note">{t("receipt.failed")}</p>;
  if (!q.data) return <p className="receipt-note">{t("receipt.loading")}</p>;
  const r = q.data;
  return (
    <div className="receipt-body">
      <ol className="receipt-points">
        {r.items.map((p) => (
          <Point key={p.code} p={p} />
        ))}
      </ol>
      {r.open_items.length > 0 && (
        <div className="receipt-open">
          <h4>{t("receipt.open")}</h4>
          <ul>
            {r.open_items.map((o, i) => (
              <li key={i}>{o.owner_text}</li>
            ))}
          </ul>
        </div>
      )}
      <Whole r={r} />
      <details className="more">
        <summary>
          <Icon name="right" /> {t("receipt.brief")}
        </summary>
        <pre className="receipt-brief" lang="en">
          {r.brief}
        </pre>
      </details>
      <DossierFold project={project} number={number} />
      {r.terms.length > 0 && (
        <details className="more">
          <summary>
            <Icon name="right" /> {t("receipt.terms")}
          </summary>
          <dl className="receipt-terms">
            {r.terms.map((term) => (
              <div key={term.term}>
                <dt>{term.term}</dt>
                <dd>{term.meaning}</dd>
              </div>
            ))}
          </dl>
        </details>
      )}
    </div>
  );
}

/** Every agent call of the request, behind its own fold: it is only asked for once the fold is opened. */
function DossierFold({ project, number }: { project: number; number: number }) {
  const [seen, setSeen] = useState(false);
  return (
    <details className="more" onToggle={(e) => e.currentTarget.open && setSeen(true)}>
      <summary>
        <Icon name="right" /> {t("dossier.title")}
      </summary>
      {seen && <Dossier project={project} of={{ request: number }} />}
    </details>
  );
}

function Point({ p }: { p: RequestPoint }) {
  const [open, setOpen] = useState(false);
  const label = kindLabel(p.kind);
  return (
    <li className={`receipt-point ${p.linked ? "" : "unlinked"}`}>
      <button type="button" className="point-row" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="point-code">{p.code}</span>
        <span className="point-text">{p.owner_text}</span>
        {label && <span className="point-kind">{label}</span>}
        {!p.linked && (
          <span className="chip warn">
            <Icon name="alert" /> {t("receipt.unlinked")}
          </span>
        )}
      </button>
      {open && (
        <div className="point-sources">
          {p.sources.map((s, i) =>
            s.found ? (
              <blockquote key={i} className="source">
                {s.before}
                <mark>{s.text}</mark>
                {s.after}
              </blockquote>
            ) : (
              <p key={i} className="source missing">
                {t("receipt.notFound")} <q>{s.quote}</q>
              </p>
            ),
          )}
        </div>
      )}
    </li>
  );
}

/** The owner's whole message, with the words some point came from marked. */
function Whole({ r }: { r: RequestView }) {
  return (
    <details className="more">
      <summary>
        <Icon name="right" /> {t("receipt.whole")}
      </summary>
      <p className="receipt-whole pre">
        {r.segments.map((s, i) => (s.points.length ? <mark key={i}>{s.text}</mark> : <span key={i}>{s.text}</span>))}
      </p>
    </details>
  );
}

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { useEffect, useRef, useState } from "react";
import { api, type Decision, type DecisionKind } from "./api";
import { Avatar } from "./Avatar";
import { BlocksTasks } from "./blocked";
import { ago, fmt, t, tx } from "./i18n";
import { ROLES, type Role, roleName } from "./people";

const KINDS: DecisionKind[] = ["product", "design", "technical", "process", "cost"];
const KIND_MARK: Record<DecisionKind, string> = { product: "◆", design: "✎", technical: "⚙", process: "↻", cost: "$" };

/** Each decision with its rounds, newest first. */
function threads(all: Decision[]): Decision[][] {
  const next = new Map<number, Decision>();
  for (const d of all) if (d.previous_id !== null) next.set(d.previous_id, d);
  const ids = new Set(all.map((d) => d.id));
  return all
    .filter((d) => d.previous_id === null || !ids.has(d.previous_id))
    .map((root) => {
      const chain = [root];
      let cur = root;
      while (next.has(cur.id)) {
        cur = next.get(cur.id)!;
        chain.push(cur);
      }
      return chain.reverse();
    });
}

type ThreadStatus = "pending" | "sent" | "decided";
const status = (d: Decision): ThreadStatus => (d.state === "decided" ? "decided" : d.feedback_sent_at ? "sent" : "pending");
const asker = (d: Decision): Role => (d.asked_by in ROLES ? (d.asked_by as Role) : "lead");

function Who({ d }: { d: Decision }) {
  return (
    <span className="asker">
      <Avatar role={asker(d)} size={22} />
      {fmt("decisions.asks", { who: roleName(asker(d)) })}
    </span>
  );
}

export function Decisions({ id }: { id: number }) {
  const q = useQuery({ queryKey: ["decisions", id], queryFn: () => api.decisions(id) });
  const [kind, setKind] = useState<DecisionKind | "all">("all");
  const [who, setWho] = useState<string>("all");
  const [history, setHistory] = useState(false);
  const all = q.data ?? [];
  if (q.isSuccess && all.length === 0) return <p className="empty-line">{t("decisions.empty")}</p>;
  const chains = threads(all).filter((c) => (kind === "all" || c[0].kind === kind) && (who === "all" || c[0].asked_by === who));
  // Blocking ones first, then the oldest: what has waited longest is answered first.
  const weight = (d: Decision) => (d.weight === "blocking" ? 0 : 1);
  const pending = chains
    .filter((c) => status(c[0]) === "pending")
    .sort((a, b) => weight(a[0]) - weight(b[0]) || a[0].created_at - b[0].created_at);
  const sent = chains.filter((c) => status(c[0]) === "sent");
  const decided = chains.filter((c) => status(c[0]) === "decided").sort((a, b) => b[0].updated_at - a[0].updated_at);
  const askers = [...new Set(all.map((d) => d.asked_by))];
  return (
    <div className="decisions">
      <div className="filters" role="group">
        {(["all", ...KINDS] as const).map((k) => (
          <button key={k} className={`pill ${kind === k ? "on" : ""}`} onClick={() => setKind(k)}>
            {k === "all" ? t("decisions.allKinds") : `${KIND_MARK[k]} ${tx(`decisions.kind.${k}`)}`}
          </button>
        ))}
        <span className="grow" />
        {askers.length > 1 && (
          <select value={who} onChange={(e) => setWho(e.target.value)} aria-label={t("decisions.anyone")}>
            <option value="all">{t("decisions.anyone")}</option>
            {askers.map((a) => (
              <option key={a} value={a}>
                {roleName(a)}
              </option>
            ))}
          </select>
        )}
      </div>

      <section className="decision-section">
        <h3>
          {t("decisions.yourTurn")} <span className="count">{pending.length}</span>
        </h3>
        {pending.length === 0 && <p className="hint">{t("decisions.nothingPending")}</p>}
        <div className="decision-cards">
          {pending.map((c) => (
            <PendingCard key={c[0].id} project={id} chain={c} />
          ))}
        </div>
      </section>

      {sent.length > 0 && (
        <section className="decision-section">
          <h3>
            {t("decisions.waitingRound")} <span className="count">{sent.length}</span>
          </h3>
          <ul className="threads">
            {sent.map((c) => (
              <Row key={c[0].id} project={id} chain={c} />
            ))}
          </ul>
        </section>
      )}

      {decided.length > 0 && (
        <section className="decision-section history">
          <button className="group-head" aria-expanded={history} onClick={() => setHistory(!history)}>
            <span>{t("decisions.history")}</span>
            <span className="count">{decided.length}</span>
            <span className="caret" aria-hidden="true">
              {history ? "▾" : "▸"}
            </span>
          </button>
          {history && (
            <ul className="threads">
              {decided.map((c) => (
                <Row key={c[0].id} project={id} chain={c} />
              ))}
            </ul>
          )}
        </section>
      )}
    </div>
  );
}

/** A decision waiting for the owner: who asks, what kind, the tasks it blocks and its options at a glance. The
 * whole card opens it; the links to the tasks it blocks sit above that. */
function PendingCard({ project, chain }: { project: number; chain: Decision[] }) {
  const d = chain[0];
  return (
    <div className={`card decision-card ${d.weight === "blocking" ? "blocking" : ""}`}>
      <div className="decision-card-head">
        <Who d={d} />
        <span className="chip kind">
          {KIND_MARK[d.kind] ?? "◆"} {tx(`decisions.kind.${d.kind}`)}
        </span>
        {d.weight === "blocking" && <span className="chip bad">{t("decisions.blocking")}</span>}
      </div>
      <Link
        to="/p/$projectId/decisions/$decisionId"
        params={{ projectId: String(project), decisionId: String(d.id) }}
        className="decision-title card-link"
      >
        {d.title}
      </Link>
      <BlocksTasks project={project} blocks={d.blocks ?? []} />
      {d.context && <p className="muted clamp">{d.context}</p>}
      <div className="decision-card-foot">
        <span className="option-chips">
          {d.options.map((o) => (
            <span key={o.id} className={`chip ${o.starred ? "starred" : ""}`}>
              {o.starred ? "★ " : ""}
              {o.label}
            </span>
          ))}
        </span>
        <span className="muted small">
          {d.group_title ? `${d.group_title} · ` : ""}
          {chain.length > 1 ? `${fmt("decisions.round", { n: d.round })} · ` : ""}
          {ago(d.created_at)}
        </span>
      </div>
    </div>
  );
}

function Row({ project, chain }: { project: number; chain: Decision[] }) {
  const d = chain[0];
  const st = status(d);
  const chosen = d.options.find((o) => o.id === d.chosen);
  return (
    <li>
      <Link
        to="/p/$projectId/decisions/$decisionId"
        params={{ projectId: String(project), decisionId: String(d.id) }}
        className={`thread ${st}`}
      >
        <Avatar role={asker(d)} size={20} />
        <span className="title">{d.title}</span>
        <span className="chip kind">{KIND_MARK[d.kind] ?? "◆"}</span>
        {st === "decided" ? (
          <span className="chip ok">{fmt("decisions.chosenWas", { label: chosen?.label ?? "—" })}</span>
        ) : (
          <span className="chip busy">{t("decisions.waitingFeedback")}</span>
        )}
        <time className="muted small">{ago(d.updated_at)}</time>
      </Link>
    </li>
  );
}

/** Save a text field a moment after the last keystroke, and on blur. */
function useAutosave(initial: string, save: (v: string) => void) {
  const [value, setValue] = useState(initial);
  const last = useRef(initial);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => {
    // Someone else changed it (another window): take it unless the user is typing.
    if (timer.current === undefined && initial !== last.current) {
      last.current = initial;
      setValue(initial);
    }
  }, [initial]);
  const flush = (v: string) => {
    window.clearTimeout(timer.current);
    timer.current = undefined;
    if (v !== last.current) {
      last.current = v;
      save(v);
    }
  };
  const change = (v: string) => {
    setValue(v);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => flush(v), 700);
  };
  return { value, change, flush: () => flush(value) };
}

export function DecisionPage({ project, id }: { project: number; id: number }) {
  const q = useQuery({ queryKey: ["decisions", project], queryFn: () => api.decisions(project) });
  const client = useQueryClient();
  const navigate = useNavigate();
  const [shownId, setShownId] = useState<number | null>(null);
  const chain = threads(q.data ?? []).find((c) => c.some((d) => d.id === id));
  const refresh = () => {
    client.invalidateQueries({ queryKey: ["decisions", project] });
    client.invalidateQueries({ queryKey: ["projects"] });
  };
  const choose = useMutation({
    mutationFn: (o: number) => api.choose(chain![0].id, o),
    onSettled: () => {
      refresh();
      client.invalidateQueries({ queryKey: ["tasks", project] });
    },
  });
  const feedback = useMutation({ mutationFn: () => api.feedback(chain![0].id), onSettled: refresh });
  const comment = useMutation({ mutationFn: (c: string) => api.comment(chain![0].id, c), onSettled: refresh });
  const latest = chain?.[0];
  const commentBox = useAutosave(latest?.comment ?? "", (v) => comment.mutate(v));
  if (!chain || !latest) return q.isPending ? null : <p className="empty-line">{t("decisions.empty")}</p>;
  const shown = chain.find((d) => d.id === shownId) ?? latest;
  const current = shown.id === latest.id;
  const decided = shown.state === "decided";
  const editable = current && !decided;
  const options = decided
    ? [...shown.options].sort((a, b) => Number(b.id === shown.chosen) - Number(a.id === shown.chosen))
    : shown.options;
  const anything = shown.options.some((o) => o.starred || o.note.trim()) || commentBox.value.trim() !== "";
  return (
    <article className="decision-page">
      <nav className="crumbs">
        <button className="link" onClick={() => navigate({ to: "/p/$projectId/$tab", params: { projectId: String(project), tab: "decisions" } })}>
          ← {t("decisions.back")}
        </button>
        {latest.group_title && <span className="muted"> · {latest.group_title}</span>}
      </nav>
      <div className="decision-card-head">
        <Who d={latest} />
        <span className="chip kind">
          {KIND_MARK[latest.kind] ?? "◆"} {tx(`decisions.kind.${latest.kind}`)}
        </span>
      </div>
      <header className="decision-head">
        <h2>{latest.title}</h2>
        <span className={`chip ${status(latest) === "decided" ? "ok" : ""}`}>
          {status(latest) === "decided"
            ? t("decisions.decided")
            : status(latest) === "sent"
              ? t("decisions.waitingFeedback")
              : t("decisions.pending")}
        </span>
      </header>
      <BlocksTasks project={project} blocks={latest.blocks ?? []} />
      {chain.length > 1 && (
        <div className="rounds" role="tablist">
          {chain.map((d) => (
            <button
              key={d.id}
              role="tab"
              aria-selected={d.id === shown.id}
              className={`pill ${d.id === shown.id ? "on" : ""}`}
              onClick={() => setShownId(d.id)}
            >
              {fmt("decisions.round", { n: d.round })}
              {d.id === latest.id && ` · ${t("decisions.current")}`}
            </button>
          ))}
        </div>
      )}
      {!current && <p className="hint">{t("decisions.past")}</p>}
      {shown.context && <p className="pre context">{shown.context}</p>}
      {editable && <p className="hint">{t("decisions.hint")}</p>}
      <div className="option-grid">
        {options.map((o) => (
          <OptionCard
            key={o.id}
            project={project}
            o={o}
            chosen={shown.chosen === o.id}
            editable={editable}
            onChoose={() => choose.mutate(o.id)}
            busy={choose.isPending}
          />
        ))}
      </div>
      {current && !decided ? (
        <section className="card feedback">
          <label htmlFor={`comment-${latest.id}`}>{t("decisions.comment")}</label>
          <textarea
            id={`comment-${latest.id}`}
            value={commentBox.value}
            onChange={(e) => commentBox.change(e.target.value)}
            onBlur={commentBox.flush}
            placeholder={t("decisions.commentPlaceholder")}
            rows={3}
          />
          <div className="actions">
            {latest.feedback_sent_at && <span className="hint">{t("decisions.sent")}</span>}
            <button
              className="primary"
              disabled={!anything || feedback.isPending}
              onClick={() => {
                commentBox.flush();
                feedback.mutate();
              }}
            >
              {t("decisions.again")}
            </button>
          </div>
        </section>
      ) : (
        shown.comment && (
          <section className="card feedback">
            <strong>{t("decisions.comment")}</strong>
            <p className="pre">{shown.comment}</p>
          </section>
        )
      )}
    </article>
  );
}

function OptionCard(props: {
  project: number;
  o: Decision["options"][number];
  chosen: boolean;
  editable: boolean;
  busy: boolean;
  onChoose: () => void;
}) {
  const { project, o, chosen, editable } = props;
  const client = useQueryClient();
  const patch = useMutation({
    mutationFn: (p: { starred?: boolean; note?: string }) => api.patchOption(o.id, p),
    onMutate: (p) => {
      // Optimistic: the star turns on at once.
      client.setQueryData<Decision[]>(["decisions", project], (all) =>
        all?.map((d) => ({ ...d, options: d.options.map((x) => (x.id === o.id ? { ...x, ...p } : x)) })),
      );
    },
    onSettled: () => client.invalidateQueries({ queryKey: ["decisions", project] }),
  });
  const note = useAutosave(o.note, (v) => patch.mutate({ note: v }));
  const [writing, setWriting] = useState(false);
  return (
    <div className={`card option-card ${chosen ? "chosen" : ""} ${o.starred ? "starred" : ""}`}>
      {o.media && <img src={api.mediaUrl(project, o.media)} alt={o.label} loading="lazy" />}
      <div className="option-head">
        <strong>{o.label}</strong>
        {chosen && <span className="chip ok">{t("decisions.chosen")}</span>}
        {editable ? (
          <button
            className={`star ${o.starred ? "on" : ""}`}
            aria-pressed={o.starred}
            aria-label={t("decisions.star")}
            title={t("decisions.star")}
            onClick={() => patch.mutate({ starred: !o.starred })}
          >
            {o.starred ? "★" : "☆"}
          </button>
        ) : (
          o.starred && (
            <span className="star on" aria-label={t("decisions.star")}>
              ★
            </span>
          )
        )}
      </div>
      {o.body && <p className="pre">{o.body}</p>}
      {o.pros && (
        <p className="pro">
          <span>{t("decisions.pros")}:</span> {o.pros}
        </p>
      )}
      {o.cons && (
        <p className="con">
          <span>{t("decisions.cons")}:</span> {o.cons}
        </p>
      )}
      {editable && (writing || note.value) ? (
        <textarea
          className="note"
          value={note.value}
          onChange={(e) => note.change(e.target.value)}
          onBlur={() => {
            note.flush();
            if (!note.value) setWriting(false);
          }}
          placeholder={t("decisions.notePlaceholder")}
          rows={2}
          autoFocus={writing && !o.note}
        />
      ) : (
        !editable && o.note && <p className="note-read">✎ {o.note}</p>
      )}
      {editable && (
        <div className="actions">
          {!writing && !note.value && (
            <button className="small" onClick={() => setWriting(true)}>
              ✎ {t("decisions.note")}
            </button>
          )}
          <button className="small primary" disabled={props.busy} onClick={props.onChoose}>
            {t("decisions.choose")}
          </button>
        </div>
      )}
    </div>
  );
}

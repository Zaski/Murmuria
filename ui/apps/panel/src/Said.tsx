// What the parts of Murmuria told each other about a feature: one line per message, with its kind, who said it to whom
// and its fields. The words that came with it open on demand: nothing in Murmuria decides by them.

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api, type Department, type OwnerCard, type Said } from "./api";
import { ago, count, t, tx } from "./i18n";
import { Icon, type IconName } from "./icons";
import { deptLabel } from "./people";

const KINDS = ["request", "assignment", "delivery", "review", "question", "answer", "pause", "notice", "lesson"] as const;

const ICONS: Record<string, IconName> = {
  request: "chat",
  assignment: "crew",
  delivery: "layers",
  review: "check",
  question: "question",
  answer: "send",
  pause: "pause",
  notice: "info",
  lesson: "docs",
};

/** What a field says that the owner would want to see at a glance: green when it went well, red when it did not. */
const TONE: Record<string, "ok" | "bad" | "warn"> = {
  "result.finished": "ok",
  "result.partial": "warn",
  "result.declined": "bad",
  "tests.pass": "ok",
  "tests.fail": "bad",
  "verdict.approve": "ok",
  "verdict.changes": "warn",
};

function who(key: string, departments: Department[] | undefined, orders: OwnerCard["orders"]): string {
  const [kind = "", id = ""] = key.split(/:(.*)/s);
  if (kind === "head") {
    const d = departments?.find((x) => x.key === id);
    return d ? deptLabel(d) : tx("said.who.head");
  }
  if (kind === "starling") {
    const order = orders.find((o) => o.id === Number(id));
    return order ? `${tx("said.who.starling")} · ${order.title}` : tx("said.who.starling");
  }
  return tx(`said.who.${kind}`);
}

/** A field as the owner reads it: its name and its value; the ones that count nothing are left out. */
function field(name: string, value: string | number): { text: string; tone?: string } | null {
  if (typeof value === "number") return value ? { text: count(`said.n.${name}`, value) } : null;
  if (value === "yes" || value === "no") return value === "yes" ? { text: tx(`said.yes.${name}`) } : null;
  const key = `said.v.${name}.${value}`;
  const text = tx(key);
  return { text: text === key ? value : text, tone: TONE[`${name}.${value}`] };
}

export function SaidList({ card, departments }: { card: OwnerCard; departments?: Department[] }) {
  const said = useQuery({ queryKey: ["said", card.id], queryFn: () => api.said(card.id) });
  const [only, setOnly] = useState<string | null>(null);
  const all = said.data ?? [];
  const shown = only ? all.filter((m) => m.kind === only) : all;
  if (!said.data) return null;
  if (!all.length) return <p className="muted">{t("said.none")}</p>;
  return (
    <>
      <div className="segmented wrap" role="group" aria-label={t("said.filter")}>
        <button type="button" className={only ? "" : "on"} aria-pressed={!only} onClick={() => setOnly(null)}>
          {t("said.all")} <small>{all.length}</small>
        </button>
        {KINDS.map((k) => {
          const n = all.filter((m) => m.kind === k).length;
          return n ? (
            <button key={k} type="button" className={only === k ? "on" : ""} aria-pressed={only === k} onClick={() => setOnly(k)}>
              {tx(`said.kind.${k}`)} <small>{n}</small>
            </button>
          ) : null;
        })}
      </div>
      <ol className="protocol">
        {shown.map((m) => (
          <Line key={m.id} m={m} from={who(m.sender, departments, card.orders)} to={who(m.recipient, departments, card.orders)} />
        ))}
      </ol>
    </>
  );
}

function Line({ m, from, to }: { m: Said; from: string; to: string }) {
  // A notice's words are the code of its template, which the chat writes out.
  const words = m.kind === "notice" ? "" : m.content;
  const facts = Object.entries(m.fields).flatMap(([k, v]) => {
    const f = field(k, v);
    return f ? [{ ...f, k }] : [];
  });
  const line = (
    <>
      <span className={`protocol-kind k-${m.kind}`}>
        <Icon name={ICONS[m.kind] ?? "chat"} size={15} />
        {tx(`said.kind.${m.kind}`)}
      </span>
      <span className="protocol-who">
        <b>{from}</b>
        <Icon name="arrow" size={14} />
        <b>{to}</b>
      </span>
      <span className="protocol-facts">
        {facts.map((f) => (
          <i key={f.k} className={f.tone}>
            {f.text}
          </i>
        ))}
      </span>
      <time>{ago(m.created_at)}</time>
    </>
  );
  return (
    <li>
      {words ? (
        <details>
          <summary>{line}</summary>
          <p>{words}</p>
        </details>
      ) : (
        <div>{line}</div>
      )}
    </li>
  );
}

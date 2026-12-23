import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import { AWAY_MS, digest, isEmpty } from "./absence";
import { count, fmt, stamp, t } from "./i18n";
import { Icon } from "./icons";

/**
 * When the owner last touched this project's panel, kept on this computer. Being away means no click, key or
 * scroll for a while, so a window left open overnight still counts as away. Returns the start of the absence
 * that just ended, if there was one, and a way to put it aside.
 */
function useAbsence(project: number) {
  const key = `murmuria.seen.${project}`;
  const [since, setSince] = useState<number | null>(null);
  const last = useRef(0);
  useEffect(() => {
    const stored = Number(localStorage.getItem(key) ?? 0);
    setSince(stored > 0 && Date.now() - stored > AWAY_MS ? stored : null);
    last.current = Date.now();
    localStorage.setItem(key, String(last.current));
    let written = last.current;
    const touch = () => {
      const now = Date.now();
      if (now - last.current > AWAY_MS) setSince((s) => s ?? last.current);
      last.current = now;
      // A write at most every 20 s: often enough to know when the owner left.
      if (now - written > 20_000) {
        written = now;
        localStorage.setItem(key, String(now));
      }
    };
    const events = ["pointerdown", "keydown", "wheel", "touchstart"] as const;
    for (const e of events) window.addEventListener(e, touch, { passive: true });
    return () => {
      for (const e of events) window.removeEventListener(e, touch);
      localStorage.setItem(key, String(last.current));
    };
  }, [key]);
  return [since, () => setSince(null)] as const;
}

/** A short summary of what changed while the owner was away, each item a way into it. Gone once seen. */
export function AwayDigest({ project }: { project: number }) {
  const [since, dismiss] = useAbsence(project);
  const on = since !== null;
  const tasks = useQuery({ queryKey: ["tasks", project], queryFn: () => api.tasks(project), enabled: on });
  const decisions = useQuery({ queryKey: ["decisions", project], queryFn: () => api.decisions(project), enabled: on });
  const docs = useQuery({ queryKey: ["docs", project], queryFn: () => api.docs(project), enabled: on });
  if (since === null || !tasks.data || !decisions.data || !docs.data) return null;
  const d = digest(since, tasks.data, decisions.data, docs.data);
  if (isEmpty(d)) return null;
  const projectId = String(project);
  const titles = (xs: { id: number; title: string }[]) =>
    xs
      .slice(0, 8)
      .map((x) => `#${x.id} ${x.title}`)
      .join("\n");
  return (
    <aside className="away" aria-label={fmt("away.title", { when: stamp(since) })}>
      <span className="away-title">{fmt("away.title", { when: stamp(since) })}</span>
      <button className="ghost small" onClick={dismiss}>
        {t("away.dismiss")}
      </button>
      <span className="away-items">
        {d.done.length > 0 && (
          <Link className="chip-link" to="/p/$projectId/$tab" params={{ projectId, tab: "board" }} title={titles(d.done)}>
            <Icon name="check" size={15} /> <span>{count("away.done", d.done.length)}</span>
          </Link>
        )}
        {d.troubled.length > 0 && (
          <Link className="chip-link problem" to="/p/$projectId/$tab" params={{ projectId, tab: "board" }} title={titles(d.troubled)}>
            <Icon name="alert" size={15} /> <span>{count("away.troubled", d.troubled.length)}</span>
          </Link>
        )}
        {d.decided.length > 0 && (
          <Link className="chip-link" to="/p/$projectId/$tab" params={{ projectId, tab: "decisions" }} title={titles(d.decided)}>
            <Icon name="decisions" size={15} /> <span>{count("away.decided", d.decided.length)}</span>
          </Link>
        )}
        {d.reports.length === 1 && (
          <Link className="chip-link" to="/p/$projectId/docs/$docId" params={{ projectId, docId: String(d.reports[0].id) }}>
            <Icon name="docs" size={15} /> <span>{fmt("away.report", { title: d.reports[0].title })}</span>
          </Link>
        )}
        {d.reports.length > 1 && (
          <Link className="chip-link" to="/p/$projectId/$tab" params={{ projectId, tab: "docs" }} title={titles(d.reports)}>
            <Icon name="docs" size={15} /> <span>{fmt("away.reports.other", { n: d.reports.length })}</span>
          </Link>
        )}
      </span>
    </aside>
  );
}

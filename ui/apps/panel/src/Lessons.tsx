// What a department has learnt in this project: each lesson goes with its work while it is on.
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "./api";
import { ago, fmt, t } from "./i18n";
import { useCut } from "./Side";

export function Lessons({ id, department }: { id: number; department: string }) {
  const q = useQuery({ queryKey: ["lessons", id], queryFn: () => api.lessons(id) });
  const client = useQueryClient();
  const [find, setFind] = useState("");
  const set = useMutation({
    mutationFn: ({ lesson, active }: { lesson: number; active: boolean }) => api.setLesson(lesson, active),
    onSettled: () => client.invalidateQueries({ queryKey: ["lessons", id] }),
  });
  const all = (q.data ?? []).filter((l) => l.department === department).sort((x, y) => y.created_at - x.created_at);
  const word = find.trim().toLocaleLowerCase();
  const { shown, more } = useCut(word ? all.filter((l) => l.text.toLocaleLowerCase().includes(word)) : all, 6);
  return (
    <section className="tile lessons">
      <h3>
        {t("lessons.title")} <span className="count">{all.filter((l) => l.active).length}</span>
        {all.length > 12 && <input type="search" value={find} onChange={(e) => setFind(e.target.value)} placeholder={t("lessons.find")} aria-label={t("lessons.find")} />}
      </h3>
      <p>{all.length === 0 ? t("lessons.empty") : t("lessons.hint")}</p>
      {shown.map((l) => (
        <label key={l.id} className={`plain-row lesson ${l.active ? "" : "off"}`}>
          <span className="switch">
            <input type="checkbox" checked={l.active} disabled={set.isPending} onChange={(e) => set.mutate({ lesson: l.id, active: e.target.checked })} aria-label={l.active ? t("lessons.on") : t("lessons.off")} />
            <span aria-hidden="true" />
          </span>
          <span>{l.text}</span>
          <small title={l.source_task !== null ? fmt("lessons.fromTask", { id: l.source_task }) : undefined}>{ago(l.created_at)}</small>
        </label>
      ))}
      {more}
    </section>
  );
}

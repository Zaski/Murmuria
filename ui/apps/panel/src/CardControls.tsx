import { useMutation } from "@tanstack/react-query";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import { api, type Task } from "./api";
import { fmt, t } from "./i18n";
import { actionError, type Controls, runRefusal } from "./taskControls";

type Sheet = "reject" | "retry" | "redo" | "delete";

/**
 * The card's action bar: the state changes it is given, then the owner's controls valid for the task (run now, redo,
 * retry, reject, delete). Redo, retry, reject and delete ask first in a modal sheet, mounted only while it is open.
 * Redo is a done or cancelled task's one way back: it goes through retry, continuing from the existing work unless
 * the owner picks starting from scratch. Acting only refreshes the board's data: nothing scrolls or moves on its own.
 */
export function CardControls(props: {
  task: Task;
  controls: Controls;
  dependents: { id: number; title: string }[];
  refresh: () => void;
  children?: ReactNode;
}) {
  const { task, controls: c, dependents, refresh } = props;
  const box = useRef<HTMLDialogElement>(null);
  const [sheet, setSheet] = useState<Sheet | null>(null);
  const [comment, setComment] = useState("");
  const [fromZero, setFromZero] = useState(false);
  const zeroId = useId();
  const pick = useId();
  useEffect(() => {
    if (sheet && !box.current?.open) box.current?.showModal();
  }, [sheet]);
  const close = () => box.current?.close();
  const reject = useMutation({
    mutationFn: () => api.rejectTask(task.id, comment.trim()),
    onSuccess: () => {
      close();
      setComment("");
    },
    onSettled: refresh,
  });
  const retry = useMutation({
    mutationFn: () => api.retryTask(task.id, fromZero),
    onSuccess: () => {
      close();
      setFromZero(false);
    },
    onSettled: refresh,
  });
  const remove = useMutation({ mutationFn: () => api.deleteTask(task.id), onSuccess: close, onSettled: refresh });
  const runNow = useMutation({ mutationFn: () => api.runTaskNow(task.id), onSettled: refresh });
  const busy = reject.isPending || retry.isPending || remove.isPending || runNow.isPending;
  const ask = (s: Sheet) => {
    ({ reject, retry, redo: retry, delete: remove })[s].reset();
    // Each opening starts from the default: continue from the existing work.
    setFromZero(false);
    setSheet(s);
  };
  if (!props.children && !c.reject && !c.retry && !c.redo && !c.delete && !c.runNow) return null;
  return (
    <>
      {c.runNow && runNow.isError && <p className="why small">{runRefusal(runNow.error)}</p>}
      <div className="actions">
        {props.children}
        {c.runNow && (
          <button className="small" disabled={busy} onClick={() => runNow.mutate()}>
            {t("task.runNow")}
          </button>
        )}
        {c.redo && (
          <button className="small" disabled={busy} onClick={() => ask("redo")}>
            {t("task.redo")}
          </button>
        )}
        {c.retry && (
          <button className="small" disabled={busy} onClick={() => ask("retry")}>
            {t("task.retry")}
          </button>
        )}
        {c.reject && (
          <button className="small" disabled={busy} onClick={() => ask("reject")}>
            {t("task.reject")}
          </button>
        )}
        {c.delete && (
          <button className="small danger" disabled={busy} onClick={() => ask("delete")}>
            {t("task.delete")}
          </button>
        )}
      </div>
      {sheet && (
        <dialog ref={box} className="sheet" closedby="any" onClose={() => setSheet(null)}>
          <form method="dialog" onSubmit={(e) => e.preventDefault()}>
            {sheet === "reject" && (
              <>
                <h2>{fmt("task.reject.title", { id: task.id })}</h2>
                <p className="muted small">{t("task.reject.intro")}</p>
                <label>
                  {t("task.reject.comment")}
                  <textarea value={comment} onChange={(e) => setComment(e.target.value)} rows={4} required autoFocus />
                </label>
                {reject.isError && <p className="why small">{actionError(reject.error)}</p>}
                <Buttons close={close} send={() => reject.mutate()} disabled={!comment.trim() || reject.isPending}>
                  {t("task.reject.send")}
                </Buttons>
              </>
            )}
            {sheet === "retry" && (
              <>
                <h2>{fmt("task.retry.title", { id: task.id })}</h2>
                <p className="muted small">{t("task.retry.intro")}</p>
                {/* Not wrapped in its label: the sheet lays labels out as a column, and the box goes beside its words. */}
                <span className="toggle">
                  <input id={zeroId} type="checkbox" checked={fromZero} onChange={(e) => setFromZero(e.target.checked)} />
                  <label htmlFor={zeroId}>{t("task.retry.fromZero")}</label>
                </span>
                {retry.isError && <p className="why small">{actionError(retry.error)}</p>}
                <Buttons close={close} send={() => retry.mutate()} disabled={retry.isPending}>
                  {t("task.retry.send")}
                </Buttons>
              </>
            )}
            {sheet === "redo" && (
              <>
                <h2>{fmt("task.redo.title", { id: task.id })}</h2>
                <p className="muted small">{t("task.redo.intro")}</p>
                {([false, true] as const).map((zero) => (
                  <label key={String(zero)}>
                    <span className="toggle">
                      <input type="radio" name={pick} checked={fromZero === zero} onChange={() => setFromZero(zero)} />
                      {t(zero ? "task.redo.scratch" : "task.redo.continue")}
                    </span>
                    <span className="muted small">{t(zero ? "task.redo.scratchHint" : "task.redo.continueHint")}</span>
                  </label>
                ))}
                {retry.isError && <p className="why small">{actionError(retry.error)}</p>}
                <Buttons close={close} send={() => retry.mutate()} disabled={retry.isPending}>
                  {t("task.redo.send")}
                </Buttons>
              </>
            )}
            {sheet === "delete" && (
              <>
                <h2>{fmt("task.delete.title", { id: task.id })}</h2>
                <p className="small">{dependents.length > 0 ? t("task.delete.deps") : t("task.delete.alone")}</p>
                {dependents.length > 0 && (
                  <ul className="blocks-tasks small">
                    {dependents.map((d) => (
                      <li key={d.id}>
                        #{d.id} {d.title}
                      </li>
                    ))}
                  </ul>
                )}
                {remove.isError && <p className="why small">{actionError(remove.error)}</p>}
                <Buttons close={close} send={() => remove.mutate()} disabled={remove.isPending} danger>
                  {t("task.delete.send")}
                </Buttons>
              </>
            )}
          </form>
        </dialog>
      )}
    </>
  );
}

function Buttons(props: { close: () => void; send: () => void; disabled: boolean; danger?: boolean; children: ReactNode }) {
  return (
    <div className="actions">
      <button type="button" className="ghost" onClick={props.close}>
        {t("task.back")}
      </button>
      <button type="button" className={props.danger ? "danger" : "primary"} disabled={props.disabled} onClick={props.send}>
        {props.children}
      </button>
    </div>
  );
}

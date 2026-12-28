// The project's team: every department by area, each fused to its own page: whether it works here, what it has in its
// hands, what it can do, its songs and what it has learnt. The owner's choice of who works wins over Rumbo's.
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useEffect, useRef, useState } from "react";
import { ApiFailure, api, AREAS, type Area, type CardState, type Department, type DepartmentList, type NewDepartment, type OwnerCard, type Specialty } from "./api";
import { Avatar, Face } from "./Avatar";
import { useBoard } from "./cards";
import { DepartmentBoard } from "./DepartmentBoard";
import { StateMark } from "./glyphs";
import { ago, count, fmt, t, tx } from "./i18n";
import { Improve } from "./Improve";
import { Icon } from "./icons";
import { deptHue, deptLabel, deptName, specialtyName, useDepartments } from "./people";
import { Songs } from "./Songs";
import { Lessons } from "./Lessons";
import { Side, SideHead, useCut, usePart } from "./Side";

/** The words for an error the core gave back, by its code (and field). */
function orgError(e: unknown): string {
  if (e instanceof ApiFailure) {
    if (e.code === "invalid" && e.field && ["name", "head", "area", "specialties"].includes(e.field)) return tx(`org.err.${e.field}`);
    if (["exists", "house", "locked"].includes(e.code)) return tx(`org.err.${e.code}`);
  }
  return t("org.err.other");
}

/** What the row says about how the department is on: its activation, or why it is fixed, or that it is off. */
function caption(d: Department): string {
  if (d.locked) return d.activation === "exposed" ? t("org.fixedExposed") : tx("activation.always");
  if (!d.active) return t("org.off");
  return tx(`activation.${d.activation}`);
}

/** Who decided the department's state, and when. */
function changedBy(d: Department): string {
  const when = d.changed_at ? ago(d.changed_at) : "";
  switch (d.source) {
    case "owner":
      return fmt("org.changedBy.owner", { when });
    case "rumbo":
      return fmt("org.changedBy.rumbo", { when });
    case "fixed":
      return t("org.changedBy.fixed");
    default:
      return t("org.changedBy.default");
  }
}

export function Team({ id }: { id: number }) {
  const q = useDepartments(id);
  const board = useBoard(id);
  const [adding, setAdding] = useState(false);
  const all = q.data?.departments ?? [];
  const [open, setOpen] = usePart(["improve", "asks", ...all.map((d) => d.key)], "improve");
  const shown = all.find((d) => d.key === open);
  const busy = (d: Department) => (board.data?.cards ?? []).filter((c) => c.department === d.key).reduce((n, c) => n + c.starlings, 0);
  if (q.isError) return <p className="empty-line">{t("org.err.load")}</p>;
  return (
    <Side
      label={t("tab.team")}
      open={open}
      onOpen={setOpen}
      top={
        <button onClick={() => setAdding(true)}>
          <Icon name="plus" size={16} /> {t("org.add")}
        </button>
      }
      groups={[
        {
          key: "whole",
          title: t("org.whole"),
          parts: [
            { key: "improve", title: t("improve.title"), icon: <Avatar role="coach" size={32} /> },
            { key: "asks", title: t("deptboard.title"), icon: <span className="bird-disc"><Icon name="chat" size={17} /></span> },
          ],
        },
        ...AREAS.map((a) => ({
          key: a,
          title: tx(`area.${a}`),
          parts: all
            .filter((d) => d.area === a)
            .map((d) => ({
              key: d.key,
              title: d.head,
              note: d.active ? deptName(d) : fmt("org.offIn", { name: deptName(d) }),
              icon: <Face head={d.head} portrait={d.portrait} hue={deptHue(d)} size={32} />,
              end: busy(d) > 0 ? <span className="badge warn" title={count("says.working", busy(d))}>{busy(d)}</span> : undefined,
              off: !d.active,
            })),
        })),
      ]}
    >
      {open === "improve" && <Improve id={id} />}
      {open === "asks" && <DepartmentBoard id={id} />}
      {shown && <DepartmentPage key={shown.key} project={id} d={shown} cards={(board.data?.cards ?? []).filter((c) => c.department === shown.key)} onGone={() => setOpen("improve")} />}
      {adding && <AddDepartment project={id} close={() => setAdding(false)} />}
    </Side>
  );
}

/** What a department has in its hands, the nearest first. */
const IN_HAND: CardState[] = ["running", "needs_you", "paused", "next", "waiting"];

/** One department: its head, whether it works here, what it has in its hands, what it knows and what it has learnt. */
function DepartmentPage({ project, d, cards, onGone }: { project: number; d: Department; cards: OwnerCard[]; onGone: () => void }) {
  const client = useQueryClient();
  const [confirm, setConfirm] = useState(false);
  // The house's specialties are named by key; the ones heads made are named as written and have their own state.
  const house = d.specialties.filter((s) => s.state === "permanent");
  const made = d.specialties.filter((s) => s.state !== "permanent");
  const refresh = () => client.invalidateQueries({ queryKey: ["departments", project] });
  const set = useMutation({
    mutationFn: (active: boolean | null) => api.setDepartment(project, d.key, active),
    // The core answers with the department as it now is: put it in place, so nothing moves or reloads.
    onSuccess: (now) =>
      client.setQueryData<DepartmentList>(["departments", project], (old) =>
        old ? { ...old, departments: old.departments.map((x) => (x.key === now.key ? now : x)) } : old,
      ),
    onSettled: refresh,
  });
  const remove = useMutation({
    mutationFn: () => api.deleteDepartment(project, d.key),
    onSuccess: onGone,
    onSettled: () => {
      refresh();
      client.invalidateQueries({ queryKey: ["tasks", project] });
    },
  });
  const error = set.isError ? orgError(set.error) : remove.isError ? orgError(remove.error) : null;
  const hand = IN_HAND.flatMap((s) => cards.filter((c) => c.state === s));
  const { shown, more } = useCut(hand, 5);
  return (
    <article className={`dept-page ${d.active ? "" : "off"}`} data-dept={d.key}>
      <SideHead icon={<Face head={d.head} portrait={d.portrait} hue={deptHue(d)} size={60} />} title={d.head} note={deptName(d)}>
        {d.locked ? (
          <span className="tag">{caption(d)}</span>
        ) : (
          <label className="switch-row">
            {t("org.worksHere")}
            <span className="switch">
              <input type="checkbox" checked={d.active} disabled={set.isPending} aria-label={fmt("org.switch", { name: deptLabel(d) })} onChange={(e) => set.mutate(e.target.checked)} />
              <span aria-hidden="true" />
            </span>
          </label>
        )}
      </SideHead>
      {error && <p className="field-error" role="alert">{error}</p>}
      <section className="tile">
        <h3>{t("org.how")}</h3>
        <p>
          {tx(`org.why.${d.activation}`)} {changedBy(d)}{" "}
          {d.owner !== null && d.rumbo !== null && t(d.rumbo ? "org.rumboWas.on" : "org.rumboWas.off")}
        </p>
        {(d.provisional || d.custom) && <p>{d.provisional ? t("org.provisional") : t("org.own")}</p>}
        {((d.owner !== null && !d.locked) || d.custom) && (
          <div className="tile-acts">
            {d.owner !== null && !d.locked && (
              <button className="small" title={t("org.letRumboHint")} disabled={set.isPending} onClick={() => set.mutate(null)}>
                {t("org.letRumbo")}
              </button>
            )}
            {d.custom &&
              (confirm ? (
                <>
                  <span>{t("org.deleteHint")}</span>
                  <button className="small" onClick={() => setConfirm(false)}>
                    {t("org.cancel")}
                  </button>
                  <button className="small danger" disabled={remove.isPending} onClick={() => remove.mutate()}>
                    {fmt("org.deleteConfirm", { name: deptName(d) })}
                  </button>
                </>
              ) : (
                <button className="small danger" onClick={() => setConfirm(true)}>
                  {t("org.delete")}
                </button>
              ))}
          </div>
        )}
      </section>
      {d.active && (
        <section className="tile">
          <h3>
            {t("org.hand")} <span className="count">{hand.length}</span>
          </h3>
          {hand.length === 0 ? (
            <p>{t("org.handNone")}</p>
          ) : (
            shown.map((c) => (
              <Link key={c.id} className="plain-row" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "board" }} search={{ task: c.id }}>
                <StateMark state={c.state} />
                <span>{c.title}</span>
                <small>{tx(`card.state.${c.state}`)}</small>
              </Link>
            ))
          )}
          {more}
        </section>
      )}
      {(house.length > 0 || made.length === 0) && (
        <section className="tile">
          <h3>
            {t("org.specialties")} <span className="count">{house.length}</span>
          </h3>
          {house.length === 0 ? (
            <p>{t("org.noSpecialties")}</p>
          ) : (
            <ul className="tags orgchart-specs">
              {house.map((s) => (
                <li key={s.key} className="tag">
                  {specialtyName(d, s)}
                </li>
              ))}
            </ul>
          )}
          <p>{t("org.starlings")}</p>
        </section>
      )}
      {made.length > 0 && <MadeToMeasure project={project} list={made} />}
      <Songs project={project} department={d.key} name={deptName(d)} custom={d.custom} />
      <Lessons id={project} department={d.key} />
    </article>
  );
}

/** The specialties heads made to measure: whether each stays, what it does and where it came from. */
function MadeToMeasure({ project, list }: { project: number; list: Specialty[] }) {
  const projectId = String(project);
  return (
    <section className="tile made" aria-label={t("org.made")}>
      <h3>
        {t("org.made")} <span className="count">{list.length}</span>
      </h3>
      <p>{t("org.made.hint")}</p>
      {list.map((s) => (
        <details key={s.key}>
          <summary className="plain-row">
            <Icon name="sparkle" size={17} />
            <span>{s.name}</span>
            {s.kind === "song" && <span className="tag">{t("org.made.song")}</span>}
            <span className={`tag ${s.state === "kept" ? "done" : "running"}`}>{tx(`org.made.${s.state}`)}</span>
            <Icon name="down" size={15} />
          </summary>
          <p>
            {s.description || t("org.made.noDescription")} {s.state === "kept" ? t("org.made.keptNote") : t("org.made.temporaryNote")}
          </p>
          <div className="tile-acts">
            {s.task_id !== null && (
              <Link className="button small" to="/p/$projectId/$tab" params={{ projectId, tab: "board" }} search={{ task: s.task_id }}>
                {fmt("org.made.piece", { id: s.task_id })}
              </Link>
            )}
            {s.state === "kept" && s.decision_id !== null && (
              <Link className="button small" to="/p/$projectId/decisions/$decisionId" params={{ projectId, decisionId: String(s.decision_id) }}>
                {t("org.made.decision")}
              </Link>
            )}
          </div>
        </details>
      ))}
    </section>
  );
}

type Draft = { name: string };

/** The sheet that adds a department of the project's own. */
function AddDepartment({ project, close }: { project: number; close: () => void }) {
  const box = useRef<HTMLDialogElement>(null);
  const client = useQueryClient();
  const [name, setName] = useState("");
  const [head, setHead] = useState("");
  const [area, setArea] = useState<Area>("create");
  const [specs, setSpecs] = useState<Draft[]>([{ name: "" }]);
  useEffect(() => {
    if (!box.current?.open) box.current?.showModal();
  }, []);
  const add = useMutation({
    mutationFn: (d: NewDepartment) => api.addDepartment(project, d),
    onSuccess: () => {
      client.invalidateQueries({ queryKey: ["departments", project] });
      box.current?.close();
    },
  });
  const send = () =>
    add.mutate({
      name: name.trim(),
      head: head.trim(),
      area,
      specialties: specs
        .filter((s) => s.name.trim())
        .map((s) => ({ name: s.name.trim() })),
    });
  const edit = (i: number, patch: Partial<Draft>) => setSpecs((all) => all.map((s, j) => (j === i ? { ...s, ...patch } : s)));
  return (
    <dialog ref={box} className="sheet orgchart-sheet" closedby="any" onClose={close}>
      <form method="dialog" onSubmit={(e) => e.preventDefault()}>
        <h2>{t("org.add.title")}</h2>
        <p className="muted small">{t("org.add.intro")}</p>
        <label>
          {t("org.add.name")}
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={60} required autoFocus />
        </label>
        <label>
          {t("org.add.head")}
          <input value={head} onChange={(e) => setHead(e.target.value)} maxLength={60} required />
        </label>
        <label>
          {t("org.add.area")}
          <select value={area} onChange={(e) => setArea(e.target.value as Area)}>
            {AREAS.map((a) => (
              <option key={a} value={a}>
                {tx(`area.${a}`)}
              </option>
            ))}
          </select>
        </label>
        <fieldset className="orgchart-specs-edit">
          <legend>{t("org.add.specialties")}</legend>
          {specs.map((s, i) => (
            <div key={i} className="orgchart-spec-row">
              <input
                value={s.name}
                maxLength={60}
                aria-label={fmt("org.add.specialty", { n: i + 1 })}
                onChange={(e) => edit(i, { name: e.target.value })}
              />
              <button
                type="button"
                className="icon"
                aria-label={fmt("org.add.remove", { n: i + 1 })}
                title={fmt("org.add.remove", { n: i + 1 })}
                onClick={() => setSpecs((all) => all.filter((_, j) => j !== i))}
              >
                <Icon name="x" size={15} />
              </button>
            </div>
          ))}
          <button type="button" className="small ghost orgchart-more" onClick={() => setSpecs((all) => [...all, { name: "" }])}>
            <Icon name="plus" size={15} /> {t("org.add.more")}
          </button>
        </fieldset>
        {add.isError && <p className="why small">{orgError(add.error)}</p>}
        <div className="actions">
          <button type="button" className="ghost" onClick={() => box.current?.close()}>
            {t("org.back")}
          </button>
          <button type="button" className="primary" disabled={!name.trim() || !head.trim() || add.isPending} onClick={send}>
            {t("org.add.send")}
          </button>
        </div>
      </form>
    </dialog>
  );
}

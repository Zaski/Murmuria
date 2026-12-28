// The project's team: its departments as an org chart by area, each with its head, its specialties and whether it
// works in this project. The owner switches departments here; their choice wins over Rumbo's. Starlings stay
// anonymous: only the heads have a name and a face. Each department also shows its songs as this project sees them.
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useEffect, useId, useRef, useState } from "react";
import { ApiFailure, api, AREAS, type Area, type Department, type DepartmentList, type NewDepartment, type Specialty } from "./api";
import { Face } from "./Avatar";
import { DepartmentBoard } from "./DepartmentBoard";
import { ago, fmt, t, tx } from "./i18n";
import { Improve } from "./Improve";
import { Icon } from "./icons";
import { deptHue, deptLabel, deptName, specialtyName, useDepartments } from "./people";
import { Songs } from "./Songs";
import { Lessons } from "./TaskSheet";
import { useOpenSet } from "./useOpenSet";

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
  const client = useQueryClient();
  const [open, toggle] = useOpenSet<string>();
  const [adding, setAdding] = useState(false);
  // The core answers with the department as it now is: put it in place, so no row moves and nothing reloads.
  const put = (d: Department) =>
    client.setQueryData<DepartmentList>(["departments", id], (old) =>
      old ? { ...old, departments: old.departments.map((x) => (x.key === d.key ? d : x)) } : old,
    );
  const refresh = () => client.invalidateQueries({ queryKey: ["departments", id] });
  const set = useMutation({
    mutationFn: ({ key, active }: { key: string; active: boolean | null }) => api.setDepartment(id, key, active),
    onSuccess: put,
    onSettled: refresh,
  });
  const remove = useMutation({
    mutationFn: (key: string) => api.deleteDepartment(id, key),
    onSettled: () => {
      refresh();
      client.invalidateQueries({ queryKey: ["tasks", id] });
    },
  });
  if (q.isError) return <p className="empty-line">{t("org.err.load")}</p>;
  const all = q.data?.departments ?? [];
  const row = (d: Department) => (
    <DepartmentRow
      key={d.key}
      project={id}
      d={d}
      open={open.has(d.key)}
      toggle={() => toggle(d.key)}
      saving={set.isPending && set.variables?.key === d.key}
      setActive={(active) => set.mutate({ key: d.key, active })}
      remove={() => remove.mutate(d.key)}
      removing={remove.isPending && remove.variables === d.key}
      error={
        set.isError && set.variables?.key === d.key
          ? orgError(set.error)
          : remove.isError && remove.variables === d.key
            ? orgError(remove.error)
            : null
      }
    />
  );
  const area = (a: Area) => all.filter((d) => d.area === a);
  return (
    <section className="orgchart">
      <Improve id={id} />
      <header className="card orgchart-head">
        <div>
          <p className="hint">{t("org.intro")}</p>
          <p className="hint">{t("org.starlings")}</p>
        </div>
        <button className="primary" onClick={() => setAdding(true)}>
          <Icon name="plus" size={16} /> {t("org.add")}
        </button>
      </header>
      {q.isSuccess && (
        <>
          <section className="card orgchart-tier" aria-labelledby={`orgchart-${id}-coordinate`}>
            <h3 id={`orgchart-${id}-coordinate`}>{tx("area.coordinate")}</h3>
            <ul className="orgchart-rows">{area("coordinate").map(row)}</ul>
          </section>
          {(["create", "care", "operate"] as const).map((a) => (
            <section key={a} className={`card orgchart-area orgchart-${a}`} aria-labelledby={`orgchart-${id}-${a}`}>
              <h3 id={`orgchart-${id}-${a}`}>{tx(`area.${a}`)}</h3>
              <ul className="orgchart-rows">{area(a).map(row)}</ul>
            </section>
          ))}
        </>
      )}
      <DepartmentBoard id={id} />
      <Lessons id={id} departments={all} />
      {adding && <AddDepartment project={id} close={() => setAdding(false)} />}
    </section>
  );
}

function DepartmentRow(props: {
  project: number;
  d: Department;
  open: boolean;
  toggle: () => void;
  saving: boolean;
  setActive: (active: boolean | null) => void;
  remove: () => void;
  removing: boolean;
  error: string | null;
}) {
  const { d, open } = props;
  const [confirm, setConfirm] = useState(false);
  const details = useId();
  const label = deptLabel(d);
  // The house's specialties are named by key; the ones heads made are named as written and have their own state.
  const house = d.specialties.filter((s) => s.state === "permanent");
  const made = d.specialties.filter((s) => s.state !== "permanent");
  return (
    <li className={`orgchart-dept${d.active ? "" : " off"}${open ? " open" : ""}`} data-dept={d.key}>
      <div className="orgchart-row">
        <button
          className="orgchart-open"
          aria-expanded={open}
          aria-controls={details}
          aria-label={fmt("org.open", { name: label })}
          onClick={props.toggle}
        >
          <Face head={d.head} portrait={d.portrait} hue={deptHue(d)} size={40} />
          <span className="orgchart-names">
            <span className="orgchart-name">
              <strong>{d.head}</strong> <span className="muted">({deptName(d)})</span>
            </span>
            <span className="faint orgchart-caption" title={caption(d)}>
              {caption(d)}
            </span>
          </span>
          <Icon name="down" size={16} />
        </button>
        {d.locked ? (
          <span className="faint orgchart-always">{t("org.always")}</span>
        ) : (
          <label className="switch" onClick={(e) => e.stopPropagation()}>
            <input
              type="checkbox"
              checked={d.active}
              disabled={props.saving}
              aria-label={fmt("org.switch", { name: label })}
              onChange={(e) => props.setActive(e.target.checked)}
            />
            <span aria-hidden="true" />
          </label>
        )}
      </div>
      {props.error && <p className="why small">{props.error}</p>}
      <div id={details} className="orgchart-details" hidden={!open}>
        {open && (
          <>
            <p className="small muted">{tx(`org.why.${d.activation}`)}</p>
            {(d.provisional || d.custom) && (
              <p className="small faint">{d.provisional ? t("org.provisional") : t("org.own")}</p>
            )}
            <h4>{t("org.specialties")}</h4>
            {house.length === 0 && made.length === 0 && <p className="small faint">{t("org.noSpecialties")}</p>}
            {house.length > 0 && (
              <ul className="chips orgchart-specs">
                {house.map((s) => (
                  <li key={s.key} className="chip">
                    {specialtyName(d, s)}
                  </li>
                ))}
              </ul>
            )}
            {made.length > 0 && <MadeToMeasure project={props.project} list={made} />}
            <Songs project={props.project} department={d.key} name={deptName(d)} custom={d.custom} />
            <p className="small">
              {changedBy(d)}{" "}
              {d.owner !== null && d.rumbo !== null && <span className="muted">{t(d.rumbo ? "org.rumboWas.on" : "org.rumboWas.off")}</span>}
            </p>
            <div className="actions orgchart-actions">
              {d.owner !== null && !d.locked && (
                <button className="small" title={t("org.letRumboHint")} disabled={props.saving} onClick={() => props.setActive(null)}>
                  {t("org.letRumbo")}
                </button>
              )}
              {d.custom &&
                (confirm ? (
                  <>
                    <span className="small muted">{t("org.deleteHint")}</span>
                    <button className="small ghost" onClick={() => setConfirm(false)}>
                      {t("org.cancel")}
                    </button>
                    <button className="small danger" disabled={props.removing} onClick={props.remove}>
                      {fmt("org.deleteConfirm", { name: deptName(d) })}
                    </button>
                  </>
                ) : (
                  <button className="small danger" onClick={() => setConfirm(true)}>
                    {t("org.delete")}
                  </button>
                ))}
            </div>
          </>
        )}
      </div>
    </li>
  );
}

/** The specialties heads made for a piece: their state, kind and description, and where they came from. */
function MadeToMeasure({ project, list }: { project: number; list: Specialty[] }) {
  const pid = String(project);
  const heading = useId();
  return (
    <section className="orgchart-made" aria-labelledby={heading}>
      <h4 id={heading}>{t("org.made")}</h4>
      <p className="small faint">{t("org.made.hint")}</p>
      <ul className="orgchart-made-list">
        {list.map((s) => (
          <li key={s.key}>
            <details className="more orgchart-made-item">
              <summary>
                <span className="orgchart-made-name">{s.name}</span>
                <span className={`chip ${s.state === "kept" ? "ok" : "warn"}`}>{tx(`org.made.${s.state}`)}</span>
                {s.kind === "song" && <span className="chip song">{t("org.made.song")}</span>}
                <Icon name="down" size={15} />
              </summary>
              <div className="more-body orgchart-made-body">
                <p>{s.description || t("org.made.noDescription")}</p>
                <p className="muted">{s.state === "kept" ? t("org.made.keptNote") : t("org.made.temporaryNote")}</p>
                <p className="orgchart-made-links">
                  {s.task_id !== null && (
                    <Link className="link-btn" to="/p/$projectId/$tab" params={{ projectId: pid, tab: "board" }} search={{ task: s.task_id }}>
                      {fmt("org.made.piece", { id: s.task_id })}
                    </Link>
                  )}
                  {s.state === "kept" && s.decision_id !== null && (
                    <Link
                      className="link-btn"
                      to="/p/$projectId/decisions/$decisionId"
                      params={{ projectId: pid, decisionId: String(s.decision_id) }}
                    >
                      {t("org.made.decision")}
                    </Link>
                  )}
                </p>
              </div>
            </details>
          </li>
        ))}
      </ul>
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

// A department's songs in the Team view: what its starlings may carry, read as this project sees it. Each song's
// text comes from a layer (every project's, or this project's own) and a version of it; the owner writes a new
// version at either layer, takes the project back to the inherited text, vetoes a song here or adds one. The same
// details serve a work order's layer on the board (see `SongDetails`).
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState } from "react";
import { ApiFailure, api, type NewSong, type ResolvedSong, type Song, type SongAt, type SongLayer, type SongVersion } from "./api";
import { useLive } from "./events";
import { fmt, t, tx } from "./i18n";
import { Icon } from "./icons";
import { useOpenSet } from "./useOpenSet";

/** The longest name, text and note the core takes (its songs module's NAME_MAX, BODY_MAX and NOTE_MAX). */
const NAME_MAX = 80;
const BODY_MAX = 12_000;
const NOTE_MAX = 300;

/** The layer `at` reads and writes: the project's, or one of its work orders'. */
export const layerOf = (at: SongAt): SongLayer => (at.task === undefined ? "project" : "order");

/** The query that holds the library as `at` reads it. A project's key is the prefix of its orders' keys. */
export const songsKey = (at: SongAt) => (at.task === undefined ? ["songs", at.project] : ["songs", at.project, "order", at.task]);

/** The words for an error the core gave back, by its code (and field), as the layer `here` reads them. */
function songError(e: unknown, here: SongLayer = "project"): string {
  if (e instanceof ApiFailure) {
    if (e.code === "invalid" && e.field && ["name", "body", "note"].includes(e.field)) return tx(`songs.err.${e.field}`);
    if (e.code === "already_inherits" && here === "order") return t("songs.err.already_inherits.order");
    if (["exists", "nothing_above", "already_inherits", "unknown_department", "not_found", "task_mismatch", "started"].includes(e.code)) {
      return tx(`songs.err.${e.code}`);
    }
  }
  return t("songs.err.other");
}

/** What a row says beside the name, when the project made the song differ from the house's. */
function rowNote(s: Song): string | null {
  if (s.vetoed) return t("songs.note.vetoed");
  if (s.custom) return t("songs.note.own");
  if (s.layer === "project") return t("songs.note.changed");
  return null;
}

/** The version whose text the song uses. */
function currentVersion(s: Song): SongVersion | undefined {
  return s.lines.find((l) => l.layer === s.layer)?.versions.find((v) => v.version === s.version);
}

/**
 * The version whose text the song had at `since` (milliseconds), read from the lowest layer up: a layer gives its
 * newest version from then, unless it had none or that one went back to the layer above. Without a moment, or when
 * the lines have nothing from then, the version it uses now.
 */
export function versionAt(s: Song, since: number | null): SongVersion | undefined {
  if (since !== null) {
    for (const l of [...s.lines].reverse()) {
      const v = l.versions.find((x) => x.created_at <= since);
      if (v && !v.inherit) return v;
    }
  }
  return currentVersion(s);
}

/** What the owner does to a song. A version is for every project when `global`. */
export type Act = { kind: "version"; global: boolean; body: string; note: string } | { kind: "inherit" } | { kind: "veto"; vetoed: boolean };

/**
 * The song as the layer `here` sees it after the owner's act, from what the core answered: the answer has no lines,
 * so the written layer's line gets the version the store has just added (the next number in that line, by the owner).
 */
export function written(s: Song, r: ResolvedSong, a: Act, here: SongLayer = "project"): Song {
  const layer: SongLayer = a.kind === "version" && a.global ? "global" : here;
  const add = (version: number, body: string, inherit: boolean, note: string) =>
    s.lines.map((l) =>
      l.layer === layer
        ? {
            ...l,
            inherits: inherit,
            versions: [{ layer, version, body, inherit, author: "owner" as const, note, created_at: Date.now() }, ...l.versions],
          }
        : l,
    );
  switch (a.kind) {
    case "veto":
      return { ...s, ...r };
    case "inherit": {
      const last = Math.max(0, ...(s.lines.find((l) => l.layer === here)?.versions.map((v) => v.version) ?? []));
      return { ...s, ...r, lines: add(last + 1, "", true, "") };
    }
    case "version": {
      const lines = add(r.version, r.body, false, a.note);
      if (!a.global) return { ...s, ...r, lines };
      // The answer is the song as every project sees it: the layer reads it only when it takes the house's text.
      return { ...s, ...(s.layer === "global" ? { body: r.body, version: r.version } : {}), lines };
    }
  }
}

/** Whether the layer has a text of its own over the one above (a layer below where the song starts). */
function hasOwn(s: Song, here: SongLayer): boolean {
  const i = s.lines.findIndex((l) => l.layer === here);
  return i > 0 && !s.lines[i].inherits;
}

/** The text every project reads, for a house song. */
function houseText(s: Song): string {
  return s.lines.find((l) => l.layer === "global")?.versions.find((v) => !v.inherit)?.body ?? "";
}

/** The house's own songs are named in the owner's language; a song somebody wrote keeps the name they gave it. */
const named = (songs: Song[]) =>
  songs.map((s) => {
    const key = `song.${s.reference}`;
    const name = s.origin === "seed" ? tx(key) : key;
    return name === key ? s : { ...s, name };
  });

/**
 * The library as `at` reads it, read only while `enabled`. It comes with every version's text: while live updates
 * are on, the "songs" event says when it changed, so another view or coming back reads the cached one instead of
 * fetching it again.
 */
export function useSongs(at: SongAt, enabled = true) {
  const live = useLive((l) => l.connected);
  return useQuery({
    queryKey: songsKey(at),
    queryFn: () => (at.task === undefined ? api.projectSongs(at.project) : api.projectSongs(at.project, at.task)),
    enabled,
    select: named,
    ...(live ? { staleTime: Infinity } : {}),
  });
}

/** The department's songs, as the project sees them, and the form that adds one. */
export function Songs({ project, department, name, custom }: { project: number; department: string; name: string; custom: boolean }) {
  const q = useSongs({ project });
  const [open, toggle] = useOpenSet<number>();
  const [adding, setAdding] = useState(false);
  const [backToAdd, setBackToAdd] = useState(false);
  const addButton = useRef<HTMLButtonElement>(null);
  const heading = useId();
  useEffect(() => {
    if (backToAdd && !adding) {
      addButton.current?.focus({ preventScroll: true });
      setBackToAdd(false);
    }
  }, [backToAdd, adding]);
  const songs = (q.data ?? []).filter((s) => s.department === department);
  const closeAdd = () => {
    setAdding(false);
    setBackToAdd(true);
  };
  return (
    <section className="songs" aria-labelledby={heading}>
      <h4 id={heading}>{t("songs.title")}</h4>
      {q.isError ? (
        <p className="small why">{t("songs.err.load")}</p>
      ) : (
        q.isSuccess &&
        (songs.length === 0 ? (
          <p className="small faint">{t("songs.empty")}</p>
        ) : (
          <ul className="songs-list">
            {songs.map((s) => (
              <SongItem key={s.id} song={s} project={project} open={open.has(s.id)} toggle={() => toggle(s.id)} />
            ))}
          </ul>
        ))
      )}
      {adding ? (
        <AddSong project={project} department={department} name={name} custom={custom} close={closeAdd} />
      ) : (
        q.isSuccess && (
          <button ref={addButton} className="small ghost songs-add" onClick={() => setAdding(true)}>
            <Icon name="plus" size={15} /> {t("songs.add")}
          </button>
        )
      )}
    </section>
  );
}

function SongItem({ song: s, project, open, toggle }: { song: Song; project: number; open: boolean; toggle: () => void }) {
  const details = useId();
  const note = rowNote(s);
  return (
    <li className={`song${s.vetoed ? " vetoed" : ""}${open ? " open" : ""}`} data-song={s.reference}>
      <button className="song-row" aria-expanded={open} aria-controls={open ? details : undefined} onClick={toggle}>
        <span className="song-names">
          <span className="song-name">{s.name}</span>
          {note && <span className="small faint">{note}</span>}
        </span>
        <Icon name="down" size={16} />
      </button>
      {open && <SongDetails id={details} song={s} at={{ project }} />}
    </li>
  );
}

/** The buttons focus goes back to once an act is done or a form is closed: the edit button of `at`'s layer or of
 * every project's, and the veto. */
type Spot = "editHere" | "editGlobal" | "veto";

/** The edit button for a layer: where focus goes back once its form is saved or closed. */
const spotFor = (global: boolean): Spot => (global ? "editGlobal" : "editHere");

/**
 * Why a vetoed song does not reach the starlings, as the layer `here` reads it. On a started order (`frozen`) the
 * veto is the library as it is now: an order's own veto came before it started, a project's may have come later and
 * holds for a run to come.
 */
function vetoedHint(s: Song, here: SongLayer, frozen: boolean): string | null {
  if (!s.vetoed) return null;
  if (here === "project") return t("songs.vetoedHint");
  if (s.vetoed === "order") return frozen ? t("songs.vetoedHint.orderStarted") : t("songs.vetoedHint.order");
  return frozen ? t("songs.vetoedHint.fromProjectNow") : t("songs.vetoedHint.fromProject");
}

/**
 * A song's text, where it comes from and its versions by layer, as `at` reads it, with what the owner may do there:
 * write a version for that layer (or, for a project, for every project), take the layer back to the text above, and
 * veto the song there or lift that veto. `frozen` shows it read-only, with the version it had since that moment
 * (milliseconds; null for the one it uses now): a work order that has started already got its songs.
 */
export function SongDetails({ id, song: s, at, frozen }: { id: string; song: Song; at: SongAt; frozen?: { since: number | null } }) {
  const client = useQueryClient();
  const here = layerOf(at);
  const [editing, setEditing] = useState<"here" | "global" | null>(null);
  const [history, setHistory] = useState(false);
  const [back, setBack] = useState<Spot | null>(null);
  const spots = useRef<Partial<Record<Spot, HTMLButtonElement | null>>>({});
  useEffect(() => {
    if (back && !editing) {
      spots.current[back]?.focus({ preventScroll: true });
      setBack(null);
    }
  }, [back, editing]);
  // The answer to a write goes in place at once, lines included, so the song shows its new state, nothing moves and
  // nothing is fetched again: the core's "songs" event refreshes the rest. A list that changed meanwhile (that event
  // came first) is already the newer one.
  const put = (r: ResolvedSong, a: Act, before: Song["lines"]) =>
    client.setQueryData<Song[]>(songsKey(at), (old) => old?.map((x) => (x.id === r.id && x.lines === before ? written(x, r, a, here) : x)));
  const act = useMutation({
    onMutate: () => ({ before: s.lines }),
    mutationFn: (a: Act): Promise<ResolvedSong> => {
      switch (a.kind) {
        case "version":
          return api.songVersion(s.id, a.global ? null : at, a.body, a.note);
        case "inherit":
          return api.inheritSong(s.id, at);
        case "veto":
          return api.vetoSong(s.id, at, a.vetoed);
      }
    },
    onSuccess: (r, a, c) => {
      put(r, a, c.before);
      setEditing(null);
      setBack(a.kind === "veto" ? "veto" : spotFor(a.kind === "version" && a.global));
    },
    // Without live updates no event comes, and after a failure the list may be behind: fetch it here then. A change
    // for every project reaches every project's list. Not awaited, so the act is done as soon as the core answers.
    onSettled: (_r, e, a) => {
      if (e || !useLive.getState().connected) {
        void client.invalidateQueries({ queryKey: a.kind === "version" && a.global ? ["songs"] : songsKey(at) });
      }
    },
  });
  // A second press while the core answers does nothing; the buttons stay enabled so focus never falls off them.
  const run = (a: Act) => {
    if (!act.isPending) act.mutate(a);
  };
  const edit = (layer: "here" | "global") => {
    act.reset();
    setEditing(layer);
  };
  const cancel = () => {
    act.reset();
    setEditing(null);
    setBack(spotFor(editing === "global"));
  };
  const shown = frozen ? versionAt(s, frozen.since) : currentVersion(s);
  const order = here === "order";
  // A veto from the layer above is lifted there: a work order can only lift its own.
  const vetoHere = s.vetoed === null || s.vetoed === here;
  const vetoed = vetoedHint(s, here, frozen !== undefined);
  return (
    <div id={id} className="song-details">
      <p className="small muted song-source">
        {shown ? fmt(`songs.current.${shown.layer}`, { n: shown.version }) : fmt(`songs.current.${s.layer}`, { n: s.version })}
        {shown && `, ${tx(`songs.by.${shown.author}`)}`}.
      </p>
      {vetoed && <p className="small muted">{vetoed}</p>}
      {frozen ? (
        <pre className="song-text">{shown?.body ?? s.body}</pre>
      ) : editing ? (
        <VersionForm
          song={s}
          layer={editing === "global" ? "global" : here}
          pending={act.isPending}
          error={act.isError ? songError(act.error, here) : null}
          save={(body, note) => run({ kind: "version", global: editing === "global", body, note })}
          cancel={cancel}
        />
      ) : (
        <>
          <pre className="song-text">{s.body}</pre>
          <div className="actions song-actions">
            <button ref={(b) => void (spots.current.editHere = b)} className="small" onClick={() => edit("here")}>
              <Icon name="edit" size={15} /> {order ? t("songs.editOrder") : t("songs.editProject")}
            </button>
            {!order && !s.custom && (
              <button ref={(b) => void (spots.current.editGlobal = b)} className="small" onClick={() => edit("global")}>
                {t("songs.editGlobal")}
              </button>
            )}
            {hasOwn(s, here) && (
              <button
                className="small"
                title={order ? t("songs.inheritHint.order") : t("songs.inheritHint")}
                aria-disabled={act.isPending}
                onClick={() => run({ kind: "inherit" })}
              >
                {order ? t("songs.inherit.order") : t("songs.inherit")}
              </button>
            )}
            {vetoHere && (
              <button
                ref={(b) => void (spots.current.veto = b)}
                className={`small${s.vetoed ? "" : " danger"}`}
                aria-disabled={act.isPending}
                onClick={() => run({ kind: "veto", vetoed: !s.vetoed })}
              >
                {s.vetoed ? t("songs.lift") : order ? t("songs.veto.order") : t("songs.veto")}
              </button>
            )}
          </div>
          {act.isError && (
            <p className="why small" role="alert">
              {songError(act.error, here)}
            </p>
          )}
        </>
      )}
      <button
        className="link small song-history-open"
        aria-expanded={history}
        aria-controls={history ? `${id}-history` : undefined}
        onClick={() => setHistory((h) => !h)}
      >
        <Icon name="history" size={15} /> {t("songs.versions")}
      </button>
      {history && (
        <div id={`${id}-history`} className="song-history">
          {s.lines.map((l) => (
            <LineView key={l.layer} used={shown} layer={l.layer} inherits={l.inherits} versions={l.versions} />
          ))}
        </div>
      )}
    </div>
  );
}

/** One layer's versions, newest first; any one with a text opens to show it. `used` is the version the text is. */
function LineView({ used, layer, inherits, versions }: { used?: SongVersion; layer: SongLayer; inherits: boolean; versions: SongVersion[] }) {
  return (
    <section className="song-line">
      <h5>{tx(`songs.layer.${layer}`)}</h5>
      {inherits && <p className="small faint">{layer === "order" ? t("songs.inheritsOrder") : t("songs.inherits")}</p>}
      {versions.length > 0 && (
        <ul className="song-versions">
          {versions.map((v) => (
            <VersionRow key={v.version} v={v} inUse={used?.layer === layer && used.version === v.version} />
          ))}
        </ul>
      )}
    </section>
  );
}

function VersionRow({ v, inUse }: { v: SongVersion; inUse: boolean }) {
  const [open, setOpen] = useState(false);
  const text = useId();
  const note = v.inherit ? [t("songs.wentBack"), v.note].filter(Boolean).join(" ") : v.note;
  const title = (
    <>
      <span className="song-version-name">
        {fmt("songs.version", { n: v.version })}, <span className="muted">{tx(`songs.by.${v.author}`)}</span>
        {inUse && <span className="chip song-in-use">{t("songs.inUse")}</span>}
      </span>
      {note && <span className="small faint">{note}</span>}
    </>
  );
  // A version that went back to the inherited text has no text of its own to read.
  if (v.inherit) {
    return (
      <li className="song-version">
        <span className="song-names song-version-plain">{title}</span>
      </li>
    );
  }
  return (
    <li className={`song-version${open ? " open" : ""}`}>
      <button className="song-version-row" aria-expanded={open} aria-controls={open ? text : undefined} onClick={() => setOpen((o) => !o)}>
        <span className="song-names">{title}</span>
        <Icon name="down" size={15} />
      </button>
      {open && (
        <pre id={text} className="song-text">
          {v.body}
        </pre>
      )}
    </li>
  );
}

/** A new version of the text for `layer`: every project's, a project's or a work order's, with an optional note. */
function VersionForm(props: {
  song: Song;
  layer: SongLayer;
  pending: boolean;
  error: string | null;
  save: (body: string, note: string) => void;
  cancel: () => void;
}) {
  const { song: s, layer } = props;
  const [body, setBody] = useState(() => (layer === "global" ? houseText(s) : s.body));
  const [note, setNote] = useState("");
  const words =
    layer === "global"
      ? { hint: hasOwn(s, "project") ? t("songs.globalHint.own") : t("songs.globalHint"), form: t("songs.newGlobal"), save: t("songs.saveGlobal") }
      : layer === "order"
        ? { hint: t("songs.orderHint"), form: t("songs.newOrder"), save: t("songs.saveOrder") }
        : { hint: s.custom ? t("songs.ownHint") : t("songs.projectHint"), form: t("songs.newProject"), save: t("songs.saveProject") };
  return (
    <form
      className="song-edit"
      aria-label={words.form}
      onSubmit={(e) => {
        e.preventDefault();
        props.save(body.trim(), note.trim());
      }}
    >
      <p className="small muted">{words.hint}</p>
      <label>
        {t("songs.text")}
        <textarea value={body} onChange={(e) => setBody(e.target.value)} rows={8} maxLength={BODY_MAX} required autoFocus />
      </label>
      <label>
        {t("songs.noteField")}
        <input value={note} onChange={(e) => setNote(e.target.value)} maxLength={NOTE_MAX} />
      </label>
      {props.error && (
        <p className="why small" role="alert">
          {props.error}
        </p>
      )}
      <div className="actions">
        <button type="button" className="ghost small" onClick={props.cancel}>
          {t("songs.cancel")}
        </button>
        <button type="submit" className="primary small" disabled={!body.trim()} aria-disabled={props.pending}>
          {words.save}
        </button>
      </div>
    </form>
  );
}

/** A new song for the department: the project's own, or the house's for every project (a house department only). */
function AddSong({ project, department, name, custom, close }: { project: number; department: string; name: string; custom: boolean; close: () => void }) {
  const client = useQueryClient();
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [global, setGlobal] = useState(false);
  const scope = useId();
  const forAll = global && !custom;
  const add = useMutation({
    mutationFn: (s: NewSong) => (forAll ? api.addHouseSong(s) : api.addProjectSong(project, s)),
    onSuccess: () => {
      client.invalidateQueries({ queryKey: forAll ? ["songs"] : ["songs", project] });
      close();
    },
  });
  return (
    <form
      className="song-edit songs-new"
      aria-label={fmt("songs.addTo", { name })}
      onSubmit={(e) => {
        e.preventDefault();
        if (!add.isPending) add.mutate({ department, name: title.trim(), body: body.trim() });
      }}
    >
      <label>
        {t("songs.name")}
        <input value={title} onChange={(e) => setTitle(e.target.value)} maxLength={NAME_MAX} required autoFocus />
      </label>
      <label>
        {t("songs.text")}
        <textarea value={body} onChange={(e) => setBody(e.target.value)} rows={6} maxLength={BODY_MAX} required />
      </label>
      {!custom && (
        <fieldset className="song-scope">
          <legend>{t("songs.for")}</legend>
          <label>
            <input type="radio" name={scope} checked={!global} onChange={() => setGlobal(false)} /> {t("songs.for.project")}
          </label>
          <label>
            <input type="radio" name={scope} checked={global} onChange={() => setGlobal(true)} /> {t("songs.for.global")}
          </label>
        </fieldset>
      )}
      {add.isError && (
        <p className="why small" role="alert">
          {songError(add.error)}
        </p>
      )}
      <div className="actions">
        <button type="button" className="ghost small" onClick={close}>
          {t("songs.cancel")}
        </button>
        <button type="submit" className="primary small" disabled={!title.trim() || !body.trim()} aria-disabled={add.isPending}>
          {t("songs.addSend")}
        </button>
      </div>
    </form>
  );
}

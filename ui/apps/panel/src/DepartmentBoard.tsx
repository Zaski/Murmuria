// What the department heads ask of each other and hand over, grouped by request. Read only: the heads move the work,
// the owner just sees it. Each ask is a row with its deliveries nested under it; a whole row opens its details.
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useId, useMemo, useRef, useState } from "react";
import { api, type BoardParty, type BoardPiece, type BoardPost } from "./api";
import { t, tx } from "./i18n";
import { Icon } from "./icons";
import { Prose } from "./prose";

/** The posts of one request: its asks, each with the deliveries that answer it, and the deliveries with no ask. */
export type Group = { request: number | null; asks: { ask: BoardPost; deliveries: BoardPost[] }[]; loose: BoardPost[]; latest: number };

/** A department's name in the owner's language: the house's by key, a project's own as it was written. */
function partyName(p: BoardParty): string {
  const house = tx(`dept.${p.key}`);
  return house === `dept.${p.key}` ? p.name : house;
}

/**
 * The posts grouped by request, the group with the newest post first; inside a group the posts keep the order they
 * were made in. A delivery whose ask is not in the list (older than what the core sends) stands on its own row.
 */
export function group(posts: BoardPost[]): Group[] {
  const byRequest = new Map<number | null, BoardPost[]>();
  for (const p of [...posts].sort((a, b) => a.id - b.id)) byRequest.set(p.request, [...(byRequest.get(p.request) ?? []), p]);
  const groups: Group[] = [];
  for (const [request, all] of byRequest) {
    const asks = all.filter((p) => p.kind === "ask");
    const ids = new Set(asks.map((a) => a.id));
    groups.push({
      request,
      asks: asks.map((ask) => ({ ask, deliveries: all.filter((p) => p.kind === "delivery" && p.reply_to === ask.id) })),
      loose: all.filter((p) => p.kind === "delivery" && (p.reply_to === null || !ids.has(p.reply_to))),
      latest: all[all.length - 1].id,
    });
  }
  return groups.sort((a, b) => b.latest - a.latest);
}

const keyOf = (g: Group) => g.request ?? 0;

export function DepartmentBoard({ id }: { id: number }) {
  const q = useQuery({ queryKey: ["board", id], queryFn: () => api.getBoard(id) });
  const [open, setOpen] = useState<Set<number>>(new Set());
  // Once a group is on screen it keeps its place: a new post in an older request must not move the list under the
  // reader. Only requests that were not there yet go on top.
  const placed = useRef<number[]>([]);
  const groups = useMemo(() => {
    const fresh = group(q.data?.posts ?? []);
    const known = new Set(placed.current);
    placed.current = [...fresh.filter((g) => !known.has(keyOf(g))).map(keyOf), ...placed.current.filter((k) => fresh.some((g) => keyOf(g) === k))];
    return placed.current.map((k) => fresh.find((g) => keyOf(g) === k)!);
  }, [q.data]);
  const toggle = (post: number) =>
    setOpen((o) => {
      const n = new Set(o);
      if (n.has(post)) n.delete(post);
      else n.add(post);
      return n;
    });
  const title = useId();
  return (
    <section className="deptboard" aria-labelledby={title}>
      <header className="deptboard-head">
        <h3 id={title}>{t("deptboard.title")}</h3>
        <p className="hint">{t("deptboard.intro")}</p>
      </header>
      {q.isError ? (
        <p className="empty-line">{t("deptboard.err")}</p>
      ) : q.isSuccess && groups.length === 0 ? (
        <p className="empty-line">{t("deptboard.empty")}</p>
      ) : (
        groups.map((g) => (
          <div key={keyOf(g)} className="deptboard-group" data-request={g.request ?? undefined}>
            {g.request !== null ? (
              <Link className="deptboard-request" to="/p/$projectId/requests/$number" params={{ projectId: String(id), number: String(g.request) }}>
                R-{g.request}
              </Link>
            ) : (
              <span className="deptboard-request faint">{t("deptboard.noRequest")}</span>
            )}
            <ul className="deptboard-rows">
              {g.asks.map(({ ask, deliveries }) => (
                <li key={ask.id} className="deptboard-item">
                  <PostRow post={ask} project={id} open={open.has(ask.id)} toggle={() => toggle(ask.id)} />
                  {deliveries.length > 0 && (
                    <ul className="deptboard-rows deptboard-nested" aria-label={t("deptboard.deliveries")}>
                      {deliveries.map((d) => (
                        <li key={d.id} className="deptboard-item">
                          <PostRow post={d} project={id} open={open.has(d.id)} toggle={() => toggle(d.id)} />
                        </li>
                      ))}
                    </ul>
                  )}
                </li>
              ))}
              {g.loose.map((d) => (
                <li key={d.id} className="deptboard-item">
                  <PostRow post={d} project={id} open={open.has(d.id)} toggle={() => toggle(d.id)} />
                </li>
              ))}
            </ul>
          </div>
        ))
      )}
    </section>
  );
}

/** «Bit (Ingeniería)»: the head, then the department. */
function Party({ p }: { p: BoardParty }) {
  return (
    <>
      <strong>{p.head}</strong> <span className="muted">({partyName(p)})</span>
    </>
  );
}

/** A piece as a link to its card in the tasks tab. */
function PieceLink({ project, label, piece }: { project: number; label: string; piece: BoardPiece }) {
  return (
    <p className="small deptboard-piece">
      <span className="muted">{label}</span>{" "}
      <Link to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "board" }} search={{ task: piece.id }}>
        {piece.title}
      </Link>
    </p>
  );
}

function PostRow({ post, project, open, toggle }: { post: BoardPost; project: number; open: boolean; toggle: () => void }) {
  const details = useId();
  const ask = post.kind === "ask";
  return (
    <div className={`deptboard-post${open ? " open" : ""}`} data-kind={post.kind}>
      <button className="deptboard-open" aria-expanded={open} aria-controls={details} onClick={toggle}>
        <span className="deptboard-line">
          <span className="deptboard-who">
            <Party p={post.from} /> {ask ? t("deptboard.asks") : t("deptboard.delivers")} <Party p={post.to} />
          </span>
          <span className="deptboard-title">{post.title}</span>
        </span>
        {ask && post.for_piece && <span className="chip">{tx(`deptboard.piece.${post.for_piece.state}`)}</span>}
        <Icon name="down" size={16} />
      </button>
      <div id={details} className="deptboard-details" hidden={!open}>
        {open && (
          <>
            {post.body.trim() && <Prose text={post.body} />}
            {post.done_when.trim() && (
              <p className="small">
                <span className="muted">{t("task.doneWhen")}</span> {post.done_when}
              </p>
            )}
            {post.from_piece && <PieceLink project={project} label={t("deptboard.fromPiece")} piece={post.from_piece} />}
            {post.for_piece && <PieceLink project={project} label={t("deptboard.forPiece")} piece={post.for_piece} />}
          </>
        )}
      </div>
    </div>
  );
}

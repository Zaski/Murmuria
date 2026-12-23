// A task an agent's question stops waits for a decision: the board says which one, and the decision says which
// tasks it holds back. The board never asks or takes answers; the owner answers in Decisions.

import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { api, type BlockedTask, type Decision, type Task } from "./api";
import { fmt } from "./i18n";
import { Icon } from "./icons";

/** The decision a task waits for, following later rounds to the newest, or undefined when it waits for none. */
export function waitedDecision(task: Pick<Task, "state" | "blocked_by_decision">, all: Decision[]): Decision | undefined {
  if (task.state !== "blocked" || task.blocked_by_decision === null) return undefined;
  let d = all.find((x) => x.id === task.blocked_by_decision);
  while (d?.superseded) d = all.find((x) => x.previous_id === d!.id) ?? d;
  return d;
}

/** Why a task is blocked, in words: «Waiting for decision #N “title”». */
export function waitingText(task: Pick<Task, "blocked_by_decision">, d: Decision | undefined): string {
  return fmt("board.waitingDecision", { id: d?.id ?? task.blocked_by_decision ?? "", title: d?.title ?? "…" });
}

/** On a task card: the decision it waits for, as a link to it. Nothing for a task that waits for none. */
export function WaitingFor({ task }: { task: Task }) {
  const q = useQuery({
    queryKey: ["decisions", task.project_id],
    queryFn: () => api.decisions(task.project_id),
    enabled: task.state === "blocked" && task.blocked_by_decision !== null,
  });
  if (task.state !== "blocked" || task.blocked_by_decision === null) return null;
  const d = waitedDecision(task, q.data ?? []);
  return (
    <span className="why waiting-decision">
      <Link
        to="/p/$projectId/decisions/$decisionId"
        params={{ projectId: String(task.project_id), decisionId: String(d?.id ?? task.blocked_by_decision) }}
        className="link-btn"
      >
        {waitingText(task, d)} <Icon name="arrow" size={15} />
      </Link>
    </span>
  );
}

/** On a decision: the tasks it holds back, each a link to the board. */
export function BlocksTasks({ project, blocks }: { project: number; blocks: BlockedTask[] }) {
  if (blocks.length === 0) return null;
  return (
    <ul className="blocks-tasks">
      {blocks.map((b) => (
        <li key={b.task_id}>
          <Link to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "board" }} className="link-btn">
            <Icon name="pause" size={15} /> {fmt("decisions.blocksTask", { id: b.task_id, title: b.title })}
          </Link>
        </li>
      ))}
    </ul>
  );
}

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardPost } from "./api";
import { t, tx } from "./i18n";

const { api } = vi.hoisted(() => ({ api: { getBoard: vi.fn() } }));
vi.mock("./api", () => ({ api }));
vi.mock("@tanstack/react-router", () => ({
  Link: (p: { to: string; params: Record<string, string>; search?: { task?: number }; className?: string; children: ReactNode }) => (
    <a
      href={p.to.replace("$projectId", p.params.projectId).replace("$number", p.params.number).replace("$tab", p.params.tab) + (p.search?.task ? `?task=${p.search.task}` : "")}
      className={p.className}
    >
      {p.children}
    </a>
  ),
}));

import { DepartmentBoard, group } from "./DepartmentBoard";

const party = (key: string, head: string) => ({ key, name: key, head });
const BIT = party("engineering", "Bit");
const CLIC = party("uiux", "Clic");
const PLUMA = party("content", "Pluma");
const label = (p: { key: string; head: string }) => `${p.head} (${tx(`dept.${p.key}`)})`;

const piece = (id: number, title: string, state: "todo" | "working" | "done" = "todo") => ({ id, title, state });

const post = (over: Partial<BoardPost> & Pick<BoardPost, "id" | "kind" | "from" | "to" | "title">): BoardPost => ({
  body: "",
  done_when: "",
  from_piece: null,
  for_piece: null,
  reply_to: null,
  request: null,
  created_at: 1_000 + over.id,
  ...over,
});

/** R-7: Bit asks Clic (who delivers) and asks Pluma. R-9, newer: Bit asks Clic, and Pluma hands a piece over unasked. */
const POSTS: BoardPost[] = [
  post({
    id: 1,
    kind: "ask",
    from: BIT,
    to: CLIC,
    title: "Review the form flow",
    body: "Check the **signup** form.\n\n- labels\n- errors",
    done_when: "The flow has no dead ends",
    from_piece: piece(11, "Build the signup form"),
    for_piece: piece(21, "Review the signup flow", "working"),
    request: 7,
  }),
  post({
    id: 2,
    kind: "delivery",
    from: CLIC,
    to: BIT,
    title: "Flow reviewed",
    body: "Two dead ends fixed.",
    from_piece: piece(21, "Review the signup flow", "done"),
    for_piece: piece(11, "Build the signup form"),
    reply_to: 1,
    request: 7,
  }),
  post({ id: 3, kind: "ask", from: BIT, to: PLUMA, title: "Write the error texts", for_piece: piece(22, "Error texts"), request: 7 }),
  post({ id: 4, kind: "ask", from: BIT, to: CLIC, title: "Check the colours", for_piece: piece(23, "Colour check", "done"), request: 9 }),
  post({
    id: 5,
    kind: "delivery",
    from: PLUMA,
    to: BIT,
    title: "Texts for the footer",
    body: "Done.",
    from_piece: piece(24, "Footer texts", "done"),
    for_piece: piece(12, "Build the footer"),
    request: 9,
  }),
];

let client: QueryClient;
function show() {
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <DepartmentBoard id={3} />
    </QueryClientProvider>,
  );
}

const groups = (c: HTMLElement) => [...c.querySelectorAll<HTMLElement>(".deptboard-group")];
const rowOf = (c: HTMLElement, text: string) =>
  within(c).getAllByRole("button").find((b) => b.textContent?.includes(text))!;

beforeEach(() => {
  // The core sends the newest first.
  api.getBoard.mockResolvedValue({ posts: [...POSTS].reverse() });
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("the department board", () => {
  it("groups the posts by request, the one with the newest post first, each linking to its request", async () => {
    const { container } = show();
    await waitFor(() => expect(groups(container)).toHaveLength(2));
    expect(api.getBoard).toHaveBeenCalledWith(3);
    const links = groups(container).map((g) => g.querySelector("a.deptboard-request")!);
    expect(links.map((a) => a.textContent)).toEqual(["R-9", "R-7"]);
    expect(links.map((a) => a.getAttribute("href"))).toEqual(["/p/3/requests/9", "/p/3/requests/7"]);
    expect(within(groups(container)[1]).getAllByRole("button")).toHaveLength(3);
    expect(within(groups(container)[0]).getAllByRole("button")).toHaveLength(2);
  });

  it("makes each ask a row with who asks whom, its title and the asked piece's state, no uppercase or dots", async () => {
    const { container } = show();
    await waitFor(() => expect(groups(container)).toHaveLength(2));
    const row = rowOf(groups(container)[1], "Review the form flow");
    expect(row.querySelector(".deptboard-who")!.textContent).toBe(`${label(BIT)} ${t("deptboard.asks")} ${label(CLIC)}`);
    expect(row.querySelector(".chip")!.textContent).toBe(t("deptboard.piece.working"));
    expect(rowOf(groups(container)[0], "Check the colours").querySelector(".chip")!.textContent).toBe(t("deptboard.piece.done"));
    expect(container.textContent).not.toContain("·");
  });

  it("nests the deliveries under the ask they answer, and gives an unasked delivery a row of its own", async () => {
    const { container } = show();
    await waitFor(() => expect(groups(container)).toHaveLength(2));
    const r7 = groups(container)[1];
    const ask = rowOf(r7, "Review the form flow").closest("li")!;
    const nested = within(ask).getByRole("list", { name: t("deptboard.deliveries") });
    expect(within(nested).getAllByRole("button")).toHaveLength(1);
    expect(nested.textContent).toContain("Flow reviewed");
    expect(nested.textContent).toContain(t("deptboard.delivers"));
    // The second ask has no deliveries and so no list under it.
    expect(within(rowOf(r7, "Write the error texts").closest("li")!).queryByRole("list")).toBeNull();
    // The footer texts answer nothing: a row of their own in R-9, at the same level as its ask.
    const loose = rowOf(groups(container)[0], "Texts for the footer");
    expect(loose.closest("ul")).toBe(rowOf(groups(container)[0], "Check the colours").closest("ul"));
    expect(loose.querySelector(".deptboard-who")!.textContent).toBe(`${label(PLUMA)} ${t("deptboard.delivers")} ${label(BIT)}`);
    expect(loose.querySelector(".chip")).toBeNull();
  });

  it("names a department once when what it delivers stays in it", async () => {
    api.getBoard.mockResolvedValue({ posts: [post({ id: 9, kind: "delivery", from: BIT, to: BIT, title: "Songs in layers" })] });
    const { container } = show();
    await waitFor(() => expect(groups(container)).toHaveLength(1));
    expect(rowOf(groups(container)[0], "Songs in layers").querySelector(".deptboard-who")!.textContent).toBe(`${label(BIT)} ${t("deptboard.finishes")}`);
  });

  it("opens the details when anywhere on the row is pressed, and closes them on a second press", async () => {
    const { container } = show();
    await waitFor(() => expect(groups(container)).toHaveLength(2));
    const row = rowOf(groups(container)[1], "Review the form flow");
    expect(row.getAttribute("aria-expanded")).toBe("false");
    const details = container.querySelector<HTMLElement>(`#${CSS.escape(row.getAttribute("aria-controls")!)}`)!;
    expect(details.hidden).toBe(true);
    // The title, deep inside the row, is part of the button: pressing it presses the row.
    fireEvent.click(row.querySelector(".deptboard-title")!);
    expect(row.getAttribute("aria-expanded")).toBe("true");
    expect(details.hidden).toBe(false);
    // The body is safe markdown, the condition and the pieces follow.
    expect(details.querySelector("strong")!.textContent).toBe("signup");
    expect(details.querySelectorAll("li")).toHaveLength(2);
    expect(details.textContent).toContain(`${t("task.doneWhen")} The flow has no dead ends`);
    const links = [...details.querySelectorAll("a")];
    expect(links.map((a) => a.textContent)).toEqual(["Build the signup form", "Review the signup flow"]);
    expect(links.map((a) => a.getAttribute("href"))).toEqual(["/p/3/board?task=11", "/p/3/board?task=21"]);
    // Opening one row opens only that row.
    expect(rowOf(groups(container)[1], "Write the error texts").getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(row);
    expect(row.getAttribute("aria-expanded")).toBe("false");
    expect(details.hidden).toBe(true);
  });

  it("shows nothing that changes anything: only the rows are buttons", async () => {
    const { container } = show();
    await waitFor(() => expect(groups(container)).toHaveLength(2));
    for (const b of screen.getAllByRole("button")) expect(b.getAttribute("aria-expanded")).not.toBeNull();
  });

  it("says so when there is nothing between departments", async () => {
    api.getBoard.mockResolvedValue({ posts: [] });
    const { container } = show();
    await waitFor(() => expect(container.textContent).toContain(t("deptboard.empty")));
    expect(screen.queryAllByRole("button")).toHaveLength(0);
    expect(screen.getByRole("heading", { name: t("deptboard.title") })).toBeTruthy();
  });

  it("says so when the board could not be loaded", async () => {
    api.getBoard.mockRejectedValue(new Error("down"));
    const { container } = show();
    await waitFor(() => expect(container.textContent).toContain(t("deptboard.err")));
  });

  it("keeps the order and the open rows when the board refreshes with news", async () => {
    const { container } = show();
    await waitFor(() => expect(groups(container)).toHaveLength(2));
    fireEvent.click(rowOf(groups(container)[1], "Write the error texts"));
    // A new post lands in the older request R-7 (it now has the newest post), and a new request R-12 appears.
    const news = [
      post({ id: 6, kind: "delivery", from: PLUMA, to: BIT, title: "Error texts written", reply_to: 3, request: 7 }),
      post({ id: 7, kind: "ask", from: CLIC, to: BIT, title: "Fix the focus ring", for_piece: piece(30, "Focus ring"), request: 12 }),
    ];
    api.getBoard.mockResolvedValue({ posts: [...POSTS, ...news].reverse() });
    await act(async () => {
      await client.invalidateQueries({ queryKey: ["board", 3] });
    });
    await waitFor(() => expect(groups(container)).toHaveLength(3));
    // The new request goes on top; R-7 stays below R-9 even though its newest post is newer.
    expect(groups(container).map((g) => g.querySelector("a")!.textContent)).toEqual(["R-12", "R-9", "R-7"]);
    expect(rowOf(groups(container)[2], "Write the error texts").getAttribute("aria-expanded")).toBe("true");
    expect(within(groups(container)[2]).getByText("Error texts written")).toBeTruthy();
  });

  it("puts posts with no request in a group of their own, and a delivery whose ask is gone on its own row", () => {
    const g = group([
      post({ id: 8, kind: "delivery", from: CLIC, to: BIT, title: "Orphan", reply_to: 99, request: 5 }),
      post({ id: 9, kind: "ask", from: BIT, to: CLIC, title: "No request here", request: null }),
    ]);
    expect(g.map((x) => x.request)).toEqual([null, 5]);
    expect(g[1].asks).toHaveLength(0);
    expect(g[1].loose.map((p) => p.title)).toEqual(["Orphan"]);
    expect(g[0].asks.map((a) => a.ask.title)).toEqual(["No request here"]);
  });

  it("labels a group with no request instead of an R-number", async () => {
    api.getBoard.mockResolvedValue({ posts: [post({ id: 1, kind: "ask", from: BIT, to: CLIC, title: "Loose ask", request: null })] });
    const { container } = show();
    await waitFor(() => expect(groups(container)).toHaveLength(1));
    expect(groups(container)[0].querySelector("a")).toBeNull();
    expect(groups(container)[0].textContent).toContain(t("deptboard.noRequest"));
  });
});

describe("the department board in both languages", () => {
  afterEach(() => {
    localStorage.removeItem("murmuria.lang");
    vi.resetModules();
  });

  it.each([
    ["es", "Lo que se piden", "pide a", "entrega a", "Ingeniería", "En marcha"],
    ["en", "What they ask each other", "asks", "delivers to", "Engineering", "In progress"],
  ] as const)("speaks %s", async (l, title, asks, delivers, engineering, working) => {
    localStorage.setItem("murmuria.lang", l);
    vi.resetModules();
    const { DepartmentBoard: Board } = await import("./DepartmentBoard");
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const { container } = render(
      <QueryClientProvider client={client}>
        <Board id={3} />
      </QueryClientProvider>,
    );
    expect(screen.getByRole("heading", { name: title })).toBeTruthy();
    await waitFor(() => expect(container.querySelectorAll(".deptboard-group")).toHaveLength(2));
    const who = [...container.querySelectorAll(".deptboard-who")].map((w) => w.textContent);
    expect(who).toContain(`Bit (${engineering}) ${asks} Clic (UI/UX)`);
    expect(who).toContain(`Pluma (${l === "es" ? "Comunicación" : "Communication"}) ${delivers} Bit (${engineering})`);
    expect(container.textContent).toContain(working);
    expect(container.textContent).not.toContain("deptboard.");
  });
});

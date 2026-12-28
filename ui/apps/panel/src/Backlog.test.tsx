import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BacklogComment, BacklogEntry } from "./api";
import { fmt, t } from "./i18n";

const { api, navigate } = vi.hoisted(() => ({
  api: {
    backlog: vi.fn(),
    backlogComments: vi.fn(),
    addBacklogComment: vi.fn(),
    updateBacklog: vi.fn(),
    addBacklog: vi.fn(),
    decideBacklog: vi.fn(),
  },
  navigate: vi.fn(),
}));
vi.mock("./api", () => ({ api }));
vi.mock("@tanstack/react-router", () => ({
  useNavigate: () => navigate,
  Link: ({ params, className, children }: { params: Record<string, string>; className: string; children: ReactNode }) => (
    <a href={`/p/${params.projectId}/decisions/${params.decisionId}`} className={className}>
      {children}
    </a>
  ),
}));

import { Backlog } from "./Backlog";

const entry = (id: number, state: BacklogEntry["state"], over: Partial<BacklogEntry> = {}): BacklogEntry => ({
  id,
  project_id: 1,
  audience: "owner",
  department: "engineering",
  kind: "idea",
  title: `Entry ${id}`,
  details: "",
  state,
  trigger_note: "",
  author: "lead",
  created_at: 1,
  updated_at: 1,
  open_decision_id: null,
  last_decision_id: null,
  ...over,
});

function show() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <Backlog id={1} />
    </QueryClientProvider>,
  );
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

/** An entry shows what it is about and what can be done once it is pressed. */
const openEntry = async (title: string) => fireEvent.click(await screen.findByRole("button", { name: new RegExp(escape(title)), expanded: false }));

describe("backlog comments in the panel", () => {
  it("adds a comment to an entry and shows it after the earlier ones, without touching its state", async () => {
    const stored: BacklogComment[] = [
      { id: 2, backlog_id: 7, body: "Second", author: "user", created_at: Date.now() - 1000 },
      { id: 1, backlog_id: 7, body: "First", author: "lead", created_at: Date.now() - 5000 },
    ];
    api.backlog.mockResolvedValue([entry(7, "proposed")]);
    api.backlogComments.mockImplementation(async () => [...stored]);
    api.addBacklogComment.mockImplementation(async (id: number, body: string) => {
      const c = { id: 3, backlog_id: id, body, author: "user", created_at: Date.now() };
      stored.push(c);
      return c;
    });
    show();
    await openEntry("Entry 7");
    const toggle = await screen.findByRole("button", { name: new RegExp(escape(fmt("backlog.comments", { n: 2 }))) });
    fireEvent.click(toggle);
    const items = () =>
      within(screen.getByRole("list"))
        .getAllByRole("listitem")
        .map((li) => li.querySelector("p")?.textContent);
    expect(items()).toEqual(["First", "Second"]);

    const field = screen.getByLabelText(t("backlog.commentPlaceholder"));
    const send = screen.getByRole("button", { name: t("backlog.commentAdd") });
    fireEvent.change(field, { target: { value: "   " } });
    expect(send).toHaveProperty("disabled", true);
    fireEvent.change(field, { target: { value: "  Third  " } });
    fireEvent.click(send);

    await waitFor(() => expect(items()).toEqual(["First", "Second", "Third"]));
    expect(api.addBacklogComment).toHaveBeenCalledWith(7, "Third");
    expect(api.updateBacklog).not.toHaveBeenCalled();
    expect(screen.getByText(t("backlog.state.proposed"))).toBeTruthy();
    expect((field as HTMLTextAreaElement).value).toBe("");
  });

  it("lets closed entries take comments too", async () => {
    api.backlog.mockResolvedValue([entry(8, "dropped")]);
    api.backlogComments.mockResolvedValue([]);
    api.addBacklogComment.mockResolvedValue({ id: 1, backlog_id: 8, body: "Why", author: "user", created_at: 0 });
    show();
    fireEvent.click(await screen.findByRole("checkbox"));
    await openEntry("Entry 8");
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(escape(fmt("backlog.comments", { n: 0 }))) }));
    expect(screen.getByText(t("backlog.commentsNone"))).toBeTruthy();
    fireEvent.change(screen.getByLabelText(t("backlog.commentPlaceholder")), { target: { value: "Why" } });
    fireEvent.click(screen.getByRole("button", { name: t("backlog.commentAdd") }));
    await waitFor(() => expect(api.addBacklogComment).toHaveBeenCalledWith(8, "Why"));
    expect(api.updateBacklog).not.toHaveBeenCalled();
  });
});

describe("deciding a proposed entry in the panel", () => {
  const buttons = () => screen.getAllByRole("button").map((b) => b.textContent?.trim());

  it("offers a decision instead of accepting or dropping it, and goes to that decision", async () => {
    api.backlog.mockResolvedValue([entry(7, "proposed", { kind: "bug", title: "Slow board" })]);
    api.backlogComments.mockResolvedValue([]);
    api.decideBacklog.mockResolvedValue({ id: 42, project_id: 1 });
    show();
    await openEntry("Slow board");
    const decide = await screen.findByRole("button", { name: t("backlog.decide") });
    expect(buttons()).not.toContain(t("backlog.drop"));
    expect(buttons()).not.toContain(t("backlog.markDone"));
    fireEvent.click(decide);
    await waitFor(() => expect(navigate).toHaveBeenCalled());
    const [id, body] = api.decideBacklog.mock.calls[0];
    expect(id).toBe(7);
    expect(body.title).toContain("Slow board");
    expect(body.options.map((o: { effect: string }) => o.effect)).toEqual(["planned", "", "dropped"]);
    expect(body.options[0].recommended).toBe(true);
    expect(body.labels.kind).toBe(t("backlog.kind.bug"));
    expect(navigate).toHaveBeenCalledWith({
      to: "/p/$projectId/decisions/$decisionId",
      params: { projectId: "1", decisionId: "42" },
    });
    expect(api.updateBacklog).not.toHaveBeenCalled();
  });

  it("shows an open decision as a link to it, and no second one", async () => {
    api.backlog.mockResolvedValue([entry(7, "proposed", { open_decision_id: 42 })]);
    api.backlogComments.mockResolvedValue([]);
    show();
    await openEntry("Entry 7");
    const link = await screen.findByRole("link", { name: new RegExp(escape(t("backlog.openDecision"))) });
    expect(link.getAttribute("href")).toBe("/p/1/decisions/42");
    expect(screen.queryByRole("button", { name: t("backlog.decide") })).toBeNull();
  });

  it("keeps the usual buttons for a decided entry, with the decision as its record", async () => {
    api.backlog.mockResolvedValue([entry(7, "planned", { last_decision_id: 42 })]);
    api.backlogComments.mockResolvedValue([]);
    show();
    await openEntry("Entry 7");
    const link = await screen.findByRole("link", { name: t("backlog.seeDecision") });
    expect(link.getAttribute("href")).toBe("/p/1/decisions/42");
    expect(buttons()).toEqual(expect.arrayContaining([t("backlog.markDone"), t("backlog.drop")]));
    expect(screen.queryByRole("button", { name: t("backlog.decide") })).toBeNull();
  });
});

function escape(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

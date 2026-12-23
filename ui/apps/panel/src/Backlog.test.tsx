import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BacklogComment, BacklogEntry } from "./api";
import { fmt, t } from "./i18n";

const { api } = vi.hoisted(() => ({
  api: {
    backlog: vi.fn(),
    backlogComments: vi.fn(),
    addBacklogComment: vi.fn(),
    updateBacklog: vi.fn(),
    addBacklog: vi.fn(),
  },
}));
vi.mock("./api", () => ({ api }));

import { Backlog } from "./Backlog";

const entry = (id: number, state: BacklogEntry["state"]): BacklogEntry => ({
  id,
  project_id: 1,
  kind: "idea",
  title: `Entry ${id}`,
  details: "",
  state,
  trigger_note: "",
  author: "lead",
  created_at: 1,
  updated_at: 1,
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
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(escape(fmt("backlog.comments", { n: 0 }))) }));
    expect(screen.getByText(t("backlog.commentsNone"))).toBeTruthy();
    fireEvent.change(screen.getByLabelText(t("backlog.commentPlaceholder")), { target: { value: "Why" } });
    fireEvent.click(screen.getByRole("button", { name: t("backlog.commentAdd") }));
    await waitFor(() => expect(api.addBacklogComment).toHaveBeenCalledWith(8, "Why"));
    expect(api.updateBacklog).not.toHaveBeenCalled();
  });
});

function escape(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api, type RequestPoint, type RequestSummary, type RequestView } from "./api";
import { keysIn, t, txIn } from "./i18n";
import { Receipt, ReplyReceipt } from "./Receipt";
import { receiptCount } from "./receiptText";

const ORIGINAL =
  "Oye, quería que la web de la panadería tuviera tienda, pero nada complicado, que mi madre la tiene que poder llevar, y que salgan primero las tartas de temporada… ah, y en catalán también.";

const summary = (over: Partial<RequestSummary> = {}): RequestSummary => ({
  id: 7,
  number: 14,
  code: "R-14",
  title: "bakery site: online shop",
  owner_title: "Tienda en la web de la panadería",
  state: "received",
  message_id: 41,
  points: 5,
  linked: 5,
  open: 1,
  created_at: 0,
  direction: null,
  ...over,
});

const point = (n: number, owner_text: string, kind: RequestPoint["kind"], words: string, found = true): RequestPoint => {
  const at = ORIGINAL.indexOf(words);
  return {
    code: `R14.${n}`,
    kind,
    text: `point ${n} in English`,
    owner_text,
    departments: [],
    linked: found,
    sources: [
      found
        ? { quote: words, found: true, before: ORIGINAL.slice(Math.max(0, at - 20), at), text: words, after: ORIGINAL.slice(at + words.length, at + words.length + 20) }
        : { quote: words, found: false, before: "", text: "", after: "" },
    ],
  };
};

const view = (over: Partial<RequestView> = {}): RequestView => ({
  ...summary(),
  original: ORIGINAL,
  language: "es",
  refers_to: "",
  items: [
    point(1, "Añadir una tienda a la web", "must", "la web de la panadería tuviera tienda"),
    point(2, "Que tu madre pueda llevarla", "must", "mi madre la tiene que poder llevar"),
    point(3, "Las tartas de temporada primero", "must", "que salgan primero las tartas de temporada"),
    point(4, "En castellano y en catalán", "should", "en catalán también"),
    point(5, "Nada complicado", "constraint", "pero nada complicado"),
  ],
  open_items: [{ ...point(6, "Con qué se cobra", "open", "x", false), code: "", sources: [] }],
  segments: [
    { text: "Oye, quería que ", points: [] },
    { text: "la web de la panadería tuviera tienda", points: ["R14.1"] },
    { text: ORIGINAL.slice(ORIGINAL.indexOf(", pero")), points: [] },
  ],
  terms: [{ term: "la tienda", meaning: "la tienda online de la panadería" }],
  brief: "REQUEST R-14  bakery site: online shop\nR14.1 add an online shop to the existing site  must  [engineering]",
  ...over,
});

function show(ui: React.ReactNode, cache: (c: QueryClient) => void = () => {}) {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  cache(client);
  return render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("the fidelity receipt", () => {
  it("says every point was found in the owner's words", () => {
    show(<Receipt project={1} summary={summary()} />);
    const row = screen.getByRole("button", { expanded: false });
    expect(row.textContent).toContain(receiptCount({ points: 5, linked: 5 }));
    expect(row.textContent).toContain("R-14");
    expect(row.textContent).toContain("Tienda en la web de la panadería");
    expect(row.querySelector(".chip")?.className).toContain("ok");
    expect(screen.getByText(t("receipt.waiting"))).toBeTruthy();
  });

  it("warns when a point is not linked and says which", async () => {
    const detail = view({
      ...summary({ linked: 4 }),
      items: [...view().items.slice(0, 4), point(5, "Nada complicado", "constraint", "nada de nada", false)],
    });
    vi.spyOn(api, "request").mockResolvedValue(detail);
    show(<Receipt project={1} summary={summary({ linked: 4 })} />);
    const row = screen.getByRole("button", { expanded: false });
    expect(row.textContent).toContain(receiptCount({ points: 5, linked: 4 }));
    expect(row.querySelector(".chip")?.className).toContain("warn");
    fireEvent.click(row);
    const last = await screen.findByText("Nada complicado");
    const item = last.closest("li")!;
    expect(item.className).toContain("unlinked");
    fireEvent.click(within(item).getByRole("button"));
    expect(within(item).getByText(t("receipt.notFound"), { exact: false })).toBeTruthy();
    expect(within(item).queryByRole("mark")).toBeNull();
  });

  it("opens to the points, each with the owner's exact words in context", async () => {
    const request = vi.spyOn(api, "request").mockResolvedValue(view());
    show(<Receipt project={1} summary={summary()} />);
    expect(request).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { expanded: false }));
    expect(request).toHaveBeenCalledWith(1, 14);
    const first = await screen.findByText("Añadir una tienda a la web");
    for (const code of ["R14.1", "R14.2", "R14.3", "R14.4", "R14.5"]) expect(screen.getByText(code)).toBeTruthy();
    // A quiet label for what is not simply asked for.
    expect(screen.getByText(t("receipt.kind.should"))).toBeTruthy();
    expect(screen.getByText(t("receipt.kind.constraint"))).toBeTruthy();
    const item = first.closest("li")!;
    expect(within(item).queryByText(t("receipt.kind.should"))).toBeNull();
    const pointRow = within(item).getByRole("button");
    expect(pointRow.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(pointRow);
    expect(pointRow.getAttribute("aria-expanded")).toBe("true");
    const mark = item.querySelector("blockquote mark")!;
    expect(mark.textContent).toBe("la web de la panadería tuviera tienda");
    expect(item.querySelector("blockquote")!.textContent).toContain("quería que la web");
    expect(screen.getByText("Con qué se cobra")).toBeTruthy();
  });

  it("keeps the whole message, the English brief and the words it used behind folds", async () => {
    vi.spyOn(api, "request").mockResolvedValue(view());
    const { container } = show(<Receipt project={1} summary={summary()} />);
    fireEvent.click(screen.getByRole("button", { expanded: false }));
    await screen.findByText("Añadir una tienda a la web");
    const folds = [...container.querySelectorAll("details")];
    expect(folds.map((d) => d.querySelector("summary")!.textContent!.trim())).toEqual([
      t("receipt.whole"),
      t("receipt.brief"),
      t("dossier.title"),
      t("receipt.terms"),
    ]);
    expect(folds.every((d) => !d.open)).toBe(true);
    expect(folds[0].querySelector("mark")!.textContent).toBe("la web de la panadería tuviera tienda");
    expect(folds[0].textContent).toContain("en catalán también");
    const brief = folds[1].querySelector("pre")!;
    expect(brief.textContent).toContain("R14.1 add an online shop to the existing site");
    expect(brief.getAttribute("lang")).toBe("en");
    expect(folds[3].textContent).toContain("la tienda online de la panadería");
  });

  it("asks for the request's calls only once the dossier fold is opened", async () => {
    vi.spyOn(api, "request").mockResolvedValue(view());
    vi.spyOn(api, "departments").mockResolvedValue({ exposed: true, request: 0, departments: [] });
    const dossier = vi.spyOn(api, "requestDossier").mockResolvedValue([]);
    const { container } = show(<Receipt project={1} summary={summary()} />);
    fireEvent.click(screen.getByRole("button", { expanded: false }));
    await screen.findByText("Añadir una tienda a la web");
    expect(dossier).not.toHaveBeenCalled();
    const fold = [...container.querySelectorAll("details")].find((d) => d.querySelector("summary")!.textContent!.includes(t("dossier.title")))!;
    fold.open = true;
    fireEvent(fold, new Event("toggle"));
    await waitFor(() => expect(dossier).toHaveBeenCalledWith(1, 14));
  });

  it("shows under the reply that carried the request, and nowhere else", async () => {
    vi.spyOn(api, "requests").mockResolvedValue([summary()]);
    const { container, unmount } = show(<ReplyReceipt project={1} message={41} />);
    await waitFor(() => expect(container.querySelector(".receipt")).not.toBeNull());
    unmount();
    const other = show(<ReplyReceipt project={1} message={40} />);
    await waitFor(() => expect(api.requests).toHaveBeenCalled());
    expect(other.container.querySelector(".receipt")).toBeNull();
  });

  it("speaks Spanish and English, and never shows codes, ids or raw keys", async () => {
    const es = keysIn("es", "receipt.").sort();
    expect(keysIn("en", "receipt.").sort()).toEqual(es);
    for (const k of es) expect(txIn("es", k)).not.toBe(txIn("en", k));
    expect(txIn("es", "receipt.points.other").replace("{linked}", "5").replace("{n}", "5")).toBe("5 de 5 puntos");
    vi.spyOn(api, "request").mockResolvedValue(view());
    const { container } = show(<Receipt project={1} summary={summary()} />);
    fireEvent.click(screen.getByRole("button", { expanded: false }));
    await screen.findByText("Añadir una tienda a la web");
    for (const d of container.querySelectorAll("details")) d.open = true;
    const text = container.textContent ?? "";
    expect(text).not.toMatch(/[|{}]/);
    expect(text).not.toMatch(/\b[a-z]+_[a-z_]+\b/);
    expect(text).not.toMatch(/receipt\./);
    expect(text).not.toContain("41");
  });
});

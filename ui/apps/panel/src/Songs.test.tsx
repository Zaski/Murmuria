import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ResolvedSong, Song, SongAt, SongAuthor, SongLine, SongVersion } from "./api";
import { fmt, t, tx } from "./i18n";

const { api } = vi.hoisted(() => ({
  api: {
    projectSongs: vi.fn(),
    addHouseSong: vi.fn(),
    addProjectSong: vi.fn(),
    songVersion: vi.fn(),
    inheritSong: vi.fn(),
    vetoSong: vi.fn(),
  },
}));
vi.mock("./api", () => ({
  api,
  ApiFailure: class ApiFailure extends Error {
    constructor(
      public status: number,
      public code: string,
      public field: string | null,
    ) {
      super(code);
    }
  },
}));

import { useLive } from "./events";
import { Songs, written } from "./Songs";

const v = (layer: SongVersion["layer"], version: number, body: string, author: SongAuthor, note = "", inherit = false): SongVersion => ({
  layer,
  version,
  body: inherit ? "" : body,
  inherit,
  author,
  note,
  created_at: 1_700_000_000_000 + version,
});

function song(id: number, name: string, over: Partial<Song> & { lines: SongLine[] }): Song {
  return {
    id,
    reference: `engineering.s${id}`,
    name,
    department: "engineering",
    custom: false,
    origin: "seed",
    layer: "global",
    version: 1,
    body: "",
    vetoed: null,
    ...over,
  };
}

/** Engineering's songs as project 1 sees them, and one of another department's. */
function library(): Song[] {
  return [
    // A house song the owner rewrote for every project; this project inherits it.
    song(1, "Revisión de código", {
      version: 2,
      body: "Lee el diff entero.",
      lines: [
        { layer: "global", inherits: false, versions: [v("global", 2, "Lee el diff entero.", "owner", "Más corto"), v("global", 1, "Lee el diff entero, despacio.", "seed")] },
        { layer: "project", inherits: true, versions: [] },
      ],
    }),
    // A house song this project changed.
    song(2, "Pruebas", {
      layer: "project",
      body: "Usa vitest.",
      lines: [
        { layer: "global", inherits: false, versions: [v("global", 1, "Prueba lo que cambias.", "seed")] },
        { layer: "project", inherits: false, versions: [v("project", 1, "Usa vitest.", "owner", "Para este repositorio")] },
      ],
    }),
    // A house song vetoed here.
    song(3, "Despliegue", {
      body: "Despliega con cuidado.",
      vetoed: "project",
      lines: [
        { layer: "global", inherits: false, versions: [v("global", 1, "Despliega con cuidado.", "seed")] },
        { layer: "project", inherits: true, versions: [] },
      ],
    }),
    // The project's own song.
    song(4, "Guía propia", {
      custom: true,
      origin: "owner",
      layer: "project",
      body: "Sigue la guía de la casa.",
      lines: [{ layer: "project", inherits: false, versions: [v("project", 1, "Sigue la guía de la casa.", "owner")] }],
    }),
    // A song Silbo proposed and the owner approved.
    song(5, "Mensajes de commit", {
      origin: "silbo",
      body: "Una línea en imperativo.",
      lines: [
        { layer: "global", inherits: false, versions: [v("global", 1, "Una línea en imperativo.", "silbo")] },
        { layer: "project", inherits: true, versions: [] },
      ],
    }),
    { ...song(6, "Paleta", { lines: [] }), department: "art", reference: "art.s6" },
  ];
}

let songs: Song[];

function show(custom = false) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <Songs project={1} department={custom ? "legal" : "engineering"} name={custom ? "Legal" : "Ingeniería"} custom={custom} />
    </QueryClientProvider>,
  );
}

const names = (c: HTMLElement) => [...c.querySelectorAll<HTMLElement>("li.song .song-name")].map((n) => n.textContent);
const item = (c: HTMLElement, id: number) => c.querySelector<HTMLElement>(`li.song[data-song="engineering.s${id}"]`)!;
const open = (c: HTMLElement, id: number, name: string) => {
  fireEvent.click(within(item(c, id)).getByRole("button", { name: new RegExp(`^${name}`) }));
  return within(item(c, id));
};
const resolved = (s: Song, over: Partial<ResolvedSong> = {}): ResolvedSong => {
  const { lines: _, ...r } = s;
  return { ...r, ...over };
};

/** What the core keeps after a write: the song changed in the library the next read returns, as the write answers it. */
function change(id: number, over: Partial<Song>): ResolvedSong {
  songs = songs.map((x) => (x.id === id ? { ...x, ...over } : x));
  return resolved(songs.find((x) => x.id === id)!);
}

beforeEach(() => {
  songs = library();
  api.projectSongs.mockImplementation(async () => songs);
  api.songVersion.mockImplementation(async (id: number, at: SongAt | null, body: string) => {
    const s = songs.find((x) => x.id === id)!;
    // A text for every project leaves a project that has its own text on it.
    if (at === null) return change(id, s.layer === "project" ? {} : { body, version: 3 });
    return change(id, {
      layer: "project",
      version: 1,
      body,
      lines: s.lines.map((l) => (l.layer === "project" ? { layer: "project", inherits: false, versions: [v("project", 1, body, "owner")] } : l)),
    });
  });
  api.inheritSong.mockImplementation(async (id: number) => {
    const s = songs.find((x) => x.id === id)!;
    return change(id, {
      layer: "global",
      version: 1,
      body: "Prueba lo que cambias.",
      lines: s.lines.map((l) => (l.layer === "project" ? { ...l, inherits: true } : l)),
    });
  });
  api.vetoSong.mockImplementation(async (id: number, _p: number, vetoed: boolean) => change(id, { vetoed: vetoed ? "project" : null }));
  api.addProjectSong.mockImplementation(async (_p: number, n: { department: string; name: string; body: string }) =>
    resolved(song(7, n.name, { custom: true, layer: "project", body: n.body, lines: [] })),
  );
  api.addHouseSong.mockImplementation(async (n: { department: string; name: string; body: string }) =>
    resolved(song(8, n.name, { body: n.body, lines: [] })),
  );
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  useLive.setState({ connected: false });
});

describe("a department's songs", () => {
  it("names the house's own songs in the owner's language, and the others as they were written", async () => {
    const at = { reference: "engineering.tests_first", lines: [] };
    songs = [song(1, "as the core has it", at), song(2, "Mine", { ...at, origin: "owner" })];
    show();
    expect(await screen.findByText(tx("song.engineering.tests_first"))).toBeTruthy();
    expect(screen.getByText("Mine")).toBeTruthy();
    expect(screen.queryByText("as the core has it")).toBeNull();
  });

  it("lists the department's songs as whole rows, saying where the project made them differ", async () => {
    const { container } = show();
    await waitFor(() => expect(names(container)).toHaveLength(5));
    expect(api.projectSongs).toHaveBeenCalledWith(1);
    expect(names(container)).toEqual(["Revisión de código", "Pruebas", "Despliegue", "Guía propia", "Mensajes de commit"]);
    expect(container.textContent).not.toContain("Paleta");
    expect(item(container, 1).textContent).toBe("Revisión de código");
    expect(item(container, 2).textContent).toContain(t("songs.note.changed"));
    expect(item(container, 4).textContent).toContain(t("songs.note.own"));
    // A vetoed song stays in its place, marked, so the veto can be lifted.
    expect(item(container, 3).classList.contains("vetoed")).toBe(true);
    expect(item(container, 3).textContent).toContain(t("songs.note.vetoed"));
    // The whole row is the button that opens it, and it opens in place.
    const row = within(item(container, 1)).getByRole("button", { name: /^Revisión de código/ });
    expect(row.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(row);
    expect(row.getAttribute("aria-expanded")).toBe("true");
    expect(names(container)).toEqual(["Revisión de código", "Pruebas", "Despliegue", "Guía propia", "Mensajes de commit"]);
  });

  it("opens a song to its text, its layer and version, and each layer's versions behind a disclosure", async () => {
    const { container } = show();
    await waitFor(() => expect(names(container)).toHaveLength(5));
    const one = open(container, 1, "Revisión de código");
    expect(item(container, 1).querySelector(".song-text")?.textContent).toBe("Lee el diff entero.");
    expect(item(container, 1).querySelector(".song-source")?.textContent).toBe(
      `${fmt("songs.current.global", { n: 2 })}, ${tx("songs.by.owner")}.`,
    );
    const versions = one.getByRole("button", { name: t("songs.versions") });
    expect(versions.getAttribute("aria-expanded")).toBe("false");
    expect(one.queryByRole("heading", { name: t("songs.layer.global") })).toBeNull();
    fireEvent.click(versions);
    expect(versions.getAttribute("aria-expanded")).toBe("true");
    expect(one.getByRole("heading", { name: t("songs.layer.global") })).toBeTruthy();
    expect(one.getByRole("heading", { name: t("songs.layer.project") })).toBeTruthy();
    expect(item(container, 1).textContent).toContain(t("songs.inherits"));
    // The newest version is the one in use, with its author and note.
    const newest = one.getByRole("button", { name: new RegExp(`^${fmt("songs.version", { n: 2 })}`) });
    expect(newest.textContent).toContain(tx("songs.by.owner"));
    expect(newest.textContent).toContain(t("songs.inUse"));
    expect(newest.textContent).toContain("Más corto");
    // An old version's text can be read.
    const old = one.getByRole("button", { name: new RegExp(`^${fmt("songs.version", { n: 1 })}`) });
    expect(old.textContent).toContain(tx("songs.by.seed"));
    expect(old.textContent).not.toContain(t("songs.inUse"));
    expect(item(container, 1).textContent).not.toContain("despacio");
    fireEvent.click(old);
    expect(old.getAttribute("aria-expanded")).toBe("true");
    expect(document.getElementById(old.getAttribute("aria-controls")!)?.textContent).toBe("Lee el diff entero, despacio.");
    // Silbo's approved song reads like the others, with Silbo as its author.
    open(container, 5, "Mensajes de commit");
    expect(item(container, 5).querySelector(".song-source")?.textContent).toContain(tx("songs.by.silbo"));
    // A changed song says it comes from the project's layer.
    open(container, 2, "Pruebas");
    expect(item(container, 2).querySelector(".song-source")?.textContent).toContain(fmt("songs.current.project", { n: 1 }));
  });

  it("saves a new version for this project, with its note, and gives focus back", async () => {
    const { container } = show();
    await waitFor(() => expect(names(container)).toHaveLength(5));
    const one = open(container, 1, "Revisión de código");
    fireEvent.click(one.getByRole("button", { name: t("songs.editProject") }));
    const form = one.getByRole("form", { name: t("songs.newProject") });
    const text = within(form).getByLabelText(t("songs.text")) as HTMLTextAreaElement;
    expect(text.value).toBe("Lee el diff entero.");
    expect(form.textContent).toContain(t("songs.projectHint"));
    fireEvent.change(text, { target: { value: " Lee el diff y los tests. " } });
    fireEvent.change(within(form).getByLabelText(t("songs.noteField")), { target: { value: " Tests también " } });
    fireEvent.click(within(form).getByRole("button", { name: t("songs.saveProject") }));
    await waitFor(() => expect(api.songVersion).toHaveBeenCalledWith(1, { project: 1 }, "Lee el diff y los tests.", "Tests también"));
    await waitFor(() => expect(one.queryByRole("form")).toBeNull());
    expect(document.activeElement).toBe(one.getByRole("button", { name: t("songs.editProject") }));
    // The row shows its new state at once, in the same place.
    expect(item(container, 1).textContent).toContain(t("songs.note.changed"));
    expect(names(container)).toEqual(["Revisión de código", "Pruebas", "Despliegue", "Guía propia", "Mensajes de commit"]);
  });

  it("saves a new version for every project, starting from every project's text", async () => {
    const { container } = show();
    await waitFor(() => expect(names(container)).toHaveLength(5));
    // This project has its own text: editing every project's starts from theirs and says this one keeps its own.
    const two = open(container, 2, "Pruebas");
    fireEvent.click(two.getByRole("button", { name: t("songs.editGlobal") }));
    const form = two.getByRole("form", { name: t("songs.newGlobal") });
    const text = within(form).getByLabelText(t("songs.text")) as HTMLTextAreaElement;
    expect(text.value).toBe("Prueba lo que cambias.");
    expect(form.textContent).toContain(t("songs.globalHint.own"));
    fireEvent.change(text, { target: { value: "Prueba todo lo que cambias." } });
    fireEvent.click(within(form).getByRole("button", { name: t("songs.saveGlobal") }));
    await waitFor(() => expect(api.songVersion).toHaveBeenCalledWith(2, null, "Prueba todo lo que cambias.", ""));
    await waitFor(() => expect(two.queryByRole("form")).toBeNull());
    expect(document.activeElement).toBe(two.getByRole("button", { name: t("songs.editGlobal") }));
    // The list is read again for every project's change.
    await waitFor(() => expect(api.projectSongs).toHaveBeenCalledTimes(2));
  });

  it("cancels an edit without saving, giving focus back", async () => {
    const { container } = show();
    await waitFor(() => expect(names(container)).toHaveLength(5));
    const one = open(container, 1, "Revisión de código");
    fireEvent.click(one.getByRole("button", { name: t("songs.editGlobal") }));
    fireEvent.click(one.getByRole("button", { name: t("songs.cancel") }));
    expect(one.queryByRole("form")).toBeNull();
    expect(document.activeElement).toBe(one.getByRole("button", { name: t("songs.editGlobal") }));
    expect(api.songVersion).not.toHaveBeenCalled();
  });

  it("goes back to the inherited text only where the project has its own", async () => {
    const { container } = show();
    await waitFor(() => expect(names(container)).toHaveLength(5));
    expect(open(container, 1, "Revisión de código").queryByRole("button", { name: t("songs.inherit") })).toBeNull();
    // The project's own song has nothing to inherit, and no text for every project.
    const own = open(container, 4, "Guía propia");
    expect(own.queryByRole("button", { name: t("songs.inherit") })).toBeNull();
    expect(own.queryByRole("button", { name: t("songs.editGlobal") })).toBeNull();
    expect(own.getByRole("button", { name: t("songs.editProject") })).toBeTruthy();
    const two = open(container, 2, "Pruebas");
    fireEvent.click(two.getByRole("button", { name: t("songs.inherit") }));
    await waitFor(() => expect(api.inheritSong).toHaveBeenCalledWith(2, { project: 1 }));
    await waitFor(() => expect(item(container, 2).textContent).not.toContain(t("songs.note.changed")));
    expect(item(container, 2).querySelector(".song-text")?.textContent).toBe("Prueba lo que cambias.");
    expect(names(container)).toEqual(["Revisión de código", "Pruebas", "Despliegue", "Guía propia", "Mensajes de commit"]);
  });

  it("says why going back failed, in the owner's words", async () => {
    const { ApiFailure } = await import("./api");
    api.inheritSong.mockRejectedValue(new ApiFailure(409, "already_inherits", null));
    const { container } = show();
    await waitFor(() => expect(names(container)).toHaveLength(5));
    const two = open(container, 2, "Pruebas");
    fireEvent.click(two.getByRole("button", { name: t("songs.inherit") }));
    await waitFor(() => expect(two.getByRole("alert").textContent).toBe(t("songs.err.already_inherits")));
  });

  it("vetoes a song for this project and lifts the veto, keeping it in its place", async () => {
    const { container } = show();
    await waitFor(() => expect(names(container)).toHaveLength(5));
    const one = open(container, 1, "Revisión de código");
    fireEvent.click(one.getByRole("button", { name: t("songs.veto") }));
    await waitFor(() => expect(api.vetoSong).toHaveBeenCalledWith(1, { project: 1 }, true));
    await waitFor(() => expect(item(container, 1).classList.contains("vetoed")).toBe(true));
    expect(item(container, 1).textContent).toContain(t("songs.vetoedHint"));
    expect(document.activeElement).toBe(one.getByRole("button", { name: t("songs.lift") }));
    const three = open(container, 3, "Despliegue");
    fireEvent.click(three.getByRole("button", { name: t("songs.lift") }));
    await waitFor(() => expect(api.vetoSong).toHaveBeenCalledWith(3, { project: 1 }, false));
    await waitFor(() => expect(item(container, 3).classList.contains("vetoed")).toBe(false));
    expect(three.getByRole("button", { name: t("songs.veto") })).toBeTruthy();
    expect(names(container)).toEqual(["Revisión de código", "Pruebas", "Despliegue", "Guía propia", "Mensajes de commit"]);
  });

  it("keeps focus on the veto while the list is read again, and a second press does nothing meanwhile", async () => {
    const { container } = show();
    await waitFor(() => expect(names(container)).toHaveLength(5));
    // The list read after the write is slow to come.
    let read = false;
    api.projectSongs.mockImplementation(async () => {
      await new Promise((r) => setTimeout(r, 80));
      read = true;
      return songs;
    });
    let answer = () => {};
    api.vetoSong.mockImplementationOnce(
      (id: number) =>
        new Promise<ResolvedSong>((r) => {
          answer = () => r(change(id, { vetoed: "project" }));
        }),
    );
    const one = open(container, 1, "Revisión de código");
    const veto = one.getByRole("button", { name: t("songs.veto") });
    veto.focus();
    fireEvent.click(veto);
    await waitFor(() => expect(veto.getAttribute("aria-disabled")).toBe("true"));
    expect(document.activeElement).toBe(veto);
    fireEvent.click(veto);
    answer();
    await waitFor(() => expect(item(container, 1).classList.contains("vetoed")).toBe(true));
    const lift = one.getByRole("button", { name: t("songs.lift") });
    expect(lift.getAttribute("aria-disabled")).toBe("false");
    expect(document.activeElement).toBe(lift);
    expect(read).toBe(false);
    expect(api.vetoSong).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(read).toBe(true));
    expect(document.activeElement).toBe(lift);
  });

  it("with live updates on, shows a write's new version and author at once without reading the list again", async () => {
    useLive.setState({ connected: true });
    const { container } = show();
    await waitFor(() => expect(names(container)).toHaveLength(5));
    const one = open(container, 1, "Revisión de código");
    fireEvent.click(one.getByRole("button", { name: t("songs.editProject") }));
    const form = one.getByRole("form", { name: t("songs.newProject") });
    fireEvent.change(within(form).getByLabelText(t("songs.text")), { target: { value: "Lee el diff y los tests." } });
    fireEvent.change(within(form).getByLabelText(t("songs.noteField")), { target: { value: "Tests también" } });
    fireEvent.click(within(form).getByRole("button", { name: t("songs.saveProject") }));
    await waitFor(() => expect(one.queryByRole("form")).toBeNull());
    expect(item(container, 1).querySelector(".song-source")?.textContent).toBe(
      `${fmt("songs.current.project", { n: 1 })}, ${tx("songs.by.owner")}.`,
    );
    fireEvent.click(one.getByRole("button", { name: t("songs.versions") }));
    const added = one.getByRole("button", { name: new RegExp(`^${fmt("songs.version", { n: 1 })}.*Tests también`) });
    expect(added.textContent).toContain(t("songs.inUse"));
    // Going back to the inherited text shows that version too, and every project's text again.
    const two = open(container, 2, "Pruebas");
    fireEvent.click(two.getByRole("button", { name: t("songs.inherit") }));
    await waitFor(() => expect(item(container, 2).querySelector(".song-text")?.textContent).toBe("Prueba lo que cambias."));
    fireEvent.click(two.getByRole("button", { name: t("songs.versions") }));
    expect(item(container, 2).textContent).toContain(t("songs.wentBack"));
    expect(document.activeElement).toBe(two.getByRole("button", { name: t("songs.editProject") }));
    // The core's "songs" event refreshes the list; nothing here reads it twice.
    await new Promise((r) => setTimeout(r, 20));
    expect(api.projectSongs).toHaveBeenCalledTimes(1);
  });

  it("adds a song of the project's own to the department, or one for every project", async () => {
    const { container } = show();
    await waitFor(() => expect(names(container)).toHaveLength(5));
    fireEvent.click(screen.getByRole("button", { name: t("songs.add") }));
    let form = screen.getByRole("form", { name: fmt("songs.addTo", { name: "Ingeniería" }) });
    expect((within(form).getByRole("radio", { name: t("songs.for.project") }) as HTMLInputElement).checked).toBe(true);
    fireEvent.change(within(form).getByLabelText(t("songs.name")), { target: { value: " Accesibilidad " } });
    fireEvent.change(within(form).getByLabelText(t("songs.text")), { target: { value: "Botones de verdad." } });
    fireEvent.click(within(form).getByRole("button", { name: t("songs.addSend") }));
    await waitFor(() =>
      expect(api.addProjectSong).toHaveBeenCalledWith(1, { department: "engineering", name: "Accesibilidad", body: "Botones de verdad." }),
    );
    await waitFor(() => expect(screen.queryByRole("form")).toBeNull());
    expect(document.activeElement).toBe(screen.getByRole("button", { name: t("songs.add") }));
    fireEvent.click(screen.getByRole("button", { name: t("songs.add") }));
    form = screen.getByRole("form", { name: fmt("songs.addTo", { name: "Ingeniería" }) });
    fireEvent.change(within(form).getByLabelText(t("songs.name")), { target: { value: "Rendimiento" } });
    fireEvent.change(within(form).getByLabelText(t("songs.text")), { target: { value: "Mide antes." } });
    fireEvent.click(within(form).getByRole("radio", { name: t("songs.for.global") }));
    fireEvent.click(within(form).getByRole("button", { name: t("songs.addSend") }));
    await waitFor(() => expect(api.addHouseSong).toHaveBeenCalledWith({ department: "engineering", name: "Rendimiento", body: "Mide antes." }));
    expect(api.addProjectSong).toHaveBeenCalledTimes(1);
  });

  it("adds only the project's own songs to the project's own department, and says why one could not be added", async () => {
    const { ApiFailure } = await import("./api");
    api.addProjectSong.mockRejectedValue(new ApiFailure(409, "exists", "name"));
    show(true);
    await waitFor(() => expect(screen.getByText(t("songs.empty"))).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: t("songs.add") }));
    const form = screen.getByRole("form", { name: fmt("songs.addTo", { name: "Legal" }) });
    expect(within(form).queryAllByRole("radio")).toHaveLength(0);
    fireEvent.change(within(form).getByLabelText(t("songs.name")), { target: { value: "Contratos" } });
    fireEvent.change(within(form).getByLabelText(t("songs.text")), { target: { value: "Lee la letra pequeña." } });
    fireEvent.click(within(form).getByRole("button", { name: t("songs.addSend") }));
    await waitFor(() => expect(within(form).getByRole("alert").textContent).toBe(t("songs.err.exists")));
    expect(api.addProjectSong).toHaveBeenCalledWith(1, { department: "legal", name: "Contratos", body: "Lee la letra pequeña." });
    expect(api.addHouseSong).not.toHaveBeenCalled();
  });
});

describe("a written song", () => {
  it("adds the new version to the written layer, and keeps a project's own text over every project's", () => {
    const two = library()[1];
    const r = resolved(two, { layer: "global", version: 2, body: "Prueba todo." });
    const w = written(two, r, { kind: "version", global: true, body: "Prueba todo.", note: "" });
    expect(w.layer).toBe("project");
    expect(w.body).toBe("Usa vitest.");
    expect(w.lines[0].versions.map((x) => [x.version, x.author, x.body])).toEqual([
      [2, "owner", "Prueba todo."],
      [1, "seed", "Prueba lo que cambias."],
    ]);
    expect(w.lines[1]).toBe(two.lines[1]);
    // A veto changes nothing in the lines.
    expect(written(two, resolved(two, { vetoed: "project" }), { kind: "veto", vetoed: true }).lines).toBe(two.lines);
  });
});

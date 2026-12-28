// "How Murmuria works": the whole company on one page, drawn rather than told. What can be read from the settings
// (who is on, with which model and effort) is read, so the page stays true.
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { api } from "./api";
import { PageHead } from "./App";
import { Avatar } from "./Avatar";
import { brain } from "./TaskSheet";
import { lang, tx } from "./i18n";
import { Icon, type IconName } from "./icons";
import { AREAS } from "./api";
import { deptLabel, type Role, roleName } from "./people";
import { Rich } from "./rich";

type Words = typeof ES;

const ES = {
  title: "Cómo funciona Murmuria",
  visionTab: "Cómo será",
  todayTab: "Lo que hay hoy",
  visionOpen: "Abrir en Documentación",
  lead: "Una empresa entera a tu servicio. Tú hablas con una sola voz, en tu idioma; detrás, un equipo de estorninos se reparte el trabajo y se coordina solo, como una murmuración al atardecer.",
  who: "Quién es quién",
  you: "Tú",
  youDo: "Pides como te salga, decides lo importante y tienes siempre la última palabra.",
  trinaDo: "La única voz: apunta lo que pides como un encargo, te pregunta solo lo crítico y te cuenta cómo va.",
  rumboDo: "Dirige cada encargo: decide qué es, convoca a los departamentos que hacen falta y les dice a cada uno lo suyo. Lo grande o costoso espera tu visto bueno.",
  heads: "Jefes",
  headsDo: "Conocen el porqué completo, leen su parte del plan de Rumbo, redactan las fichas de encargo, revisan lo que entregan sus estorninos y guardan la memoria de su departamento. Nunca hacen el trabajo.",
  starlings: "Estorninos",
  starlingsDo: "Hacen el trabajo leyendo solo su ficha de encargo.",
  path: "Cómo viaja una tarea",
  pathHint: "Cada paso lo hace un estornino con su modelo y su esfuerzo. Si su jefe encuentra fallos al revisarlo, vuelve al estornino con la lista: como mucho 3 rondas.",
  small: "Las tareas pequeñas van directas: estornino y Vigía.",
  always: "Siempre activo",
  rounds: "hasta 3 rondas",
  headReviewDo: "El jefe del departamento revisa lo que entrega cada estornino, con todo lo que sabe de la pieza.",
  vistoDo: "Si Calidad está encendida en el proyecto, mira lo aprobado con ojos frescos y tres lentes: rendimiento, código limpio y seguridad.",
  lookoutDo: "Antes de guardar o subir nada, comprueba secretos, licencias, privacidad y tus límites. En un proyecto publicado no se puede apagar.",
  departments: "Departamentos",
  departmentsHint: "Dieciséis departamentos en cuatro áreas, cada uno con su jefe. Cada tarea lleva el suyo, y en cada proyecto los enciendes o apagas en Equipo.",
  songs: "Canciones",
  songsHint: "Una canción es un saber que se enseña a un estornino: Python, tono de marca, accesibilidad… El jefe elige cuáles lleva cada encargo, para no cargar contexto de más.",
  songNow: "Una biblioteca en tres capas: la de todos los proyectos, la de cada proyecto y la de cada orden",
  songLibrary: "Cambias o vetas una canción en Equipo, o solo para una orden en su ficha del tablero mientras no haya empezado",
  models: "Modelos",
  modelsHint: "Cada papel trabaja con un modelo y un esfuerzo; los cambias en Ajustes.",
  modelsCloud: "Claude: Opus, Sonnet y Haiku, con tu plan",
  modelsLocal: "Modelos locales en tu PC con Ollama: gratis, privados y sin conexión. Corren con las mismas herramientas, de uno en uno",
  modelsOther: "Otros proveedores (OpenAI, Gemini, Grok, OpenRouter) con tu clave, para los papeles que no usan herramientas",
  boards: "Las pestañas",
  boardsHint: "Cada proyecto tiene las suyas.",
  board: [
    ["sun", "Hoy", "Cómo va todo de un vistazo, y lo que te necesita."],
    ["chat", "Trina", "Tu conversación con el equipo, y cómo va cada cosa que pediste."],
    ["board", "Tablero", "Cada función: en qué paso va y qué espera."],
    ["crew", "Equipo", "Los departamentos del proyecto, sus jefes, sus especialidades (también las hechas a medida) y cuáles trabajan."],
    ["decisions", "Decisiones", "Lo que necesita tu respuesta y lo que el equipo decidió solo."],
    ["ideas", "Ideas y pendientes", "Lo que se te ocurre a ti y lo que apunta el equipo."],
    ["docs", "Documentación", "La visión, las reglas que sigue el equipo y los informes."],
    ["gauge", "Uso", "Cuánto cuesta cada tarea y cuánto queda de cada tope."],
  ] as [IconName, string, string][],
  decide: "Tú decides",
  decideItems: [
    ["Piloto automático", "El equipo decide lo que le toca, te lo cuenta y sigue. En manual, las tareas esperan tu visto bueno."],
    ["Topes de uso en tres capas", "Global, por proyecto y temporales (por ejemplo, un reset gratis)."],
    ["Botón del pánico", "Congela todo; una segunda pulsación lo para. También en la bandeja."],
    ["Tu PC es tuyo", "Siempre queda una reserva de memoria para ti."],
  ],
};

const EN: Words = {
  ...ES,
  title: "How Murmuria works",
  visionTab: "How it will be",
  todayTab: "What there is today",
  visionOpen: "Open in Documentation",
  lead: "A whole company at your service. You talk to one voice, in your language; behind it, a team of starlings shares out the work and coordinates itself, like a murmuration at dusk.",
  who: "Who is who",
  you: "You",
  youDo: "Ask however it comes out, decide what matters and always have the last word.",
  trinaDo: "The one voice: takes down what you ask as a request, asks you only what is critical and tells you how it goes.",
  rumboDo: "Directs each request: decides what it is, convenes the departments it needs and tells each one its part. Big or costly work waits for your go-ahead.",
  heads: "Heads",
  headsDo: "Know the whole why, read their part of Rumbo's plan, write the work orders, review what their starlings deliver and keep their department's memory. They never do the work.",
  starlings: "Starlings",
  starlingsDo: "Do the work reading only their work order.",
  path: "How a task travels",
  pathHint: "Each step is a starling with its model and effort. If its head finds faults in review, it goes back to the starling with the list: 3 rounds at most.",
  small: "Small tasks go straight through: starling and Vigía.",
  always: "Always on",
  rounds: "up to 3 rounds",
  headReviewDo: "The department's head reviews what each starling delivers, with all it knows of the piece.",
  vistoDo: "When Quality is on for the project, looks at what was approved with fresh eyes and three lenses: performance, clean code and security.",
  lookoutDo: "Before anything is saved or pushed, checks secrets, licences, privacy and your limits. On a published project it cannot be switched off.",
  departments: "Departments",
  departmentsHint: "Sixteen departments in four areas, each with its head. Every task carries its own, and in each project you switch them on or off in Team.",
  songs: "Songs",
  songsHint: "A song is know-how taught to a starling: Python, brand tone, accessibility… The head picks which ones each work order carries, so no context is loaded for nothing.",
  songNow: "A library in three layers: every project's, each project's and each work order's",
  songLibrary: "You change or veto a song in Team, or for one work order only on its board card until it starts",
  models: "Models",
  modelsHint: "Each role works with a model and an effort; change them in Settings.",
  modelsCloud: "Claude: Opus, Sonnet and Haiku, with your plan",
  modelsLocal: "Local models on your PC with Ollama: free, private and offline. They run with the same tools, one at a time",
  modelsOther: "Other providers (OpenAI, Gemini, Grok, OpenRouter) with your key, for the roles that use no tools",
  boards: "The tabs",
  boardsHint: "Each project has its own.",
  board: [
    ["sun", "Today", "How it all goes at a glance, and what needs you."],
    ["chat", "Trina", "Your conversation with the team, and how each thing you asked for goes."],
    ["board", "Board", "Each feature: its step and what it waits for."],
    ["crew", "Team", "The project's departments, their heads, their specialties (made-to-measure ones too) and which ones work."],
    ["decisions", "Decisions", "What needs your answer and what the team decided alone."],
    ["ideas", "Ideas and pending", "What occurs to you and what the team writes down."],
    ["docs", "Documentation", "The vision, the rules the team keeps to and the reports."],
    ["gauge", "Usage", "What each task costs and how much is left of each cap."],
  ],
  decide: "You decide",
  decideItems: [
    ["Autopilot", "The team decides its share, tells you and goes on. In manual, tasks wait for your go-ahead."],
    ["Usage caps in three layers", "Global, per project and temporary (a free reset, for example)."],
    ["Panic button", "Freezes everything; a second press stops it. Also in the tray."],
    ["Your PC is yours", "A memory reserve is always left for you."],
  ],
};

// The chain of a change, in order: the head's work order, the starling, the head's review, Visto (when Quality is on)
// and Vigía, who closes it before anything is committed or pushed. Visto and the coach follow their departments per
// project. The integrator comes last: once, when every work order of the piece is done.
const PATH: Role[] = ["head", "starling", "head_review", "visto", "lookout", "coach", "integrator"];

/** What a step does: the page's own words where the role's short line is not enough. */
function does(r: Role, w: Words): string {
  if (r === "head_review") return w.headReviewDo;
  if (r === "visto") return w.vistoDo;
  if (r === "lookout") return w.lookoutDo;
  return tx(`team.does.${r}`);
}

export function HowItWorks() {
  const w = lang === "es" ? ES : EN;
  const settings = useQuery({ queryKey: ["settings", "global"], queryFn: () => api.settings() });
  const house = useQuery({ queryKey: ["departments", "house"], queryFn: () => api.houseDepartments() });
  // The parity review lives in a project: the first one that has it, Murmuria's own.
  const projects = useQuery({ queryKey: ["projects"], queryFn: () => api.projects() });
  const home = projects.data?.[0]?.id;
  // The vision under review, when there is one: the newest active vision page of that project.
  const docs = useQuery({ queryKey: ["docs", home], queryFn: () => api.docs(home as number), enabled: home !== undefined });
  const vision = (docs.data ?? []).filter((d) => d.kind === "vision" && d.active).sort((a, b) => b.updated_at - a.updated_at)[0];
  const [picked, setView] = useState<"vision" | "today" | null>(null);
  const view = vision ? (picked ?? "vision") : "today";
  const get = (key: string) => settings.data?.find((s) => s.key === key)?.value;
  const model = (r: Role) => {
    const m = get(`${r}.model`);
    return typeof m === "string" ? brain(m, String(get(`${r}.effort`) ?? "")) : null;
  };
  const step = (r: Role) => (
    <li key={r} className="how-step">
      <Avatar role={r} size={30} />
      <strong>{roleName(r)}</strong>
      <span className="muted">{does(r, w)}</span>
      <span className="faint">{model(r) ?? w.always}</span>
    </li>
  );
  return (
    <div className="project-view">
      <PageHead title={w.title} note={w.lead}>
        {view === "vision" && home !== undefined && vision && (
          <Link to="/p/$projectId/docs/$docId" params={{ projectId: String(home), docId: String(vision.id) }} className="status-pill">
            <Icon name="docs" size={16} /> {w.visionOpen}
          </Link>
        )}
      </PageHead>
      {vision && (
        <div className="tabs" role="tablist" aria-label={w.title}>
          {(["vision", "today"] as const).map((v) => (
            <button key={v} role="tab" aria-selected={view === v} className={`tab ${view === v ? "active" : ""}`} onClick={() => setView(v)}>
              <Icon name={v === "vision" ? "layers" : "check"} /> {v === "vision" ? w.visionTab : w.todayTab}
            </button>
          ))}
        </div>
      )}
      <div className="tab-body" key={view}>
        {view === "vision" && vision ? (
          <Rich text={vision.body} title={vision.title} />
        ) : (
          <section className="how">
      <section className="how-card">
        <h2>{w.who}</h2>
        <ol className="how-chain">
          <li>
            <span className="how-you" aria-hidden="true">
              <Icon name="hand" size={18} />
            </span>
            <strong>{w.you}</strong>
            <span className="muted">{w.youDo}</span>
          </li>
          <li>
            <Avatar role="lead" size={34} />
            <strong>Trina</strong>
            <span className="muted">{w.trinaDo}</span>
            <span className="faint">{model("lead")}</span>
          </li>
          <li>
            <Avatar role="direction" size={34} />
            <strong>Rumbo</strong>
            <span className="muted">{w.rumboDo}</span>
            <span className="faint">{model("direction")}</span>
          </li>
          <li>
            <span className="how-pair">
              <Avatar role="head" size={28} />
            </span>
            <strong>{w.heads}</strong>
            <span className="muted">{w.headsDo}</span>
          </li>
          <li>
            <span className="how-pair">
              <Avatar role="starling" size={28} />
            </span>
            <strong>{w.starlings}</strong>
            <span className="muted">{w.starlingsDo}</span>
          </li>
        </ol>
      </section>

      <section className="how-card">
        <h2>{w.path}</h2>
        <p className="hint">{w.pathHint}</p>
        <ol className="how-path">{PATH.map(step)}</ol>
        <p className="faint how-loop">
          <Icon name="retry" size={15} /> {roleName("head_review")} → {roleName("starling")}: {w.rounds}. {w.small}
        </p>
      </section>

      <div className="how-grid">
        <section className="how-card">
          <h2>{w.departments}</h2>
          <p className="hint">{w.departmentsHint}</p>
          {AREAS.map((a) => (
            <div key={a} className="how-area">
              <strong>{tx(`area.${a}`)}</strong>
              <div className="chips">
                {(house.data ?? [])
                  .filter((d) => d.area === a)
                  .map((d) => (
                    <span key={d.key} className="chip">
                      {deptLabel(d)}
                    </span>
                  ))}
              </div>
            </div>
          ))}
        </section>

        <section className="how-card">
          <h2>{w.songs}</h2>
          <p className="hint">{w.songsHint}</p>
          <ul className="how-list">
            <li>
              <Icon name="song" size={16} /> {w.songNow}
            </li>
            <li>
              <Icon name="song" size={16} /> {w.songLibrary}
            </li>
          </ul>
        </section>

        <section className="how-card">
          <h2>{w.models}</h2>
          <p className="hint">{w.modelsHint}</p>
          <ul className="how-list">
            <li>
              <Icon name="sparkle" size={16} /> {w.modelsCloud}
            </li>
            <li>
              <Icon name="layers" size={16} /> {w.modelsLocal}
            </li>
            <li>
              <Icon name="open" size={16} /> {w.modelsOther}
            </li>
          </ul>
        </section>

        <section className="how-card">
          <h2>{w.decide}</h2>
          <ul className="how-list">
            {w.decideItems.map(([a, b]) => (
              <li key={a}>
                <Icon name="check" size={16} />
                <span>
                  <strong>{a}</strong> <span className="muted">{b}</span>
                </span>
              </li>
            ))}
          </ul>
        </section>
      </div>

      <section className="how-card">
        <h2>{w.boards}</h2>
        <p className="hint">{w.boardsHint}</p>
        <div className="how-boards">
          {w.board.map(([icon, name, what]) => (
            <div key={name} className="how-board">
              <Icon name={icon} size={20} />
              <strong>{name}</strong>
              <span className="muted">{what}</span>
            </div>
          ))}
        </div>
      </section>
          </section>
        )}
      </div>
    </div>
  );
}

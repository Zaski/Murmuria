import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  Navigate,
  Outlet,
  RouterProvider,
  createRootRoute,
  createRoute,
  createRouter,
  redirect,
} from "@tanstack/react-router";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { Home, Layout } from "./App";
import { Broken } from "./Broken";
import { connect } from "./events";
import { api } from "./api";
import { chosenLang, lang } from "./i18n";
import { isTab, ProjectView, type Tab } from "./Project";
import { GlobalSettings } from "./Settings";
import { HowItWorks } from "./HowItWorks";
import { applySkin, SKINS } from "./skin";
import { partChanged } from "./Side";
import "./styles.css";
import "./look.css";

document.documentElement.lang = lang;
// Until the settings say which skin it is, the last one painted (see index.html), or the first of all.
if (!document.getElementById("skin")) applySkin(SKINS[0]!);
// The tray menu follows this choice; the core keeps it between runs.
void api.putSetting("ui.language", chosenLang).catch(() => {});

const client = new QueryClient({
  defaultOptions: { queries: { staleTime: 30_000, refetchOnWindowFocus: false, retry: 1 } },
});
connect(client);

const root = createRootRoute({ component: () => <Layout><Outlet /></Layout> });
const home = createRoute({ getParentRoute: () => root, path: "/", component: Home });
const project = createRoute({
  getParentRoute: () => root,
  path: "/p/$projectId",
  beforeLoad: ({ params }) => {
    throw redirect({ to: "/p/$projectId/$tab", params: { projectId: params.projectId, tab: "today" } });
  },
});
const projectTab = createRoute({
  getParentRoute: () => root,
  path: "/p/$projectId/$tab",
  // `?task=<id>` opens that task's card on the board.
  validateSearch: (s: Record<string, unknown>): { task?: number } => {
    const n = Number(s.task);
    return s.task !== undefined && Number.isInteger(n) && n > 0 ? { task: n } : {};
  },
  beforeLoad: ({ params }) => {
    if (!isTab(params.tab)) throw redirect({ to: "/p/$projectId/$tab", params: { projectId: params.projectId, tab: "today" } });
  },
  component: function ProjectRoute() {
    const { projectId, tab } = projectTab.useParams();
    const { task } = projectTab.useSearch();
    return <ProjectView id={Number(projectId)} tab={tab as Tab} task={task} />;
  },
});
const decisionPage = createRoute({
  getParentRoute: () => root,
  path: "/p/$projectId/decisions/$decisionId",
  component: function DecisionRoute() {
    const { projectId, decisionId } = decisionPage.useParams();
    return <ProjectView id={Number(projectId)} tab="decisions" decision={Number(decisionId)} />;
  },
});
const requestPage = createRoute({
  getParentRoute: () => root,
  path: "/p/$projectId/requests/$number",
  component: function RequestRoute() {
    const { projectId, number } = requestPage.useParams();
    return <ProjectView id={Number(projectId)} tab="chat" request={Number(number)} />;
  },
});
const docPage = createRoute({
  getParentRoute: () => root,
  path: "/p/$projectId/docs/$docId",
  component: function DocRoute() {
    const { projectId, docId } = docPage.useParams();
    return <ProjectView id={Number(projectId)} tab="docs" doc={Number(docId)} />;
  },
});
const settings = createRoute({ getParentRoute: () => root, path: "/settings", component: GlobalSettings });
const how = createRoute({ getParentRoute: () => root, path: "/how", component: HowItWorks });

const router = createRouter({
  routeTree: root.addChildren([home, project, decisionPage, requestPage, docPage, projectTab, settings, how]),
  defaultErrorComponent: Broken,
  // An old or mistyped address: back to what there is.
  defaultNotFoundComponent: () => <Navigate to="/" replace />,
});

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}

// A page with parts keeps the open one in the address: it hears of a new one from here.
router.subscribe("onResolved", partChanged);

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  </StrictMode>,
);

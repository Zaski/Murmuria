import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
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
import { connect } from "./events";
import { api } from "./api";
import { chosenLang, lang } from "./i18n";
import { ProjectView, type Tab } from "./Project";
import { GlobalSettings } from "./Settings";
import "./styles.css";

document.documentElement.lang = lang;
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
    throw redirect({ to: "/p/$projectId/$tab", params: { projectId: params.projectId, tab: "chat" } });
  },
});
const projectTab = createRoute({
  getParentRoute: () => root,
  path: "/p/$projectId/$tab",
  component: function ProjectRoute() {
    const { projectId, tab } = projectTab.useParams();
    return <ProjectView id={Number(projectId)} tab={tab as Tab} />;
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
const docPage = createRoute({
  getParentRoute: () => root,
  path: "/p/$projectId/docs/$docId",
  component: function DocRoute() {
    const { projectId, docId } = docPage.useParams();
    return <ProjectView id={Number(projectId)} tab="docs" doc={Number(docId)} />;
  },
});
const settings = createRoute({ getParentRoute: () => root, path: "/settings", component: GlobalSettings });

const router = createRouter({ routeTree: root.addChildren([home, project, decisionPage, docPage, projectTab, settings]) });

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  </StrictMode>,
);

// What a page shows when it cannot be drawn. A page left open since before an update may not understand what the new
// core sends, so it first looks for a newer panel and loads it; only when there is none does it tell the user.

import { useEffect, useState } from "react";
import { t } from "./i18n";

/** The script an index page loads: its name changes with every build of the panel. */
export function scriptOf(html: string): string {
  return /<script[^>]*type="module"[^>]*\ssrc="([^"]+)"/.exec(html)?.[1] ?? "";
}

/** Whether the core serves another build of the panel than the one running here. */
async function outdated(): Promise<boolean> {
  const served = scriptOf(await (await fetch("/", { cache: "no-store" })).text());
  return served !== "" && document.querySelector(`script[src="${served}"]`) === null;
}

export function Broken({ error }: { error: unknown }) {
  const [current, setCurrent] = useState(false);
  useEffect(() => {
    outdated().then(
      (old) => (old ? location.reload() : setCurrent(true)),
      () => setCurrent(true),
    );
  }, []);
  if (!current) return null;
  return (
    <div className="empty-state" role="alert">
      <h2>{t("broken.title")}</h2>
      <p>{t("broken.body")}</p>
      <button className="primary" onClick={() => location.reload()}>
        {t("broken.reload")}
      </button>
      <details>
        <summary>{t("broken.detail")}</summary>
        <p>{error instanceof Error ? error.message : String(error)}</p>
      </details>
    </div>
  );
}

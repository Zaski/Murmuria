// The skin of the window: the project's own when it has one, else the one for everything.

import { useQuery } from "@tanstack/react-query";
import { useEffect } from "react";
import { api } from "./api";
import { allSkins, applySkin, type Skin, skinOf, SKINS } from "./skin";

export function useSkin(project?: number): Skin {
  const settings = useQuery({ queryKey: ["settings", project ?? 0], queryFn: () => api.settings(project) });
  const value = (key: string) => settings.data?.find((s) => s.key === key)?.value;
  return settings.data ? skinOf(value("ui.skin"), allSkins(value("ui.skins"))) : SKINS[0]!;
}

/** Paint the window with the skin of the project in view. */
export function usePaint(project?: number) {
  const settings = useQuery({ queryKey: ["settings", project ?? 0], queryFn: () => api.settings(project) });
  const skin = useSkin(project);
  const ready = settings.data !== undefined;
  useEffect(() => {
    if (ready) applySkin(skin);
  }, [ready, skin]);
}

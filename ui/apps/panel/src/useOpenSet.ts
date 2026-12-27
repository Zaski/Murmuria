import { useState } from "react";

/** Which rows of a list are open, and a toggle for one: each row opens and closes on its own. */
export function useOpenSet<K>(): [Set<K>, (key: K) => void] {
  const [open, setOpen] = useState<Set<K>>(() => new Set());
  const toggle = (key: K) =>
    setOpen((o) => {
      const n = new Set(o);
      if (n.has(key)) n.delete(key);
      else n.add(key);
      return n;
    });
  return [open, toggle];
}

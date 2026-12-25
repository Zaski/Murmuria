import { Icon } from "./icons";
import { portrait, type Role, roleLook, roleName } from "./people";

/** A starling's avatar: its guide's portrait when a department head plays the role, else a disc with its mark. */
export function Avatar({ role, size = 28, busy = false }: { role: Role; size?: number; busy?: boolean }) {
  const r = roleLook(role);
  const face = portrait(r.guide);
  return (
    <span
      className={`avatar ${role} ${face ? "face" : ""} ${busy ? "busy" : ""}`}
      style={{ "--hue": r.hue, width: size, height: size, fontSize: size * 0.45 } as React.CSSProperties}
      title={roleName(role)}
      aria-label={roleName(role)}
      role="img"
    >
      {face ? <img src={face} alt="" /> : role === "claude" ? <Icon name="sparkle" size={Math.round(size * 0.58)} /> : r.mark}
    </span>
  );
}

/**
 * A department head's face: their portrait when they have one, else their initial on a disc of the department's
 * colour. Decorative: the head's name is always written next to it.
 */
export function Face({ head, portrait: picture, hue, size = 40 }: { head: string; portrait: string | null; hue: number; size?: number }) {
  return (
    <span
      className={`avatar orgchart-face ${picture ? "face" : ""}`}
      style={{ "--hue": hue, width: size, height: size, fontSize: size * 0.45 } as React.CSSProperties}
      aria-hidden="true"
    >
      {picture ? <img src={`/guides/${picture}.jpg`} alt="" /> : head.trim().charAt(0).toUpperCase()}
    </span>
  );
}

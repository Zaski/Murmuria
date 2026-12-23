import { Icon } from "./icons";
import { ROLES, type Role, roleName } from "./people";

/** A starling's avatar: a placeholder disc in the role's colour with its mark, until the art replaces it. */
export function Avatar({ role, size = 28, busy = false }: { role: Role; size?: number; busy?: boolean }) {
  const r = ROLES[role];
  return (
    <span
      className={`avatar ${role} ${busy ? "busy" : ""}`}
      style={{ "--hue": r.hue, width: size, height: size, fontSize: size * 0.45 } as React.CSSProperties}
      title={roleName(role)}
      aria-label={roleName(role)}
      role="img"
    >
      {role === "lead" ? <img src="/icon.svg" alt="" /> : role === "claude" ? <Icon name="sparkle" size={Math.round(size * 0.58)} /> : r.mark}
    </span>
  );
}

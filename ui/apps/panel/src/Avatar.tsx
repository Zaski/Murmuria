import { Icon } from "./icons";
import { portrait, ROLES, type Role, roleName } from "./people";

/** A starling's avatar: its guide's portrait when a department head plays the role, else a disc with its mark. */
export function Avatar({ role, size = 28, busy = false }: { role: Role; size?: number; busy?: boolean }) {
  const r = ROLES[role];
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

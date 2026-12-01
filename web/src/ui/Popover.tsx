import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";

/**
 * Anchored popover: render it inside a `position: relative` wrapper next to its trigger.
 * Closes on outside click and on Escape; `onClose` gets which one, so a trigger can take focus back on Escape.
 */
export function Popover({
  open,
  onClose,
  children,
  align = "right",
  side = "bottom",
  width = 248,
  className,
  label,
}: {
  open: boolean;
  onClose: (why: "escape" | "outside") => void;
  children: ReactNode;
  align?: "left" | "right";
  side?: "top" | "bottom" | "auto";
  /** px, or any CSS width (e.g. a `min()` that keeps a menu inside the sidebar) */
  width?: number | string;
  className?: string;
  label?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [placement, setPlacement] = useState(side === "auto" ? "bottom" : side);
  useLayoutEffect(() => {
    if (!open) return;
    if (side !== "auto") {
      setPlacement(side);
      return;
    }
    const popover = ref.current;
    const anchor = popover?.parentElement;
    if (!popover || !anchor) return;
    const anchorRect = anchor.getBoundingClientRect();
    const popoverRect = popover.getBoundingClientRect();
    const below = window.innerHeight - anchorRect.bottom;
    const above = anchorRect.top;
    setPlacement(below >= popoverRect.height || below >= above ? "bottom" : "top");
  }, [open, side]);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      const el = ref.current;
      const anchor = el?.parentElement;
      if (el && anchor && !anchor.contains(e.target as Node)) onClose("outside");
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose("escape");
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open, onClose]);
  if (!open) return null;
  return (
    <div
      ref={ref}
      role="dialog"
      aria-label={label}
      className={`ui-pop ui-pop-${placement} ui-pop-${align}${className ? ` ${className}` : ""}`}
      style={{ width }}
    >
      {children}
    </div>
  );
}

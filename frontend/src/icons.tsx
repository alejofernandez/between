// US-069: the pictures of the buttons in the bar. They are drawn in the color of
// the button, so forced colors keep them.
import type { ComponentChildren } from "preact";

function Icon({ children }: { children: ComponentChildren }) {
  return <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true" focusable="false">{children}</svg>;
}

// An `i` in a circle.
export function InfoIcon() {
  return <Icon><circle cx="8" cy="8" r="6.25" /><path d="M8 7.25v4M8 4.5V6" /></Icon>;
}

// A round arrow.
export function RefreshIcon() {
  return <Icon><path d="M13.5 8a5.5 5.5 0 1 1-1.75-4.02" /><path d="M12.25 1.5v2.9h-2.9" /></Icon>;
}

// A shown path with each part isolated (US-045).
import { Fragment } from "preact";

// Names in right-to-left scripts must not change the order of the parts, or the
// place of the text beside them. Each part has its own element, read from left
// to right, so that the end of a name stays at its right. Only a byte `/` is
// shown as `/`, and the text of the elements together is the path as given.
// A path of ASCII characters has one direction, and needs no elements. Every card
// has its path (US-052), and the deepest one has a thousand parts.
export function PathText({ path }: { path: string }) {
  if (/^[ -~]*$/.test(path)) return <>{path}</>;
  return <>{path.split("/").map((part, at) => <Fragment key={at}>{at > 0 && "/"}{part && <span class="path-part">{part}</span>}</Fragment>)}</>;
}

import { Component, h, type ComponentChildren, type FunctionComponent } from "preact";

/** The same component, which renders again only when one of its properties is
 * another one. With up to 2,000 files, one change must not render all of them. */
export function memo<P extends object>(render: (props: P) => ComponentChildren) {
  return class extends Component<P> {
    shouldComponentUpdate(next: Readonly<P>) {
      const now = this.props as P;
      const keys = new Set([...Object.keys(now), ...Object.keys(next)]) as Set<keyof P>;
      return [...keys].some(key => now[key] !== next[key]);
    }
    render() { return h(render as FunctionComponent<P>, this.props); }
  };
}

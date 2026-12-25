import { drawnAt } from "./anchors.js";
import "./foliate/paginator.js";

/** Pages: one screen of the publication at a time, laid out by the pinned
 * paginator. The contract it shares with `Continuous` is described there. */
export class Paged extends EventTarget {
  #position = null;
  #placing = false;
  #focusing = false;

  constructor(publication, appearance, onDocument) {
    super();
    this.element = document.createElement("foliate-paginator");
    this.element.setAttribute("max-column-count", "1");
    this.element.setAttribute("margin", "30px");
    this.element.addEventListener("load", ({ detail: { doc, index } }) => {
      doc.addEventListener("focusin", () => (this.#focusing = true));
      onDocument(doc, index);
    });
    this.element.addEventListener("relocate", ({ detail }) =>
      this.#relocated(detail),
    );
    // The publication adapts its own styles; the paginator would add another
    // rewriting step to it each time this view is opened.
    const { sections, dir } = publication;
    this.element.open({ sections, dir });
    this.restyle(appearance);
  }

  get settled() {
    return !this.#placing;
  }
  position() {
    return this.#position;
  }
  contents() {
    return this.element.getContents().map(({ index, doc }) => ({ index, doc }));
  }
  focus() {
    this.contents()[0]?.doc.defaultView.focus();
  }
  next() {
    return this.element.next();
  }
  previous() {
    return this.element.prev();
  }
  restyle({ css, width }) {
    this.element.setAttribute("max-inline-size", `${width}px`);
    // The first of the pair precedes the publisher's styles.
    this.element.setStyles([css, ""]);
  }
  async goTo({ index, anchor }) {
    this.#placing = true;
    try {
      // The paginator stays on the first page if nothing is drawn at a place.
      await this.element.goTo({
        index,
        anchor: (doc) => drawnAt(anchor(doc)),
      });
    } finally {
      this.#placing = false;
    }
  }
  /** Movement is always reported at once. */
  flush() {}
  destroy() {
    // The paginator cannot be taken down before it has shown anything, nor
    // stopped while it loads. That happens only as the whole page goes away.
    if (this.contents().length) this.element.destroy();
    this.element.remove();
  }

  #relocated({ reason, index, range, fraction }) {
    const focused = this.#focusing;
    this.#focusing = false;
    // Each chapter is framed by two empty pages, passed on the way to the next.
    if (fraction < 0 || fraction >= 1) return;
    const before = this.#position;
    this.#position = { index, range, fraction };
    // The layout returns to its anchor after a change; unless the focus moved
    // to something on another page, the person did not move.
    const turned = focused && before?.fraction !== fraction;
    if (this.#placing || (reason === "anchor" && !turned)) return;
    // Only a swipe abandons a selection: selecting can turn the page as well.
    if (reason === "snap") this.dispatchEvent(new Event("moving"));
    this.dispatchEvent(new Event("moved"));
  }
}

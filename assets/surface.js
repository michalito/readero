import { locatorFor, rangeRect, resolveLocator } from "./anchors.js";
import { Continuous } from "./continuous.js";
import {
  ImageInspector,
  handlesOwnKeys,
  prepareContent,
} from "./interaction.js";
import { Paged } from "./paged.js";
import { Passages, UnresolvedPassage } from "./passages.js";
import { searchBook } from "./search.js";
import { readingStyles } from "./styles.js";
import { painted, wait } from "./timing.js";

const views = { scroll: Continuous, pages: Paged };

/** The reading surface: one publication, shown through one view at a time, and
 * the reading position that outlives every change of view. */
export class Surface {
  #publication;
  #root;
  #send;
  /** Whether links may lead to other files beside the document. */
  #siblings;
  #settings;
  #passages;
  #inspector;
  #view = null;
  #mode = null;
  /** The locator that is saved. Only the person's own movement and arriving at
   * a requested place change it. */
  #position = null;
  /** Navigation and layout happen one after another, in the order requested. */
  #queue = Promise.resolve();
  #pending = 0;
  #searches = 0;
  #disposed = false;

  constructor(publication, { root, revision, settings, siblings, send }) {
    this.#publication = publication;
    this.#root = root;
    this.#settings = settings;
    this.#siblings = siblings;
    this.#send = send;
    this.#inspector = new ImageInspector(root);
    this.#passages = new Passages(publication, revision, send);
    window.addEventListener("focus", () => this.#takeKeys());
  }

  /** Shows the publication for the first time, at a saved place if there is
   * one, and resolves to the place reached. */
  async open(locator, changed) {
    this.#position = locator;
    await this.#enqueue(() => this.#show(locator, changed));
    return this.#position;
  }

  command(message) {
    switch (message.type) {
      case "next":
        return this.#turn(true);
      case "previous":
        return this.#turn(false);
      case "settings":
        return this.#change(message.settings);
      case "goto":
        return this.#travel(
          resolveLocator(this.#publication, message.locator),
          message.locator,
        );
      case "href": {
        const target = this.#publication.resolveHref(message.href);
        return target && this.#travel(target);
      }
      case "passage":
        return this.#showPassage(message);
      case "search":
        return this.#search(message.query);
      case "snapshot":
        return this.#report();
      case "escape":
        return this.#send({
          type: "escape",
          handled: this.#inspector.close(),
        });
      case "dispose":
        return this.#dispose();
    }
  }

  capture(serial) {
    return this.#passages.capture(serial);
  }
  async resolvePassage(passage) {
    try {
      return {
        status: "resolved",
        ...(await this.#passages.resolve(passage, this.#readable())),
      };
    } catch (error) {
      if (error instanceof UnresolvedPassage) return { status: "unresolved" };
      throw error;
    }
  }
  /** The place to save when the window closes. A chapter that is slow to load
   * must not keep the last known one from being saved. */
  async checkpoint() {
    await Promise.race([this.#queue, wait(1500)]);
    this.#view?.flush();
    return this.#position;
  }
  diagnostics() {
    const pages = (this.#view?.contents() ?? []).map(({ doc }) =>
      doc.documentElement.getBoundingClientRect(),
    );
    return {
      mode: this.#mode,
      locator: this.#position,
      mounted: pages.length,
      // Only as many chapters shorter than the screen as it takes to fill it.
      tall: pages.filter(({ height }) => height >= this.#root.clientHeight)
        .length,
      stable: !this.#pending && !!this.#view?.settled,
      sections: this.#publication.sections.length,
      anchorVisible: this.#visible(this.#position),
    };
  }

  /** Runs a step after those already requested. */
  #enqueue(step) {
    this.#pending++;
    const done = this.#queue
      .then(() => (this.#disposed ? null : step()))
      .finally(() => this.#pending--);
    this.#queue = done.catch(() => {});
    return done;
  }
  /** Does what the person asked for. When it fails they are told, and the
   * position remains what it was. */
  #request(step) {
    return this.#enqueue(step).catch(({ message }) => this.#notify(message));
  }
  #notify(message) {
    this.#send({ type: "notice", message });
  }
  #report() {
    if (this.#position)
      this.#send({
        type: "location",
        locator: this.#position,
        section: this.#position.section + 1,
        total: this.#publication.sections.length,
      });
  }

  async #show(locator, changed = false) {
    const { mode } = this.#settings;
    this.#view?.destroy();
    this.#inspector.close();
    this.#mode = mode;
    this.#root.dataset.mode = mode;
    this.#view = new views[mode](
      this.#publication,
      this.#appearance(),
      (doc, index) => this.#attach(doc, index),
    );
    this.#view.addEventListener("moving", () => this.#passages.clear());
    this.#view.addEventListener("moved", () => {
      this.#position = this.#here() ?? this.#position;
      this.#report();
    });
    this.#view.addEventListener("problem", ({ detail }) =>
      this.#notify(detail),
    );
    this.#root.replaceChildren(this.#view.element);
    await this.#arrive(
      resolveLocator(this.#publication, locator, changed),
      locator,
      changed,
    );
    this.#takeKeys();
  }
  /** The keys are for the text, unless something else in the page has them. */
  #takeKeys() {
    if (
      !this.#disposed &&
      document.hasFocus() &&
      document.activeElement === document.body
    )
      this.#view?.focus();
  }
  #appearance() {
    document.documentElement.dataset.palette = this.#settings.palette;
    return {
      css: readingStyles(this.#settings),
      width: this.#settings.width,
    };
  }

  /** Shows a target and settles where reading now stands: at the locator asked
   * for, or at a fresh one when that no longer describes the place. */
  async #arrive(target, locator = null, changed = false) {
    this.#passages.clear();
    let reached = null;
    await this.#view.goTo({
      index: target.index,
      anchor: (doc) => {
        const place = target.anchor(doc);
        reached = this.#name(target.index, place);
        return place;
      },
    });
    // A saved place in a chapter that cannot be read now may be readable later.
    const absent = this.#publication.sections[target.index].unreadable;
    const approximate = !absent && target.recovery === "approximate";
    const kept = absent || !(changed || approximate) ? locator : null;
    // Near the end of the book the place asked for stays below the top edge, so
    // what is there is only the answer when the target has no words.
    this.#position =
      kept ?? reached ?? this.#here() ?? locator ?? this.#position;
    if (approximate)
      this.#notify("The document changed. Restored a nearby passage.");
    this.#report();
    await painted();
  }
  /** The locator of a range or an element, if it has words to be found by. */
  #name(index, place) {
    let range = place;
    if (place?.nodeType) {
      range = place.ownerDocument.createRange();
      range.selectNodeContents(place);
    }
    if (!range?.startContainer) return null;
    const locator = locatorFor(this.#publication, index, range);
    return locator.quote.trim() ? locator : null;
  }
  /** The locator of the passage at the top of the screen. */
  #here() {
    const place = this.#view.position();
    return (
      place &&
      locatorFor(this.#publication, place.index, place.range, place.fraction)
    );
  }
  #travel(target, locator) {
    this.#passages.clear();
    return this.#request(() => this.#arrive(target, locator));
  }
  #turn(forward) {
    this.#passages.clear();
    return this.#request(() =>
      forward ? this.#view.next() : this.#view.previous(),
    );
  }
  #change(settings) {
    this.#passages.clear();
    this.#settings = settings;
    return this.#request(async () => {
      // Only the latest of several quick changes is worth laying out.
      if (settings !== this.#settings) return;
      this.#view.flush();
      if (settings.mode !== this.#mode) return this.#show(this.#position);
      this.#view.restyle(this.#appearance());
      await painted();
    });
  }
  #showPassage({ passage, locator }) {
    return this.#request(async () => {
      const target = this.#publication.resolveCFI(passage.cfi);
      const { sections } = this.#publication;
      if (sections[target?.index]?.id === passage.href) {
        await this.#arrive(target, locator);
        const chapter = this.#readable().find((c) => c.index === target.index);
        if (chapter) return this.#passages.mark(chapter.doc, passage);
      }
      throw new Error("This passage needs relinking.");
    });
  }
  async #search(query) {
    const search = ++this.#searches;
    await searchBook(
      this.#publication,
      query,
      this.#send,
      () => search !== this.#searches || this.#disposed,
      () => this.#notify("Some sections could not be searched."),
    );
  }
  #dispose() {
    this.#disposed = true;
    this.#searches++;
    this.#passages.dispose();
    this.#inspector.close();
    this.#view?.destroy();
    this.#publication.destroy();
  }

  /** The displayed chapters, without pages that stand in for unreadable ones:
   * those have no words of their own. */
  #readable() {
    return this.#view
      .contents()
      .filter(({ index }) => !this.#publication.sections[index].unreadable);
  }
  #attach(doc, index) {
    if (!this.#publication.sections[index].unreadable)
      this.#passages.attach(doc, index);
    prepareContent(doc, (image) => this.#inspector.open(image));
    doc.addEventListener("click", (event) => {
      const link = event.target.closest?.("a[href]");
      const image = event.target.closest?.("img");
      if (link) event.preventDefault();
      if (!event.isTrusted) return;
      if (link) this.#follow(link.getAttribute("href"), index);
      else if (image) this.#inspector.open(image);
    });
    doc.addEventListener("keydown", (event) => this.#turnByKey(event));
  }
  #follow(href, index) {
    if (/^(https?:|mailto:)/i.test(href)) {
      this.#send({ type: "external", href });
      return;
    }
    if (/^[a-z]+:/i.test(href)) return;
    const { sections } = this.#publication;
    const target = this.#publication.resolveHref(
      sections[index].resolveHref(href),
    );
    if (target) {
      this.#send({ type: "jump", locator: this.#position });
      this.#travel(target);
    } else if (this.#siblings && /\.(md|markdown)(?:#|$)/i.test(href))
      this.#send({ type: "related", href });
  }
  #turnByKey(event) {
    const back = ["ArrowLeft", "PageUp"].includes(event.key);
    if (
      this.#mode !== "pages" ||
      event.ctrlKey ||
      event.altKey ||
      event.metaKey ||
      (event.shiftKey && event.key !== " ") ||
      !(back || ["ArrowRight", "PageDown", " "].includes(event.key)) ||
      handlesOwnKeys(event.target)
    )
      return;
    event.preventDefault();
    this.#turn(!back && !event.shiftKey);
  }

  #visible(locator) {
    try {
      const target = resolveLocator(this.#publication, locator);
      const { doc } = this.#view
        .contents()
        .find(({ index }) => index === target.index);
      const anchor = target.anchor(doc);
      const page = doc.documentElement.getBoundingClientRect();
      const rect =
        typeof anchor === "number"
          ? new DOMRect(
              page.left,
              page.top + anchor * page.height,
              page.width,
              1,
            )
          : rangeRect(anchor);
      const frame = doc.defaultView.frameElement.getBoundingClientRect();
      const view = this.#root.getBoundingClientRect();
      return (
        rect.left + frame.left < view.right &&
        rect.right + frame.left >= view.left &&
        rect.top + frame.top < view.bottom &&
        rect.bottom + frame.top >= view.top
      );
    } catch {
      return false;
    }
  }
}

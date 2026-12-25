import { pictureBetween, rangeAt, rangeRect, textRoot } from "./anchors.js";
import { nextFrame, wait } from "./timing.js";

/** Chapters this close to the one being read stay loaded. */
const NEIGHBORS = 2;
/** How far below the top edge the passage being read is found. */
const INSET = 24;
const SVG = "http://www.w3.org/2000/svg";

/** Scroll: chapters in one continuous flow, of which only those around the
 * passage being read are loaded. Publisher CSS stays inside each frame.
 *
 * This and `Paged` are the reader's two views and share one contract:
 *
 * - `goTo({ index, anchor })` shows a place and resolves once it is on screen.
 * - `next()` and `previous()` move by a screen; `restyle(appearance)` changes
 *   how the text looks around the passage being read.
 * - `position()` is that passage, as `{ index, range, fraction }`.
 * - `contents()` lists the chapters on display as `{ index, doc }`.
 * - `focus()` gives it the keys that scroll or turn a page.
 * - "moving" is dispatched as soon as the person moves, and "moved" once
 *   `position()` tells where to; `flush()` does not wait for the next frame.
 *   Layout changes and `goTo` dispatch neither.
 * - "problem" reports a chapter that could not be displayed. */
export class Continuous extends EventTarget {
  #publication;
  #css;
  #onDocument;
  /** By section index, without gaps unless a jump is under way. */
  #chapters = new Map();
  /** The passage being read and where it is on the screen. Whatever else
   * happens to the layout, it stays there until the person moves. */
  #held = null;
  /** How far the end of the book keeps it from that place. */
  #short = 0;
  /** The scroll offset accounted for and its limit then. An offset that has
   * changed since was changed by the person, or lowered to a new limit. */
  #top = 0;
  #limit = 0;
  #placing = false;
  #filling = false;
  #tick = 0;
  #disposed = false;
  #resize = new ResizeObserver(() => {
    this.#adjust();
    this.#fill();
  });

  constructor(publication, appearance, onDocument) {
    super();
    this.#publication = publication;
    this.#onDocument = onDocument;
    this.element = document.createElement("div");
    this.element.className = "continuous";
    this.element.tabIndex = 0;
    this.element.addEventListener("scroll", () => this.#follow(), {
      passive: true,
    });
    this.#resize.observe(this.element);
    this.restyle(appearance);
  }

  /** Nothing is loading and no movement is waiting to be reported. */
  get settled() {
    return !this.#placing && !this.#filling && !this.#tick;
  }
  position() {
    return this.#held;
  }
  contents() {
    return this.#shown().map(({ index, frame }) => ({
      index,
      doc: frame.contentDocument,
    }));
  }
  focus() {
    this.element.focus({ preventScroll: true });
  }
  next() {
    this.#turn(1);
  }
  previous() {
    this.#turn(-1);
  }
  restyle({ css, width }) {
    this.#adjust(() => {
      this.#css = css;
      if (width)
        this.element.style.setProperty("--reading-width", `${width}px`);
      for (const { style } of this.#chapters.values())
        if (style) style.textContent = css;
    });
  }

  async goTo({ index, anchor }) {
    this.#placing = true;
    try {
      // What is on screen stays there until the new place can replace it.
      const view = this.element.getBoundingClientRect();
      const useless = (chapter) =>
        !isNear(chapter, index) && !within(chapter, view, 0);
      const chapters = [...this.#chapters.values()].sort(inOrder);
      while (chapters.length && useless(chapters[0]))
        this.#drop(chapters.shift());
      while (chapters.length && useless(chapters.at(-1)))
        this.#drop(chapters.pop());
      const target = await this.#mount(index);
      if (!target) return;
      const place = anchor(target.frame.contentDocument) ?? 0;
      const offset = () =>
        typeof place === "number"
          ? place * target.frame.getBoundingClientRect().height
          : (rangeRect(place)?.top ?? 0);
      // The end of a chapter needs what follows it to reach the top edge.
      let last = index;
      const below = () => {
        const { top } = target.frame.getBoundingClientRect();
        const { bottom } = this.#chapters
          .get(last)
          .frame.getBoundingClientRect();
        return bottom - top - offset();
      };
      while (
        last < this.#publication.sections.length - 1 &&
        below() < view.height
      ) {
        // Without it the place is still shown, only not at the top edge.
        if (!(await this.#mount(last + 1).catch(() => null))) break;
        last++;
      }
      if (this.#disposed) return;
      this.#keepAround(index);
      this.element.scrollTop +=
        target.frame.getBoundingClientRect().top +
        offset() -
        this.element.getBoundingClientRect().top -
        INSET;
      this.#account();
      this.#held = this.#find();
      this.#short = 0;
      // Movement before the jump is no longer news.
      cancelAnimationFrame(this.#tick);
      this.#tick = 0;
    } catch (error) {
      if (this.#held) this.#keepAround(this.#held.index);
      throw error;
    } finally {
      this.#placing = false;
      this.#fill();
    }
  }

  destroy() {
    this.#disposed = true;
    cancelAnimationFrame(this.#tick);
    this.#resize.disconnect();
    for (const chapter of this.#chapters.values()) this.#drop(chapter);
    this.element.remove();
  }

  #turn(direction) {
    this.element.scrollBy({
      top: direction * this.element.clientHeight * 0.86,
      behavior: "instant",
    });
    this.flush();
  }

  #shown() {
    return [...this.#chapters.values()]
      .filter((chapter) => chapter.shown)
      .sort(inOrder);
  }
  /** Keeps the chapters that lead to and from one without a gap. */
  #keepAround(index) {
    let [first, last] = [index, index];
    while (this.#chapters.get(first - 1)?.shown) first--;
    while (this.#chapters.get(last + 1)?.shown) last++;
    for (const chapter of this.#chapters.values())
      if (chapter.index < first || chapter.index > last) this.#drop(chapter);
  }

  /** The passage at the top of the screen. */
  #find() {
    const view = this.element.getBoundingClientRect();
    const edge = view.top + INSET;
    const shown = this.#shown();
    // When the last chapter ends above the edge, -1 selects that one.
    const first = shown.findIndex(
      ({ frame }) => frame.getBoundingClientRect().bottom > edge,
    );
    let found = null;
    for (const { index, frame } of shown.slice(first)) {
      const { top, width, height } = frame.getBoundingClientRect();
      if (found && top > view.bottom) break;
      const doc = frame.contentDocument;
      const at = Math.max(1, edge - top);
      let range = rangeAt(doc, Math.min(width / 3, 120), at);
      let rect = range && rangeRect(range);
      // Where a picture fills the screen, the nearest words are not on it.
      if (
        rect &&
        (top + rect.bottom < view.top || top + rect.top > view.bottom)
      ) {
        const picture = pictureBetween(doc, at, view.bottom - top);
        if (picture) {
          range = picture;
          rect = rangeRect(picture);
        }
      }
      // A page of pictures has no passage, only a height to come back to.
      const y = rect ? rect.top : Math.max(0, Math.min(height, edge - top));
      found = {
        index,
        range,
        fraction: y / Math.max(1, height),
        screenY: top + y,
      };
      // Below a chapter's last line, reading has come to the next one.
      if (!rect || top + rect.bottom > edge - 2) break;
    }
    return found;
  }

  /** Where the held passage is now, or null when its chapter is gone. */
  #screenY() {
    const { index, range, fraction } = this.#held ?? {};
    const frame = this.#chapters.get(index)?.frame;
    if (
      !frame ||
      (range && range.startContainer.ownerDocument !== frame.contentDocument)
    )
      return null;
    const { top, height } = frame.getBoundingClientRect();
    return top + (range ? (rangeRect(range)?.top ?? 0) : fraction * height);
  }

  /** Takes the present scroll offset for granted. */
  #account() {
    const { scrollTop, scrollHeight, clientHeight } = this.element;
    this.#top = scrollTop;
    this.#limit = scrollHeight - clientHeight;
  }
  /** Accounts for scrolling by the person that has not been handled yet, and
   * tells whether there was any. It can be noticed before its event arrives. */
  #follow() {
    const [top, limit] = [this.#top, this.#limit];
    this.#account();
    const moved = this.#top - top;
    // A window that grows at the end of the book pushes the text down.
    const pushed =
      moved < 0 && this.#limit < limit && this.#top >= this.#limit - 1;
    if (!moved || pushed) return false;
    if (this.#held) this.#held.screenY += this.#short - moved;
    this.#short = 0;
    this.#tick ||= requestAnimationFrame(() => this.#announce());
    this.dispatchEvent(new Event("moving"));
    return true;
  }
  #announce() {
    this.#tick = 0;
    this.#held = this.#find();
    this.dispatchEvent(new Event("moved"));
    this.#fill();
  }
  flush() {
    this.#follow();
    if (!this.#tick) return;
    cancelAnimationFrame(this.#tick);
    this.#announce();
  }

  /** Applies a layout change, keeping the held passage where it is. */
  #adjust(change) {
    if (this.#follow()) {
      // Hold what the person has moved to, as it is before the change.
      this.#restore();
      this.#held = this.#find();
    }
    change?.();
    this.#restore();
  }
  #restore() {
    const y = this.#screenY();
    if (y !== null) {
      const top = this.element.scrollTop;
      const distance = y - this.#held.screenY;
      this.element.scrollTop += distance;
      this.#short = distance - (this.element.scrollTop - top);
    }
    this.#account();
  }

  /** Loads what is about to be read and lets go of what is far away. A loop
   * already running continues from wherever the person has moved meanwhile. */
  async #fill() {
    if (this.#filling) return;
    this.#filling = true;
    try {
      for (let index; (index = this.#wanted()) !== null; )
        await this.#mount(index);
    } catch (error) {
      this.dispatchEvent(new CustomEvent("problem", { detail: error.message }));
    } finally {
      this.#filling = false;
    }
  }

  /** The next chapter to load: the neighbors, and beyond them as long as short
   * chapters leave less than a screen to scroll to. */
  #wanted() {
    if (this.#disposed || this.#placing || !this.#held) return null;
    const view = this.element.getBoundingClientRect();
    const reach = Math.max(view.height, 300);
    for (const chapter of this.#chapters.values())
      if (
        !isNear(chapter, this.#held.index) &&
        !within(chapter, view, 2 * reach)
      )
        this.#drop(chapter);
    const shown = this.#shown();
    if (!shown.length) return null;
    const [first, last] = [shown[0], shown.at(-1)];
    const above = view.top - first.frame.getBoundingClientRect().top;
    const below = last.frame.getBoundingClientRect().bottom - view.bottom;
    const near = this.#held.index;
    if (
      last.index < this.#publication.sections.length - 1 &&
      (last.index < near + NEIGHBORS || below < reach)
    )
      return last.index + 1;
    if (first.index > 0 && (first.index > near - NEIGHBORS || above < reach))
      return first.index - 1;
    return null;
  }

  /** Resolves to the chapter once it is displayed, or to null when it was
   * dropped before that. */
  #mount(index) {
    let chapter = this.#chapters.get(index);
    if (!chapter) {
      chapter = { index, shown: false, chases: 0 };
      this.#chapters.set(index, chapter);
      chapter.ready = this.#load(chapter).catch((error) => {
        if (!this.#drop(chapter)) return null;
        throw error;
      });
    }
    return chapter.ready;
  }

  async #load(chapter) {
    const { index } = chapter;
    const dropped = () => this.#chapters.get(index) !== chapter;
    const src = await this.#publication.sections[index].load();
    if (dropped()) return null;
    const frame = document.createElement("iframe");
    chapter.frame = frame;
    frame.className = "chapter";
    frame.title = `Section ${index + 1}`;
    // WebKit needs allow-scripts for parent-owned event listeners (218086).
    // Authored scripts are disabled by WebKit settings, sanitization and
    // the chapter's script-src 'none' policy. Native IPC is in a private world.
    frame.setAttribute("sandbox", "allow-same-origin allow-scripts");
    frame.setAttribute("scrolling", "no");
    const loaded = new Promise((resolve) => {
      chapter.cancel = resolve;
      frame.addEventListener("load", () => resolve(true), { once: true });
    });
    frame.src = src;
    const following = [...this.#chapters.values()]
      .filter((other) => other.index > index && other.frame)
      .sort(inOrder)[0];
    this.#adjust(() =>
      this.element.insertBefore(frame, following?.frame ?? null),
    );
    const displayed = await Promise.race([loaded, wait(15000)]);
    if (dropped()) return null;
    const doc = frame.contentDocument;
    const root = doc && textRoot(doc);
    if (!displayed || !root)
      throw new Error("A chapter could not be displayed.");
    const svg = root.namespaceURI === SVG;
    chapter.style = doc.createElementNS(
      svg ? SVG : "http://www.w3.org/1999/xhtml",
      "style",
    );
    chapter.style.textContent = this.#css;
    // First, for the sake of its cascade layer. Without a head it may not
    // displace what CFIs count.
    if (doc.head) doc.head.prepend(chapter.style);
    else root.append(chapter.style);
    if (svg) chapter.ratio = fitArtwork(root);
    chapter.observer = new ResizeObserver(() => this.#fit(chapter, root));
    chapter.observer.observe(root);
    this.#fit(chapter, root);
    await Promise.race([doc.fonts.ready, wait(1500)]);
    if (dropped()) return null;
    this.#onDocument(doc, index);
    this.#fit(chapter, root);
    this.#resize.observe(frame);
    chapter.shown = true;
    await nextFrame();
    return dropped() ? null : chapter;
  }

  /** Makes a frame as tall as its content. */
  #fit(chapter, root) {
    const { frame, ratio } = chapter;
    const measure = () =>
      Math.ceil(
        ratio
          ? frame.getBoundingClientRect().width * ratio
          : Math.max(root.scrollHeight, root.getBoundingClientRect().height),
      );
    this.#adjust(() => {
      const height = measure();
      if (
        chapter.chases > 8 ||
        Math.abs(frame.getBoundingClientRect().height - height) <= 1
      )
        return;
      frame.style.height = `${Math.max(1, height)}px`;
      // Content that takes its height from the frame grows with it. Styles are
      // adapted so that none does; should one still do so, it must not go on.
      chapter.chases = measure() > height + 1 ? chapter.chases + 1 : 0;
    });
  }

  /** Whether the chapter was still there to drop. */
  #drop(chapter) {
    const { index, frame } = chapter;
    if (this.#chapters.get(index) !== chapter) return false;
    this.#adjust(() => {
      this.#chapters.delete(index);
      chapter.observer?.disconnect();
      if (frame) {
        this.#resize.unobserve(frame);
        frame.remove();
      }
    });
    chapter.cancel?.();
    this.#publication.sections[index].unload();
    return true;
  }
}

const inOrder = (a, b) => a.index - b.index;
const isNear = (chapter, index) => Math.abs(chapter.index - index) <= NEIGHBORS;

/** Whether a chapter reaches into the view extended by a distance. */
function within({ frame }, view, distance) {
  if (!frame) return false;
  const { top, bottom } = frame.getBoundingClientRect();
  return bottom > view.top - distance && top < view.bottom + distance;
}

/** A standalone SVG has no body to measure. It is fitted to the width of the
 * page by its own proportions, which are returned. */
function fitArtwork(svg) {
  const box = svg.viewBox.baseVal;
  const width = box?.width || svg.width.baseVal.value || 300;
  const height = box?.height || svg.height.baseVal.value || 150;
  for (const [property, value] of [
    ["width", "100%"],
    ["height", "100%"],
    ["margin", "0"],
    ["overflow", "hidden"],
  ])
    svg.style.setProperty(property, value, "important");
  return height / width;
}

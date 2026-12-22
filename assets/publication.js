// The publication being read: its sections, contents and resources, made safe
// and always displayable. The pinned EPUB engine is used only from here.
import { EPUB } from "./foliate/epub.js";
import { adaptStyles } from "./styles.js";

const XHTML = "http://www.w3.org/1999/xhtml";
const markupTypes = ["application/xhtml+xml", "text/html", "image/svg+xml"];
const displayable = (type) =>
  markupTypes.includes(type) || /^image\//.test(type);
const contentPolicy =
  "default-src 'none'; script-src 'none'; style-src 'unsafe-inline' blob: readero:; img-src blob: data: readero:; font-src blob: data: readero:; media-src 'none'; frame-src 'none'; object-src 'none'; connect-src 'none'; base-uri 'none'; form-action 'none'";

const UNREADABLE = "This chapter couldn’t be read.";
const unreadablePage = `<html xmlns="${XHTML}"><head><title>${UNREADABLE}</title></head><body><p>${UNREADABLE}</p></body></html>`;

const typeByName = (name) =>
  /\.svg$/i.test(name)
    ? "image/svg+xml"
    : /\.(xhtml|html|htm)$/i.test(name)
      ? "application/xhtml+xml"
      : null;

/** The engine leaves characters that are reserved in a URL encoded. */
const withReserved = (name) =>
  name.replace(/%(?:2[346BCF]|3[ABDF]|40)/gi, decodeURIComponent);

/** Defense in depth: no authored execution, nested browsing, forms or network. */
export function sanitize(text, type, resourceBase) {
  const doc = new DOMParser().parseFromString(text, type);
  // Markup that is not really XHTML is read as HTML, here and only here: the
  // engine would otherwise correct it later, into a different structure.
  if (
    doc.querySelector("parsererror") ||
    (type === "application/xhtml+xml" &&
      doc.documentElement.namespaceURI !== XHTML)
  ) {
    if (type === "image/svg+xml") return "";
    return sanitize(text, "text/html", resourceBase);
  }
  for (const node of doc.querySelectorAll(
    "script,iframe,frame,frameset,object,embed,base,form,foreignObject,meta[http-equiv]",
  ))
    node.remove();
  for (const node of doc.querySelectorAll("*")) {
    for (const attr of [...node.attributes]) {
      const name = attr.localName.toLowerCase();
      if (
        name.startsWith("on") ||
        ["srcdoc", "action", "formaction", "ping"].includes(name)
      )
        node.removeAttributeNode(attr);
      else if (
        ["href", "src", "data", "poster"].includes(name) &&
        /^(?:\s*(?:javascript|vbscript|file):)/i.test(attr.value)
      )
        node.removeAttributeNode(attr);
    }
    if (node.localName === "style")
      node.textContent = adaptStyles(node.textContent);
    if (node.hasAttribute("style"))
      node.setAttribute(
        "style",
        adaptStyles(node.getAttribute("style"), { inline: true }),
      );
    // Markdown sidecars have no EPUB manifest. Resolve them through the
    // native directory grant; URL normalization never widens that grant.
    if (resourceBase && node.hasAttribute("src")) {
      const src = node.getAttribute("src");
      if (!/^(?:[a-z]+:|\/\/)/i.test(src))
        node.setAttribute("src", new URL(src, resourceBase).href);
    }
  }
  if (type !== "image/svg+xml") {
    const head = doc.head ?? doc.querySelector("head");
    const csp = doc.createElementNS(XHTML, "meta");
    csp.setAttribute("http-equiv", "Content-Security-Policy");
    csp.setAttribute("content", contentPolicy);
    head?.prepend(csp);
  }
  return new XMLSerializer().serializeToString(doc);
}

/** Runs loads one after another. Chapters share style sheets, pictures and
 * fonts, and the engine loses count of those when two chapters load at once. */
function takeTurns() {
  let last = Promise.resolve();
  return (load) => (last = last.catch(() => {}).then(load));
}

/** A chapter. Loading it always yields a page, so a damaged or incomplete
 * publication never keeps the reader from what comes after. */
class Section {
  /** Whether the page last loaded stands in for a chapter that failed. */
  unreadable = false;
  #source;
  #item;
  #parse;
  #inTurn;
  #users = 0;
  #page = null;

  constructor(source, item, parse, inTurn) {
    this.id = source.id;
    this.cfi = source.cfi;
    this.linear = source.linear;
    this.#source = source;
    this.#item = item;
    this.#parse = parse;
    this.#inTurn = inTurn;
    // A frame waits forever for a type it cannot show. Trust the name then.
    if (!displayable(item.mediaType))
      item.mediaType = typeByName(item.href) ?? item.mediaType;
  }
  resolveHref(href) {
    return this.#source.resolveHref(href);
  }
  /** The page's URL. Views may overlap while one replaces another; they share
   * one load, and every load is matched by one `unload`. */
  load() {
    this.#users++;
    this.#page ??= this.#load();
    return this.#page;
  }
  async #load() {
    let url = null;
    try {
      if (displayable(this.#item.mediaType))
        url = await this.#inTurn(() => this.#source.load());
    } catch {
      /* Shown in place of the chapter, and tried again on the next load. */
    }
    this.unreadable = !url;
    return (
      url ||
      URL.createObjectURL(
        new Blob([unreadablePage], { type: "application/xhtml+xml" }),
      )
    );
  }
  unload() {
    if (!this.#users) return;
    this.#users--;
    const page = this.#page;
    page.then((url) => {
      if (this.#users || this.#page !== page) return;
      this.#page = null;
      if (this.unreadable) URL.revokeObjectURL(url);
      else this.#source.unload();
    });
  }
  /** The chapter's content without displaying it, or null for a picture. */
  createDocument() {
    return this.#parse(this.id);
  }
}

export class Publication {
  sections;
  /** The table of contents in reading order. */
  contents;
  title;
  /** The page progression direction, for the paginated view. */
  dir;
  #engine;
  /** Section numbers by spine position. The engine drops a spine entry that
   * names nothing, but keeps counting it when it resolves a link. */
  #numbers;

  /** `read` answers a resource name with a Response, or null when there is
   * none. `sidecars` is the address relative images of Markdown load from. */
  static async open(read, sidecars = null) {
    const find = async (name) => {
      const literal = withReserved(name);
      return (
        (await read(name)) ?? (literal === name ? null : await read(literal))
      );
    };
    let engine = null;
    // The manifest decides, as it does for the engine; names only fill gaps.
    const typeOf = (name) => {
      const declared = engine?.resources?.getItemByHref(name)?.mediaType;
      if (declared === "text/css") return null;
      return markupTypes.includes(declared) ? declared : typeByName(name);
    };
    const loadText = async (name) => {
      const text = await (await find(name))?.text();
      if (text === undefined) return null;
      const type = typeOf(name);
      if (!type) return text;
      return sanitize(
        text,
        type === "image/svg+xml" ? type : "application/xhtml+xml",
        sidecars,
      );
    };
    engine = new EPUB({
      loadText,
      loadBlob: async (name) => (await find(name))?.blob(),
      getSize: () => 0,
    });
    await engine.init();
    return new Publication(engine, async (name) => {
      const type = typeOf(name);
      if (!type) return null;
      const text = await loadText(name);
      if (!text) throw new Error(UNREADABLE);
      return new DOMParser().parseFromString(text, type);
    });
  }

  constructor(engine, parse) {
    if (engine.rendition?.layout === "pre-paginated")
      throw new Error("Fixed-layout EPUBs are not supported in this version.");
    this.#engine = engine;
    const { spine } = engine.resources;
    const items = spine.map(({ idref }) => engine.resources.getItemByID(idref));
    const present = items.filter(Boolean);
    const inTurn = takeTurns();
    this.sections = engine.sections.map(
      (source, index) => new Section(source, present[index], parse, inTurn),
    );
    if (!this.sections.length)
      throw new Error("This publication has no readable sections.");
    let number = 0;
    this.#numbers = items.map((item) => (item ? number++ : null));
    this.contents = flatten(engine.toc ?? []);
    // A title given in several languages arrives as a map; the first is the main one.
    const { title } = engine.metadata;
    const main =
      title && typeof title === "object" ? Object.values(title)[0] : title;
    this.title = typeof main === "string" ? main : null;
    this.dir = engine.dir;
    engine.transformTarget.addEventListener("load", ({ detail }) => {
      if (detail.isScript) detail.allow = false;
    });
    engine.transformTarget.addEventListener("data", ({ detail }) => {
      if (detail.type === "text/css")
        detail.data = Promise.resolve(detail.data).then((css) =>
          adaptStyles(css),
        );
    });
  }
  /** Where a link leads, as `{ index, anchor }`, or null when it names nothing
   * in the reading order. */
  resolveHref(href) {
    return this.#target(this.#engine.resolveHref(href));
  }
  resolveCFI(cfi) {
    return this.#target(this.#engine.resolveCFI(cfi));
  }
  #target(resolved) {
    const index = this.#numbers[resolved?.index] ?? null;
    return index === null ? null : { index, anchor: resolved.anchor };
  }
  destroy() {
    this.#engine.destroy();
  }
}

function flatten(items) {
  const contents = [];
  const pending = items.map((item) => ({ item, depth: 0 })).reverse();
  while (pending.length && contents.length < 3000) {
    const { item, depth } = pending.pop();
    contents.push({
      label: String(item.label || "Untitled").slice(0, 300),
      href: item.href ?? "",
      depth,
    });
    if (depth < 20)
      for (const child of [...(item.subitems ?? [])].reverse())
        pending.push({ item: child, depth: depth + 1 });
  }
  return contents;
}

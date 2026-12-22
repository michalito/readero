import * as CFI from "./foliate/epubcfi.js";

// Geometric anchors retain a proportional point within standalone SVG artwork.
const svgPositions = new WeakMap();

export function rangeAt(doc, x = 24, y = 24) {
  const root = doc.documentElement;
  if (root?.localName === "svg") {
    const range = doc.createRange();
    range.selectNodeContents(root);
    const rect = root.getBoundingClientRect();
    if (rect.height)
      svgPositions.set(
        range,
        Math.max(0, Math.min(1, (y - rect.top) / rect.height)),
      );
    return range;
  }
  const range = doc.caretRangeFromPoint?.(x, Math.max(1, y));
  if (
    range?.startContainer.nodeType === Node.TEXT_NODE &&
    range.startContainer.textContent.trim()
  ) {
    const rect = rangeRect(range);
    if (rect?.height && rect.bottom >= y - 2 && rect.top <= y + 60)
      return range;
  }
  const walker = doc.createTreeWalker(
    doc.body ?? doc.documentElement,
    NodeFilter.SHOW_TEXT,
    {
      acceptNode: (node) =>
        node.textContent.trim() && !node.parentElement.closest("script,style")
          ? NodeFilter.FILTER_ACCEPT
          : NodeFilter.FILTER_REJECT,
    },
  );
  let node,
    last = null;
  while ((node = walker.nextNode())) {
    const block = doc.createRange();
    block.selectNodeContents(node);
    const rect = block.getBoundingClientRect();
    if (!rect.height) continue;
    last = node;
    if (rect.bottom < y) continue;
    // Find the first character on the visible line without treating source
    // whitespace or an illustration as the start of the whole chapter.
    let low = 0,
      high = node.length;
    while (low < high) {
      const mid = Math.floor((low + high) / 2);
      const point = doc.createRange();
      point.setStart(node, mid);
      point.setEnd(node, Math.min(mid + 1, node.length));
      if (point.getBoundingClientRect().bottom < y) low = mid + 1;
      else high = mid;
    }
    const point = doc.createRange();
    point.setStart(node, Math.min(low, node.length));
    point.collapse(true);
    return point;
  }
  if (!last) return null;
  const fallback = doc.createRange();
  fallback.setStart(last, 0);
  fallback.collapse(true);
  return fallback;
}

// DOM Range offsets are UTF-16 code units. Cache text positions by document;
// typography and image layout do not change this index.
const textIndexes = new WeakMap();
export function textIndex(root) {
  let index = textIndexes.get(root);
  if (index) return index;
  const doc = root.ownerDocument ?? root;
  const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: (node) =>
      node.parentElement?.closest("script,style")
        ? NodeFilter.FILTER_REJECT
        : NodeFilter.FILTER_ACCEPT,
  });
  const entries = [],
    offsets = new WeakMap();
  let length = 0,
    node;
  while ((node = walker.nextNode())) {
    offsets.set(node, length);
    entries.push({ node, offset: length });
    length += node.length;
  }
  index = {
    entries,
    offsets,
    length,
    get text() {
      return (this.joined ??= entries.map(({ node }) => node.data).join(""));
    },
  };
  textIndexes.set(root, index);
  return index;
}
export const textRoot = (doc) => doc.body ?? doc.documentElement;
function textPoint(range) {
  if (range.startContainer.nodeType === Node.TEXT_NODE)
    return { node: range.startContainer, offset: range.startOffset };
  const root = range.startContainer;
  const child = root.childNodes[range.startOffset];
  const entries = textIndex(child ?? root).entries;
  const entry = child ? entries[0] : entries.at(-1);
  if (child?.nodeType === Node.TEXT_NODE) return { node: child, offset: 0 };
  return entry
    ? { node: entry.node, offset: child ? 0 : entry.node.length }
    : null;
}
function rangeInBlock(block, offset) {
  const index = textIndex(block);
  const entry =
    index.entries.find((e) => e.offset + e.node.length > offset) ??
    index.entries.at(-1);
  if (!entry) return block;
  const range = block.ownerDocument.createRange();
  range.setStart(
    entry.node,
    Math.max(0, Math.min(entry.node.length, offset - entry.offset)),
  );
  range.collapse(true);
  return range;
}

function matchesQuote(range, locator, doc) {
  if (!locator.quote) return true; // Legacy locators may have no quote.
  const point = textPoint(range);
  if (!point) return false;
  const { offsets, text } = textIndex(textRoot(doc));
  const offset = offsets.get(point.node);
  if (offset === undefined) return false;
  const start = offset + point.offset - (locator.quote_offset ?? 0);
  return start >= 0 && text.startsWith(locator.quote, start);
}

const proportion = (fraction) => Math.max(0, Math.min(1, fraction || 0));

/** Names a position. Without text to quote there is only a height within the
 * chapter: `range` is null for a page of pictures, and an unreadable chapter
 * has nothing of its own to name. */
export function locatorFor(book, index, range, fraction = 0) {
  const chapter = book.sections[index];
  if (!chapter) return null;
  const geometric = {
    version: 1,
    kind: "reflow",
    href: chapter.id,
    cfi: "",
    section: index,
    fraction: chapter.unreadable
      ? 0
      : proportion(svgPositions.get(range) ?? fraction),
    quote: "",
    quote_offset: 0,
    block: "",
    block_offset: null,
  };
  // A CFI cannot express a point within artwork that is the whole document.
  if (
    !range ||
    chapter.unreadable ||
    range.startContainer === range.startContainer.ownerDocument.documentElement
  )
    return geometric;
  const anchor = range.cloneRange();
  anchor.collapse(true);
  const point = textPoint(anchor);
  const element =
    anchor.startContainer.nodeType === Node.ELEMENT_NODE
      ? anchor.startContainer
      : anchor.startContainer.parentElement;
  const block = element?.closest("[data-reader-block]");
  let quote = "",
    quoteOffset = 0,
    blockOffset = null;
  if (point) {
    let begin = Math.max(0, point.offset - 32);
    let end = Math.min(point.node.length, point.offset + 128);
    if (/[\uDC00-\uDFFF]/.test(point.node.textContent[begin] ?? "")) begin--;
    if (/[\uDC00-\uDFFF]/.test(point.node.textContent[end] ?? "")) end++;
    quote = point.node.textContent.slice(begin, end);
    quoteOffset = point.offset - begin;
    const whole = textIndex(textRoot(point.node.ownerDocument));
    const position = whole.offsets.get(point.node);
    if (position !== undefined && whole.length)
      fraction = (position + point.offset) / whole.length;
    if (block) {
      const position = textIndex(block).offsets.get(point.node);
      if (position !== undefined) blockOffset = position + point.offset;
    }
  }
  return {
    ...geometric,
    cfi: CFI.joinIndir(chapter.cfi, CFI.fromRange(anchor)),
    fraction: proportion(fraction),
    quote,
    quote_offset: quoteOffset,
    block: block?.id ?? "",
    block_offset: blockOffset,
  };
}

export function resolveLocator(book, locator, changed = false) {
  if (!locator)
    return {
      index: Math.max(
        0,
        book.sections.findIndex((s) => s.linear !== "no"),
      ),
      anchor: () => 0,
      recovery: "start",
    };
  const resourceIndex = book.sections.findIndex((s) => s.id === locator.href);
  let resolved;
  try {
    resolved = locator.cfi ? book.resolveCFI(locator.cfi) : null;
  } catch {
    /* Repair below. */
  }
  // Resource identity wins over a stale spine index after chapter insertion.
  const index =
    resourceIndex >= 0
      ? resourceIndex
      : Math.min(Math.max(0, locator.section ?? 0), book.sections.length - 1);
  const result = {
    index,
    recovery: "cfi",
    anchor: (doc) => {
      if (!locator.cfi && !locator.quote && !locator.block) {
        result.recovery = "fraction";
        return proportion(locator.fraction);
      }
      const block = locator.block ? doc.getElementById(locator.block) : null;
      if (!changed && resolved?.index === index) {
        try {
          const range = resolved.anchor(doc);
          const element =
            range?.startContainer.nodeType === Node.ELEMENT_NODE
              ? range.startContainer
              : range?.startContainer.parentElement;
          if (
            range &&
            matchesQuote(range, locator, doc) &&
            (!locator.block ||
              element?.closest("[data-reader-block]")?.id === locator.block)
          )
            return range;
        } catch {
          /* Repair below. */
        }
      }
      if (block) {
        result.recovery = "block";
        return Number.isInteger(locator.block_offset)
          ? rangeInBlock(block, locator.block_offset)
          : block;
      }
      const root = textRoot(doc);
      const { text, length } = textIndex(root);
      if (locator.quote) {
        const offset = text.indexOf(locator.quote);
        if (offset >= 0 && text.indexOf(locator.quote, offset + 1) < 0) {
          result.recovery = "quote";
          return rangeInBlock(root, offset + (locator.quote_offset ?? 0));
        }
      }
      result.recovery = "approximate";
      // A text fraction provides a nearby passage after a destructive edit.
      return length
        ? rangeInBlock(root, Math.floor(length * proportion(locator.fraction)))
        : proportion(locator.fraction);
    },
  };
  return result;
}

/** What is drawn at a place: the place itself if anything is, or else the next
 * visible thing, as an element or a range. A place is often a point between two
 * elements or at white space that collapses, and its container can be the whole
 * chapter. */
export function drawnAt(place) {
  // The box of a link or a span is its line of text; a picture in it is taller.
  if (place?.nodeType) {
    const contents = place.ownerDocument.createRange();
    contents.selectNodeContents(place);
    const { top, height } = contents.getBoundingClientRect();
    return height && top < place.getBoundingClientRect().top ? contents : place;
  }
  if (!place?.startContainer || svgPositions.has(place)) return place;
  if (place.getBoundingClientRect().height) return place;
  const { startContainer, startOffset } = place;
  if (startContainer.nodeType === Node.TEXT_NODE)
    return (
      drawnText(startContainer, startOffset) ?? startContainer.parentElement
    );
  for (
    let next = startContainer.childNodes[startOffset];
    next;
    next = next.nextSibling
  ) {
    const drawn = next.nodeType === Node.TEXT_NODE ? drawnText(next, 0) : next;
    if (drawn?.getBoundingClientRect?.().height) return drawn;
  }
  return startContainer;
}

/** The first text drawn from an offset on. Usually that is the next character,
 * but any amount of white space can collapse before it. */
function drawnText(node, offset) {
  const range = node.ownerDocument.createRange();
  range.setStart(node, offset);
  for (let length = 1; ; length *= 8) {
    range.setEnd(node, Math.min(node.length, offset + length));
    if (range.getBoundingClientRect().height) return range;
    if (offset + length >= node.length) return null;
  }
}

/** Where a place is drawn: a range, usually collapsed, or an element. */
export function rangeRect(anchor) {
  const fraction = svgPositions.get(anchor);
  if (fraction === undefined) return drawnAt(anchor)?.getBoundingClientRect?.();
  const rect = anchor.startContainer.getBoundingClientRect();
  return new DOMRect(
    rect.left,
    rect.top + fraction * rect.height,
    rect.width,
    1,
  );
}

/** The place of the first picture between two heights of a page, or null. */
export function pictureBetween(doc, top, bottom) {
  for (const picture of doc.querySelectorAll("img,video,:not(svg *)>svg")) {
    const rect = picture.getBoundingClientRect();
    if (!rect.height || rect.bottom <= top || rect.top >= bottom) continue;
    const range = doc.createRange();
    range.setStartBefore(picture);
    return range;
  }
  return null;
}

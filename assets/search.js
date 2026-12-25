import { locatorFor } from "./anchors.js";

const yieldTask = () => new Promise((resolve) => setTimeout(resolve, 0));
const blocks =
  "p,div,li,dt,dd,blockquote,h1,h2,h3,h4,h5,h6,pre,td,th,figcaption";

/** The match with a few words around it. Words are kept whole, unless there is
 * no space to cut at. */
function excerpt(text, start, end) {
  const from = Math.max(0, start - 32);
  const to = Math.min(text.length, end + 72);
  let before = text.slice(from, start);
  let after = text.slice(end, to);
  if (from > 0) {
    const whole = (text[from - 1] + before).match(/^\S*\s(.*)$/su);
    before = `…${whole ? whole[1] : before.replace(/^[\uDC00-\uDFFF]/, "")}`;
  }
  if (to < text.length) {
    const whole = (after + text[to]).match(/^(.*)\s/su);
    after = `${whole ? whole[1] : after.replace(/[\uD800-\uDBFF]$/, "")}…`;
  }
  return (before + text.slice(start, end) + after).replace(/\s+/g, " ").trim();
}

/** Search a chapter's text stream, retaining UTF-16 offsets into the DOM. */
export async function searchRanges(
  doc,
  query,
  limit = 500,
  cancelled = () => false,
) {
  if (!query.trim() || !(doc?.body ?? doc?.documentElement) || limit <= 0)
    return [];
  const walker = doc.createTreeWalker(
    doc.body ?? doc.documentElement,
    NodeFilter.SHOW_TEXT,
  );
  const entries = [],
    chunks = [];
  let node,
    length = 0,
    visited = 0,
    previousBlock;
  while ((node = walker.nextNode())) {
    if (++visited % 1000 === 0) {
      await yieldTask();
      if (cancelled()) return [];
    }
    if (!node.length || node.parentElement?.closest("script,style")) continue;
    const block = node.parentElement?.closest(blocks);
    // Adjacent blocks must not accidentally become one word. Inline elements
    // within a block remain contiguous, including words split by emphasis.
    if (entries.length && block !== previousBlock) {
      chunks.push("\n");
      length++;
    }
    previousBlock = block;
    entries.push({ node, offset: length });
    chunks.push(node.textContent);
    length += node.length;
  }
  if (cancelled()) return [];
  const text = chunks.join("");
  const matcher = new RegExp(
    query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"),
    "giu",
  );
  const pointAt = (offset, end = false) => {
    let low = 0,
      high = entries.length;
    while (low < high) {
      const mid = Math.floor((low + high) / 2);
      if (
        entries[mid].offset < offset ||
        (!end && entries[mid].offset === offset)
      )
        low = mid + 1;
      else high = mid;
    }
    const entry = entries[Math.max(0, low - 1)];
    return [entry.node, Math.min(entry.node.length, offset - entry.offset)];
  };
  const results = [];
  let match;
  while (results.length < limit && (match = matcher.exec(text))) {
    const range = doc.createRange();
    range.setStart(...pointAt(match.index));
    range.setEnd(...pointAt(match.index + match[0].length, true));
    results.push({
      range,
      label: excerpt(text, match.index, matcher.lastIndex),
    });
  }
  return results;
}

/** Always finish the active search, including empty or unreadable sections.
 * However many sections fail, `onError` is called once. */
export async function searchBook(book, query, update, cancelled, onError) {
  const items = [];
  let failed = false;
  try {
    if (!query.trim()) return;
    for (let index = 0; index < book.sections.length; index++) {
      if (cancelled()) return;
      try {
        const doc = await book.sections[index].createDocument();
        if (cancelled()) return;
        const matches = await searchRanges(
          doc,
          query,
          500 - items.length,
          cancelled,
        );
        if (cancelled()) return;
        for (const { label, range } of matches) {
          const locator = locatorFor(book, index, range);
          if (locator) items.push({ label, locator });
        }
      } catch (error) {
        if (cancelled()) return;
        if (!failed) onError(error);
        failed = true;
      }
      if (items.length >= 500) break;
      update({ type: "search", query, items: items.slice(), complete: false });
      await yieldTask();
    }
  } finally {
    if (!cancelled())
      update({ type: "search", query, items: items.slice(), complete: true });
  }
}

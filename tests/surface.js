// What the reading surface promises about the reading position, with a
// publication held in memory and real views in WebKit.
(async () => {
  const { Publication } = await import("readero://app/publication.js");
  const { Surface } = await import("readero://app/surface.js");
  const { locatorFor } = await import("readero://app/anchors.js");
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const checks = {};
  const XHTML = "http://www.w3.org/1999/xhtml";
  const palette = document.documentElement.dataset.palette;
  /** Any excerpt of a passage names it, so that none is taken for another. */
  const passage = (n, p) => {
    const name = `${n}.${String(p).padStart(2, "0")}`;
    return `<p id="p${p}">Passage ${name} leaves room to think; after ${name} comes more than ${name} has said.</p>`;
  };
  const chapter = (n) =>
    `<html xmlns="${XHTML}"><head><title>t</title></head><body><h1>Chapter ${n}</h1>${Array.from({ length: 40 }, (_, p) => passage(n, p)).join("")}</body></html>`;
  const count = 8;
  const each = (text) =>
    Array.from({ length: count }, (_, n) => text(n)).join("");
  const files = {
    "META-INF/container.xml":
      '<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="p.opf" media-type="application/oebps-package+xml"/></rootfiles></container>',
    "p.opf": `<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="i"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="i">x</dc:identifier><dc:title>T</dc:title></metadata><manifest>${each((n) => `<item id="c${n}" href="c${n}.xhtml" media-type="application/xhtml+xml"/>`)}</manifest><spine>${each((n) => `<itemref idref="c${n}"/>`)}</spine></package>`,
  };
  for (let n = 0; n < count; n++) files[`c${n}.xhtml`] = chapter(n);
  // Text wrapped in its source, and a picture taller than the window.
  const wrapped = (p) =>
    `<p id="w${p}">Wrapped ${p} begins\n        and goes on to its ${"many ".repeat(p === 15 ? 900 : 30)}\n${" ".repeat(500)}words ${p}.</p>`;
  const picture = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="400" height="2000"><rect width="400" height="2000"/></svg>')}`;
  files["c1.xhtml"] = files["c1.xhtml"].replace(
    "</body>",
    `${Array.from({ length: 20 }, (_, p) => wrapped(p)).join("")}<div id="figure"><img src="${picture}" style="height:2000px"/></div><p>Between the pictures.</p><table id="cell"><tr><td style="padding:60px"><img src="${picture}" style="height:2000px;width:80px"/></td></tr></table><p>Between them again.</p><p><a id="linked"><img src="${picture}" style="height:2000px"/></a></p><p>After the pictures.</p></body>`,
  );
  const settings = {
    mode: "scroll",
    font: "serif",
    font_size: 20,
    line_height: 1.6,
    width: 640,
    palette: "light",
  };
  const missing = new Set();
  let slow = null;
  const surfaces = [];
  const surfaceFor = async (changes = {}) => {
    const root = document.createElement("div");
    root.style.cssText =
      "position:fixed;left:-1000px;top:0;width:760px;height:560px";
    document.body.append(root);
    const sent = [];
    const publication = await Publication.open(async (name) => {
      if (name === slow) await wait(4000);
      return Object.hasOwn(files, name) && !missing.has(name)
        ? new Response(files[name])
        : null;
    });
    const surface = new Surface(publication, {
      root,
      revision: "r",
      settings: { ...settings, ...changes },
      siblings: false,
      send: (message) => sent.push(message),
    });
    const quiet = async () => {
      for (let calm = 0; calm < 3; ) {
        await wait(30);
        calm = surface.diagnostics().stable ? calm + 1 : 0;
      }
      return surface.diagnostics();
    };
    const close = () => {
      surface.command({ type: "dispose" });
      root.remove();
    };
    surfaces.push(close);
    return { surface, publication, root, sent, quiet, close };
  };
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  /** Whether the words a locator quotes are on screen, found by their text
   * alone and not through the geometry under test. */
  const wordsOnScreen = (root, { quote, quote_offset }) => {
    const view = root.getBoundingClientRect();
    const docs = [...root.querySelectorAll(".chapter")].map(
      (frame) => frame.contentDocument,
    );
    const pages = root.querySelector("foliate-paginator");
    if (pages) docs.push(...pages.getContents().map(({ doc }) => doc));
    return docs.some((doc) => {
      const walker = doc.createTreeWalker(doc.body, NodeFilter.SHOW_TEXT);
      for (let node; (node = walker.nextNode()); ) {
        const at = node.data.indexOf(quote);
        if (at < 0) continue;
        const range = doc.createRange();
        // A place can be the end of its text.
        const offset = Math.min(at + quote_offset, node.length - 1);
        range.setStart(node, offset);
        range.setEnd(node, offset + 1);
        const rect = range.getBoundingClientRect();
        const frame = doc.defaultView.frameElement.getBoundingClientRect();
        const [x, y] = [frame.left + rect.left, frame.top + rect.top];
        return (
          rect.height > 0 &&
          x >= view.left &&
          x < view.right &&
          y >= view.top &&
          y < view.bottom
        );
      }
      return false;
    });
  };
  const notices = (sent) => sent.filter(({ type }) => type === "notice");
  try {
    // A place found in one view is the same place in the other.
    const first = await surfaceFor();
    await first.surface.open(null, false);
    await first.surface.command({ type: "href", href: "c3.xhtml#p17" });
    const place = (await first.quiet()).locator;
    checks.link_arrives_at_its_target =
      place.section === 3 && place.quote.startsWith("Passage 3.17");
    let kept = true;
    for (const change of [
      { font_size: 27 },
      { mode: "pages" },
      { font_size: 15, width: 500 },
      { palette: "dark" },
      { mode: "scroll" },
      { font: "publisher" },
    ]) {
      first.surface.command({
        type: "settings",
        settings: { ...settings, ...change },
      });
      const now = await first.quiet();
      kept &&=
        same(now.locator, place) &&
        now.anchorVisible &&
        wordsOnScreen(first.root, place);
    }
    checks.appearance_and_view_keep_the_exact_place = kept;

    // Every page read in Pages is where Scroll continues, and the reverse.
    const lost = [];
    await first.surface.command({ type: "href", href: "c2.xhtml" });
    for (let turns = 0; turns < 8; turns++) {
      const mode = turns % 2 ? "scroll" : "pages";
      first.surface.command({
        type: "settings",
        settings: { ...settings, mode },
      });
      await first.quiet();
      await first.surface.command({ type: "next" });
      const read = (await first.quiet()).locator;
      first.surface.command({
        type: "settings",
        settings: { ...settings, mode: turns % 2 ? "pages" : "scroll" },
      });
      await first.quiet();
      if (!wordsOnScreen(first.root, read)) lost.push(`${mode} ${read.cfi}`);
    }
    checks.pages_and_scroll_continue_from_each_other = lost.join() === "";
    first.surface.command({ type: "settings", settings });
    await first.quiet();

    // A place near the end cannot reach the top edge, and is kept all the same.
    await first.surface.command({ type: "href", href: "c7.xhtml#p38" });
    const near = (await first.quiet()).locator;
    checks.diagnostics_count_only_tall_chapters =
      first.surface.diagnostics().tall === first.surface.diagnostics().mounted;
    checks.link_near_the_end_keeps_its_target =
      near.section === 7 && near.quote.startsWith("Passage 7.38");
    await first.surface.command({ type: "goto", locator: place });

    // White space that collapses in the page is not drawn anywhere itself.
    const source = await first.publication.sections[1].createDocument();
    const spaces = source.createRange();
    const text = source.getElementById("w15").firstChild;
    spaces.setStart(text, text.data.indexOf("words 15") - 499);
    const undrawn = locatorFor(first.publication, 1, spaces);
    const missed = [];
    for (const mode of ["pages", "scroll"]) {
      const reopened = await surfaceFor({ mode });
      await reopened.surface.open(undrawn, false);
      await reopened.quiet();
      // Its excerpt starts before it; the words after it have to be there.
      const words = { quote: "words 15", quote_offset: 0 };
      if (!wordsOnScreen(reopened.root, words)) missed.push(mode);
      reopened.close();
    }
    checks.place_in_collapsed_space_opens_at_its_words = missed.join() === "";

    // A picture that fills the screen is the place, not the words after it,
    // also when it is narrow or set in from the edges.
    const drifted = [];
    for (const id of ["figure", "cell", "linked"]) {
      await first.surface.command({ type: "href", href: `c1.xhtml#${id}` });
      await first.quiet();
      for (const mode of ["pages", "scroll"]) {
        first.surface.command({
          type: "settings",
          settings: { ...settings, mode },
        });
        await first.quiet();
      }
      const chapter = [...first.root.querySelectorAll(".chapter")].find(
        ({ contentDocument }) => contentDocument.getElementById(id),
      );
      const { top, height } = chapter.contentDocument
        .querySelector(`#${id} img`)
        .getBoundingClientRect();
      const offset =
        chapter.getBoundingClientRect().top +
        top -
        first.root.getBoundingClientRect().top;
      if (height !== 2000 || offset < -5 || offset > 100)
        drifted.push(`${id} ${offset}`);
    }
    checks.tall_picture_is_a_place_of_its_own = drifted.join() === "";
    await first.surface.command({ type: "goto", locator: place });

    // Several quick changes end in the last one, without showing the others.
    let shown = 0;
    const views = new MutationObserver((changes) => {
      shown += changes.length;
    });
    views.observe(first.root, { childList: true });
    for (const change of [
      { mode: "pages" },
      { mode: "scroll", font_size: 30 },
      { mode: "pages", font_size: 31 },
      { mode: "scroll", font_size: 32 },
    ])
      first.surface.command({
        type: "settings",
        settings: { ...settings, ...change },
      });
    const last = await first.quiet();
    views.disconnect();
    checks.only_the_latest_change_is_laid_out = shown === 0;
    checks.latest_of_quick_changes_wins =
      last.mode === "scroll" &&
      same(last.locator, place) &&
      getComputedStyle(
        first.root.querySelector(".chapter").contentDocument.body,
      ).fontSize === "32px" &&
      first.root.querySelectorAll(".continuous,foliate-paginator").length === 1;

    // What fails is reported, and nothing about the place changes.
    const load = first.publication.sections[7].load;
    first.publication.sections[7].load = async () => {
      throw new Error("No such luck.");
    };
    first.surface.command({ type: "href", href: "c7.xhtml" });
    await first.quiet();
    checks.failed_navigation_is_reported =
      notices(first.sent).at(-1)?.message === "No such luck.";
    checks.failed_navigation_keeps_the_place =
      same(await first.surface.checkpoint(), place) &&
      first.root.querySelectorAll(".chapter").length > 0;
    first.publication.sections[7].load = load;
    await first.surface.command({ type: "href", href: "c7.xhtml" });
    checks.reading_continues_after_a_failure =
      (await first.quiet()).locator.section === 7;
    const heard = first.sent.length;
    first.surface.command({ type: "href", href: "nowhere.xhtml" });
    first.surface.command({
      type: "passage",
      locator: place,
      passage: { cfi: place.cfi, href: "other.xhtml", quote: "x" },
    });
    await first.quiet();
    checks.unresolved_passage_is_reported_in_place =
      first.sent.length === heard + 1 &&
      /relinking/.test(first.sent.at(-1).message) &&
      first.surface.diagnostics().locator.section === 7;

    // A turn that was asked for survives a change of view asked for with it.
    await first.surface.command({ type: "href", href: "c3.xhtml#p17" });
    first.surface.command({ type: "next" });
    first.surface.command({
      type: "settings",
      settings: { ...settings, mode: "pages" },
    });
    const turned = (await first.quiet()).locator;
    checks.turn_survives_a_change_of_view =
      turned.section > 3 || turned.fraction > place.fraction + 0.05;
    first.surface.command({ type: "settings", settings });
    await first.quiet();

    // Neither does scrolling that WebKit has not reported yet get lost.
    const scroll = async (distance) => {
      await first.surface.command({ type: "goto", locator: place });
      await first.quiet();
      first.root.querySelector(".continuous").scrollTop += distance;
    };
    const further = (locator) =>
      locator.section > 3 || locator.fraction > place.fraction + 0.02;
    await scroll(400);
    checks.checkpoint_includes_unreported_scrolling = further(
      await first.surface.checkpoint(),
    );
    await scroll(400);
    first.surface.command({
      type: "settings",
      settings: { ...settings, mode: "pages" },
    });
    checks.change_of_view_includes_unreported_scrolling = further(
      (await first.quiet()).locator,
    );
    first.surface.command({ type: "settings", settings });
    await first.quiet();

    // Closing does not wait for a chapter that takes its time.
    slow = "c0.xhtml";
    const before = first.surface.diagnostics().locator;
    first.surface.command({ type: "href", href: "c0.xhtml" });
    const asked = performance.now();
    const saved = await first.surface.checkpoint();
    checks.checkpoint_does_not_wait_for_a_slow_chapter =
      same(saved, before) && performance.now() - asked < 2500;
    first.root.querySelector(".continuous").scrollTop += 200;
    const scrolled = await first.surface.checkpoint();
    checks.checkpoint_includes_scrolling_during_a_jump =
      scrolled.section === before.section && !same(scrolled, before);
    slow = null;
    first.close();

    // Requests made while the document opens are carried out after it.
    const early = await surfaceFor();
    const opening = early.surface.open(place, false);
    early.surface.command({ type: "next" });
    early.surface.command({
      type: "settings",
      settings: { ...settings, mode: "pages" },
    });
    const opened = await opening;
    const later = await early.quiet();
    checks.requests_wait_for_opening =
      same(opened, place) &&
      later.mode === "pages" &&
      later.locator.section === 3 &&
      later.locator.fraction > place.fraction &&
      notices(early.sent).length === 0;
    early.close();

    for (const mode of ["scroll", "pages"]) {
      // A place in a chapter that cannot be read waits for it to come back.
      missing.add("c3.xhtml");
      const damaged = await surfaceFor({ mode });
      const found = await damaged.surface.open(place, false);
      await damaged.quiet();
      checks[`unreadable_chapter_keeps_the_saved_place_${mode}`] =
        same(found, place) &&
        same(await damaged.surface.checkpoint(), place) &&
        notices(damaged.sent).length === 0;
      damaged.surface.command({
        type: "settings",
        settings: { ...settings, mode, font_size: 24 },
      });
      checks[`unreadable_chapter_keeps_it_through_changes_${mode}`] = same(
        (await damaged.quiet()).locator,
        place,
      );
      for (let turns = 0; turns < 3; turns++)
        await damaged.surface.command({ type: "next" });
      checks[`reading_goes_on_from_an_unreadable_chapter_${mode}`] =
        (await damaged.quiet()).locator.section >= 4;
      damaged.close();
      const revised = await surfaceFor({ mode });
      checks[`unreadable_chapter_keeps_it_in_a_changed_source_${mode}`] = same(
        await revised.surface.open(place, true),
        place,
      );
      revised.close();
      missing.delete("c3.xhtml");

      // An edited source is located again, and the new place is saved.
      const original = files["c3.xhtml"];
      files["c3.xhtml"] = original.replace(
        /(<p id="p5">)/,
        "<p>Inserted.</p><p>Also inserted.</p>$1",
      );
      const edited = await surfaceFor({ mode });
      const moved = await edited.surface.open(place, true);
      checks[`changed_source_refreshes_the_place_${mode}`] =
        !same(moved, place) &&
        wordsOnScreen(edited.root, moved) &&
        moved.quote.startsWith("Passage 3.17");
      files["c3.xhtml"] = original.replace(/<p[^]*<\/p>/, "<p>Rewritten.</p>");
      const rewritten = await surfaceFor({ mode });
      const nearby = await rewritten.surface.open(place, false);
      checks[`missing_passage_is_announced_as_nearby_${mode}`] =
        nearby.section === 3 &&
        !nearby.quote.includes("3.17") &&
        notices(rewritten.sent).length === 1;
      files["c3.xhtml"] = original;
    }
  } finally {
    for (const close of surfaces) close();
    document.documentElement.dataset.palette = palette;
  }
  globalThis.readeroSurfaceChecks = checks;
})().catch((error) => {
  globalThis.readeroSurfaceChecks = {
    error: `${error} ${error?.stack ?? ""}`,
  };
});
void 0;

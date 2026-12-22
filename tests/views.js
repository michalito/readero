// The two reading views against real WebKit iframe layout; no mocked geometry.
(async () => {
  const { Continuous } = await import("readero://app/continuous.js");
  const { Paged } = await import("readero://app/paged.js");
  const { rangeAt, rangeRect, locatorFor, resolveLocator } = await import(
    "readero://app/anchors.js"
  );
  const { ImageInspector, prepareContent, handlesOwnKeys } = await import(
    "readero://app/interaction.js"
  );
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const checks = {};
  const appearance = {
    css: "body{font:20px/1.6 serif;margin:0} pre{width:100%;overflow:auto;max-height:200px} p{margin:0 0 20px}",
    width: 740,
  };
  const hostOf = (width, height) => {
    const host = document.createElement("div");
    host.style.cssText = `position:fixed;left:-1000px;top:0;width:${width}px;height:${height}px`;
    document.body.append(host);
    return host;
  };
  /** Pages held in memory, released only when no view uses them. */
  const pages = new Set();
  const bookOf = (contents, { delay = () => 0, type = "text/html" } = {}) => ({
    sections: contents.map((content, index) => {
      let users = 0;
      let page = null;
      return {
        id: `${index}.xhtml`,
        cfi: `epubcfi(/6/${2 * (index + 1)})`,
        load() {
          users++;
          return (page ??= (async () => {
            await delay(index);
            const url = URL.createObjectURL(new Blob([content], { type }));
            pages.add(url);
            return url;
          })());
        },
        unload() {
          users--;
          const released = page;
          released.then((url) => {
            if (users || page !== released) return;
            page = null;
            pages.delete(url);
            URL.revokeObjectURL(url);
          });
        },
      };
    }),
  });
  const settled = async (view) => {
    for (let quiet = 0; quiet < 2; quiet = view.settled ? quiet + 1 : 0)
      await wait(20);
  };
  const frames = (view) => [...view.element.querySelectorAll("iframe")];
  const mounted = (view) => view.contents().map(({ index }) => index);
  /** What the person sees at the top of the screen, measured from outside. */
  const visible = (view) => {
    const top = view.element.getBoundingClientRect().top + 24;
    const frame = frames(view).find(
      (frame) => frame.getBoundingClientRect().bottom > top,
    );
    const range = rangeAt(
      frame.contentDocument,
      120,
      top - frame.getBoundingClientRect().top,
    );
    const y = () =>
      frame.getBoundingClientRect().top + (range ? rangeRect(range).top : 0);
    return { y, before: y(), frame };
  };
  const stays = (seen) => Math.abs(seen.y() - seen.before) < 3;

  const host = hostOf(800, 600);
  let slow = -1;
  let broken = -1;
  let onSlow = null;
  const chapters = Array.from(
    { length: 16 },
    (_, index) =>
      `<html><head></head><body><img alt="A reading illustration"><pre>${"a long code sample ".repeat(200)}</pre>${Array.from({ length: 35 }, (_, n) => `<p>Section ${index}, passage ${n}: ${"Comfortable reading returns to the same passage. ".repeat(5)}</p>`).join("")}</body></html>`,
  );
  const reader = new Continuous(
    bookOf(chapters, {
      delay: async (index) => {
        if (index === broken) throw new Error("A broken chapter.");
        if (index !== slow) return;
        await wait(180);
        onSlow?.();
      },
    }),
    appearance,
    () => {},
  );
  host.append(reader.element);
  let moving = 0;
  let moved = 0;
  reader.addEventListener("moving", () => ++moving);
  reader.addEventListener("moved", () => ++moved);
  let peak = 0;
  const observe = new MutationObserver(() => {
    peak = Math.max(peak, frames(reader).length);
  });
  observe.observe(reader.element, { childList: true });
  const passage = (doc) => doc.querySelectorAll("p")[15];
  const atPassage = (view, index) => {
    const seen = view.position();
    return (
      seen.index === index &&
      /passage 15:/.test(seen.range.startContainer.textContent)
    );
  };
  try {
    slow = 1;
    await reader.goTo({ index: 0, anchor: passage });
    checks.place_is_shown_before_its_neighbors_load =
      atPassage(reader, 0) && !reader.settled && !mounted(reader).includes(1);
    await settled(reader);
    checks.neighbors_load_in_the_background =
      mounted(reader).join() === "0,1,2" && atPassage(reader, 0);
    checks.programmatic_go_to_is_not_movement = moving + moved === 0;

    // A chapter loads below while the person scrolls.
    slow = 6;
    await reader.goTo({ index: 4, anchor: passage });
    await wait(60);
    const start = reader.element.scrollTop;
    reader.element.scrollTop += 400;
    await wait(60);
    checks.scrolling_is_movement = moving > 0 && moved > 0;
    const scrolled = visible(reader);
    checks.scrolled_during_pending_load =
      !reader.settled && reader.element.scrollTop - start > 390;
    await settled(reader);
    checks.load_keeps_latest_scroll =
      stays(scrolled) && mounted(reader).join() === "2,3,4,5,6";
    checks.position_follows_the_person =
      reader.position().range.startContainer.data ===
      scrolled.frame.contentDocument.caretRangeFromPoint(
        120,
        scrolled.y() - scrolled.frame.getBoundingClientRect().top + 8,
      ).startContainer.data;

    // A chapter is inserted above, and the person moves in the same task as
    // its load completes, before WebKit delivers the scroll event.
    slow = 9;
    let latest;
    const movesBefore = moving;
    onSlow = () => {
      reader.element.scrollTop += 400;
      latest = visible(reader);
    };
    await reader.goTo({ index: 10, anchor: passage });
    await settled(reader);
    checks.undelivered_scroll_is_noticed = !!latest && moving > movesBefore;
    checks.insertion_above_keeps_scroll_before_event =
      stays(latest) && mounted(reader).join() === "8,9,10,11,12";
    onSlow = null;

    // A jump while neighbors of the previous place are still loading.
    slow = 4;
    await reader.goTo({ index: 3, anchor: passage });
    const quiet = moving + moved;
    await reader.goTo({ index: 12, anchor: passage });
    checks.jump_replaces_a_pending_load =
      atPassage(reader, 12) && !mounted(reader).includes(3);
    await wait(250);
    await settled(reader);
    checks.late_load_cannot_move_a_jump =
      atPassage(reader, 12) &&
      mounted(reader).join() === "10,11,12,13,14" &&
      frames(reader).length === 5 &&
      moving + moved === quiet;
    slow = 5;
    const pending = reader.goTo({ index: 5, anchor: passage });
    await wait(40);
    const waiting = moved;
    reader.element.scrollTop += 300;
    await wait(60);
    checks.scroll_during_a_pending_jump_is_reported =
      moved > waiting && reader.position().index >= 12;
    await pending;
    checks.pending_jump_still_arrives = atPassage(reader, 5);
    slow = -1;
    await reader.goTo({ index: 12, anchor: passage });
    await settled(reader);

    // Moving within loaded chapters shows them as they are.
    const kept = frames(reader)[2];
    await reader.goTo({ index: 12, anchor: () => 0 });
    await reader.goTo({ index: 13, anchor: passage });
    checks.jump_nearby_keeps_loaded_chapters =
      frames(reader).includes(kept) && atPassage(reader, 13);
    const scrolling = new Promise((resolve) =>
      reader.element.addEventListener("scroll", resolve, { once: true }),
    );
    reader.element.scrollTop += 90;
    await scrolling;
    await reader.goTo({ index: 13, anchor: () => 0 });
    const arrived = moved;
    await wait(60);
    checks.movement_before_a_jump_is_not_reported_after_it = moved === arrived;
    await reader.goTo({ index: 10, anchor: passage });
    await settled(reader);

    const still = moving + moved;
    const original = visible(reader);
    const doc = original.frame.contentDocument;
    const image = doc.querySelector("img");
    image.src =
      "data:image/svg+xml," +
      encodeURIComponent(
        '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="360"><rect width="400" height="360" fill="gray"/></svg>',
      );
    await image.decode();
    await wait(180);
    checks.delayed_image_keeps_passage = stays(original);
    host.style.width = "650px";
    await wait(180);
    checks.resize_keeps_passage = stays(original);
    const loaded = frames(reader);
    for (const size of [30, 14, 26, 20])
      reader.restyle({
        ...appearance,
        css: appearance.css.replace("20px", `${size}px`),
      });
    reader.restyle({ css: appearance.css.replace("20px", "28px"), width: 500 });
    await wait(180);
    await settled(reader);
    checks.restyle_keeps_passage =
      stays(original) &&
      getComputedStyle(doc.body).fontSize === "28px" &&
      original.frame.getBoundingClientRect().width === 500;
    checks.restyle_reloads_nothing = frames(reader).every((frame) =>
      loaded.includes(frame),
    );
    checks.layout_changes_are_not_movement = moving + moved === still;
    // Scrolling and a change of appearance before WebKit reports the scroll.
    reader.element.scrollTop += 500;
    const reached = visible(reader);
    reader.restyle({ ...appearance, width: 640 });
    await settled(reader);
    checks.restyle_keeps_undelivered_scroll = stays(reached);
    const turns = moved;
    const unturned = reader.position();
    reader.next();
    checks.turn_is_reported_at_once =
      moved === turns + 1 && reader.position().range !== unturned.range;
    await settled(reader);
    prepareContent(doc, () => {});
    checks.long_block_owns_keys =
      doc.querySelector("pre").tabIndex === 0 &&
      handlesOwnKeys(doc.querySelector("pre"));
    checks.image_keyboard_affordance =
      image.tabIndex === 0 && image.getAttribute("role") === "button";
    const inspector = new ImageInspector(host);
    inspector.open(image);
    checks.image_dialog_is_modal =
      inspector.dialog.getAttribute("aria-modal") === "true" &&
      reader.element.inert;
    checks.image_close_restores_focus =
      inspector.close() && !reader.element.inert && doc.activeElement === image;

    for (const index of [11, 13, 15, 14, 12, 9, 6, 2, 0, 13])
      await reader.goTo({ index, anchor: passage });
    for (let turns = 0; turns < 400; turns++) {
      const before = reader.element.scrollTop;
      reader.next();
      await wait(1);
      if (reader.element.scrollTop === before && reader.settled) break;
    }
    checks.scroll_reaches_the_last_chapter = reader.position().index === 15;
    // At the end of the book a larger window pushes the text down.
    const end = moving + moved;
    const lastRead = reader.position().range;
    const closing = visible(reader);
    host.style.height = "900px";
    await wait(120);
    checks.larger_window_at_the_end_is_not_movement =
      moving + moved === end && reader.position().range === lastRead;
    host.style.height = "600px";
    await wait(120);
    checks.smaller_window_returns_to_the_passage = stays(closing);
    host.style.height = "900px";
    await wait(120);
    const pushed = visible(reader);
    reader.element.scrollTop -= 100;
    reader.restyle({ ...appearance, width: 640 });
    await wait(120);
    checks.scrolling_after_that_is_not_undone =
      Math.abs(pushed.y() - pushed.before - 100) < 3;
    host.style.height = "600px";
    checks.transient_chapter_frames_bounded = peak <= 5;
    // A jump that fails must leave the chapters around the passage complete,
    // also when its chapter was loaded before the place proved missing.
    await reader.goTo({ index: 1, anchor: passage });
    await settled(reader);
    broken = 5;
    const refused = await reader.goTo({ index: 5, anchor: passage }).then(
      () => false,
      ({ message }) => message === "A broken chapter.",
    );
    await settled(reader);
    const complete = () =>
      atPassage(reader, 1) && mounted(reader).join() === "0,1,2,3";
    checks.failed_jump_leaves_no_gap = refused && complete();
    broken = -1;
    const lost = () => {
      throw new Error("No such place.");
    };
    const missed = await reader.goTo({ index: 9, anchor: lost }).then(
      () => false,
      () => true,
    );
    await settled(reader);
    checks.missing_place_leaves_no_gap = missed && complete();
    slow = 3;
    await reader.goTo({ index: 4, anchor: passage });
    await wait(60);
    reader.destroy();
    await wait(250);
    checks.destroy_releases_chapters =
      frames(reader).length === 0 && pages.size === 0;
  } finally {
    observe.disconnect();
    reader.destroy();
    host.remove();
  }

  // Short chapters must not keep the person from what comes after them.
  const shortHost = hostOf(700, 650);
  const page = (body) => `<html><head></head><body>${body}</body></html>`;
  const long = page("<p>Many words to read. </p>".repeat(40));
  const front = new Continuous(
    bookOf([
      long,
      ...["Title", "Copyright", "For my parents", "Epigraph", ""].map((text) =>
        page(`<p>${text}</p>`),
      ),
      long,
      ...Array.from({ length: 12 }, (_, n) => page(`<p>Aphorism ${n}.</p>`)),
    ]),
    appearance,
    () => {},
  );
  shortHost.append(front.element);
  /** Turns pages until the view stops moving. */
  const turn = async (step) => {
    for (let turns = 0, before; turns < 60; turns++) {
      before = visible(front);
      step();
      await wait(20);
      await settled(front);
      if (before.frame.isConnected && Math.abs(before.y() - before.before) < 1)
        return;
    }
  };
  try {
    await front.goTo({ index: 0, anchor: () => 0 });
    await turn(() => front.next());
    checks.short_chapters_do_not_end_the_book = mounted(front).at(-1) === 18;
    await turn(() => front.previous());
    checks.short_chapters_do_not_hide_the_beginning =
      front.element.scrollTop === 0 && mounted(front)[0] === 0;
    await front.goTo({ index: 5, anchor: () => 0 });
    await settled(front);
    checks.blank_chapter_can_be_shown = front.position().index >= 5;
    await front.goTo({ index: 7, anchor: () => 0 });
    await settled(front);
    const room = () =>
      frames(front).at(-1).getBoundingClientRect().bottom -
      front.element.getBoundingClientRect().bottom;
    await front.goTo({ index: 0, anchor: () => 0 });
    await settled(front);
    await front.goTo({ index: 14, anchor: () => 0 });
    await settled(front);
    checks.short_chapters_leave_a_screen_to_go_back_to =
      front.element.scrollTop >= 650;
    // Short chapters stay in view, so a gap between them would be read across.
    await front.goTo({ index: 8, anchor: () => 0 });
    await settled(front);
    await front
      .goTo({
        index: 2,
        anchor: () => {
          throw new Error("No such place.");
        },
      })
      .catch(() => {});
    await settled(front);
    checks.failed_jump_leaves_no_gap_between_short_chapters = mounted(
      front,
    ).every((index, at, all) => !at || index === all[at - 1] + 1);
    shortHost.style.height = "300px";
    await front.goTo({ index: 8, anchor: () => 0 });
    await settled(front);
    front.restyle({ ...appearance, css: "body{font:9px serif;margin:0}" });
    shortHost.style.height = "650px";
    await wait(100);
    await settled(front);
    checks.smaller_text_and_larger_window_load_more =
      mounted(front).at(-1) === 18 || room() >= 0;
  } finally {
    front.destroy();
    shortHost.remove();
  }

  // Below the last line of a chapter, the next one is being read.
  const gapHost = hostOf(700, 600);
  const spaced = new Continuous(
    bookOf([
      page('<p>The last line.</p><div style="height:300px"></div>'),
      page(
        `<p>The first line.</p>${"<p>More.</p>".repeat(40)}<div style="height:2000px"></div>`,
      ),
      long,
    ]),
    appearance,
    () => {},
  );
  gapHost.append(spaced.element);
  try {
    await spaced.goTo({ index: 0, anchor: () => 0 });
    await settled(spaced);
    spaced.element.scrollTop += 150;
    spaced.flush();
    checks.position_is_on_screen_between_chapters =
      spaced.position().index === 1 &&
      spaced.position().range.startContainer.data === "The first line.";
    spaced.element.scrollTop =
      frames(spaced)[1].offsetTop - spaced.element.offsetTop + 3000;
    spaced.flush();
    checks.position_does_not_run_ahead_of_the_screen =
      spaced.position().index === 1;
  } finally {
    spaced.destroy();
    gapHost.remove();
  }

  // Whatever the styles, a chapter that grows with its frame has to stop.
  const loopHost = hostOf(700, 600);
  const loop = new Continuous(
    bookOf([page('<p style="height:100vh;margin:20px 0">x</p>'), long]),
    { css: "body{margin:0;display:flow-root}", width: 700 },
    () => {},
  );
  loopHost.append(loop.element);
  try {
    await loop.goTo({ index: 0, anchor: () => 0 });
    await settled(loop);
    await wait(150);
    const height = frames(loop)[0].offsetHeight;
    await wait(150);
    checks.chapter_cannot_grow_without_end =
      height < 2000 && frames(loop)[0].offsetHeight === height;
  } finally {
    loop.destroy();
    loopHost.remove();
  }

  // Pictures have no words, but a height to come back to.
  const pictureHost = hostOf(700, 500);
  const picture = page('<div style="height:3000px;background:gray"></div>');
  const album = new Continuous(
    bookOf([picture, picture]),
    { css: "body{margin:0}", width: 700 },
    () => {},
  );
  pictureHost.append(album.element);
  try {
    await album.goTo({ index: 0, anchor: () => 0 });
    await settled(album);
    const before = album.element.scrollTop;
    album.element.scrollTop += 1200;
    album.flush();
    album.restyle({ css: "body{margin:0}", width: 600 });
    await wait(80);
    const { index, range, fraction } = album.position();
    const locator = locatorFor(
      bookOf([picture, picture]),
      index,
      range,
      fraction,
    );
    const place = album.element.scrollTop;
    await album.goTo({ index: 1, anchor: () => 0 });
    await album.goTo(
      resolveLocator({ sections: [{ id: "0.xhtml" }] }, locator),
    );
    checks.picture_page_returns_to_its_height =
      index === 0 &&
      Math.abs(place - before - 1200) < 3 &&
      Math.abs(album.element.scrollTop - place) < 3;
  } finally {
    album.destroy();
    pictureHost.remove();
  }

  const svgHost = hostOf(600, 500);
  const svgUrl = URL.createObjectURL(
    new Blob(
      [
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 800">\n<defs><linearGradient id="shade"><stop stop-color="gray"/></linearGradient></defs>\n<rect width="400" height="800" fill="url(#shade)"/><text x="20" y="40">Caption above the artwork</text>\n</svg>',
      ],
      { type: "image/svg+xml" },
    ),
  );
  const CFI = await import("readero://app/foliate/epubcfi.js");
  const svgBook = {
    sections: [
      {
        id: "image.svg",
        cfi: "epubcfi(/6/2)",
        load: async () => svgUrl,
        unload() {},
      },
    ],
    resolveCFI: (cfi) => ({
      index: 0,
      anchor: (doc) => CFI.toRange(doc, CFI.parse(cfi).slice(1)),
    }),
  };
  const svgReader = new Continuous(
    svgBook,
    { css: "svg{max-width:100%;height:auto}", width: 740 },
    () => {},
  );
  svgHost.append(svgReader.element);
  try {
    await svgReader.goTo({ index: 0, anchor: () => 0 });
    await wait(100);
    const frame = frames(svgReader)[0];
    const capture = svgReader.position();
    const locator = locatorFor(svgBook, capture.index, capture.range);
    const restored = resolveLocator(
      svgBook,
      JSON.parse(JSON.stringify(locator)),
    );
    checks.svg_chapter_has_locator =
      locator.href === "image.svg" &&
      !locator.cfi &&
      typeof restored.anchor(frame.contentDocument) === "number";
    const empty = new DOMParser().parseFromString(
      '<svg xmlns="http://www.w3.org/2000/svg"/>',
      "image/svg+xml",
    );
    const emptyLocator = locatorFor(svgBook, 0, rangeAt(empty), 0.4);
    checks.empty_svg_has_persistent_locator =
      emptyLocator.href === "image.svg" &&
      resolveLocator(svgBook, JSON.parse(JSON.stringify(emptyLocator))).anchor(
        empty,
      ) === 0.4;
    checks.svg_chapter_fits_aspect_ratio =
      Math.abs(
        frame.getBoundingClientRect().height -
          frame.getBoundingClientRect().width * 2,
      ) < 2;
    svgReader.element.scrollTop = 350;
    svgReader.flush();
    const middle = svgReader.position();
    const bookmark = JSON.parse(
      JSON.stringify(locatorFor(svgBook, 0, middle.range, middle.fraction)),
    );
    checks.svg_positions_are_distinct =
      bookmark.fraction > locator.fraction + 0.2;
    await svgReader.goTo({ index: 0, anchor: () => 0 });
    await svgReader.goTo(resolveLocator(svgBook, bookmark));
    checks.svg_bookmark_restores_position =
      Math.abs(svgReader.element.scrollTop - 350) < 2;
    // A newly constructed renderer exercises reopening from serialized state.
    const reopened = new Continuous(svgBook, { css: "", width: 740 }, () => {});
    svgHost.append(reopened.element);
    try {
      await reopened.goTo(resolveLocator(svgBook, bookmark));
      checks.svg_reopen_restores_position =
        Math.abs(reopened.element.scrollTop - 350) < 2;
    } finally {
      reopened.destroy();
    }
    svgHost.style.width = "400px";
    await wait(180);
    checks.svg_chapter_resizes =
      Math.abs(
        frame.getBoundingClientRect().height -
          frame.getBoundingClientRect().width * 2,
      ) < 2;
    svgReader.restyle({ css: "svg{height:auto}", width: 740 });
    await wait(100);
    checks.svg_chapter_keeps_anchor =
      Math.abs(svgReader.position().fraction - bookmark.fraction) < 0.005;
  } finally {
    svgReader.destroy();
    URL.revokeObjectURL(svgUrl);
    svgHost.remove();
  }
  // Pages, with standalone artwork and ordinary chapters in the spine.
  const pagesHost = hostOf(600, 500);
  const artwork =
    '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="800"><rect width="400" height="800" fill="gray"/></svg>';
  const cover = bookOf([artwork], { type: "image/svg+xml" }).sections[0];
  const text = bookOf([
    "",
    page("<p>After the cover.</p>"),
    page(
      `${"<p>Words to turn through, page after page.</p>".repeat(60)}<a href="#x">A distant link</a>`,
    ),
  ]).sections;
  const pagedBook = { sections: [cover, text[1], text[2]] };
  const paged = new Paged(
    pagedBook,
    { css: "body{font:20px/1.6 serif}", width: 500 },
    () => {},
  );
  const events = [];
  paged.addEventListener("moving", () => events.push("moving"));
  paged.addEventListener("moved", () => events.push(paged.position().fraction));
  pagesHost.append(paged.element);
  try {
    await Promise.race([
      paged.goTo({ index: 0, anchor: () => 0 }),
      wait(3000).then(() => {
        throw new Error("SVG paginator readiness timed out");
      }),
    ]);
    const at = () => paged.position();
    checks.pages_svg_ready =
      at().index === 0 && !!locatorFor(pagedBook, 0, at().range, at().fraction);
    checks.pages_svg_is_one_page = paged.element.pages === 3;
    const graphic = paged
      .contents()[0]
      .doc.querySelector("rect")
      .getBoundingClientRect();
    checks.pages_svg_fits_viewport =
      graphic.height <= 500 && graphic.width <= 600;
    pagesHost.style.width = "450px";
    await wait(100);
    checks.pages_svg_resize_keeps_page =
      paged.element.pages === 3 && at().index === 0;
    checks.pages_layout_is_not_movement = events.length === 0;
    await paged.next();
    checks.pages_svg_advances_to_html = at().index === 1;
    await paged.previous();
    checks.pages_html_returns_to_svg = at().index === 0;
    checks.pages_turn_across_chapters_is_one_move =
      events.join() === "0,0" && !!at().range;
    await paged.goTo({ index: 2, anchor: () => 0 });
    await paged.next();
    await paged.next();
    const read = at().range.startContainer;
    const count = events.length;
    const { doc } = paged.contents()[0];
    paged.restyle({ css: "body{font:28px/1.6 serif}", width: 400 });
    await wait(150);
    const shown = at().range;
    checks.pages_restyle_keeps_passage =
      paged.contents()[0].doc === doc &&
      getComputedStyle(doc.body).fontSize === "28px" &&
      shown.intersectsNode(read) &&
      events.length === count;
    pagesHost.style.left = "0";
    const link = doc.querySelector("a");
    paged.element.focusView();
    link.focus();
    await wait(150);
    checks.pages_focus_moves_the_person =
      events.length === count + 1 && at().range.intersectsNode(link);
  } finally {
    paged.destroy();
    pagesHost.remove();
  }
  checks.pages_close_before_they_open = (() => {
    const unopened = new Paged(pagedBook, { css: "", width: 500 }, () => {});
    unopened.destroy();
    return true;
  })();
  globalThis.readeroViewChecks = checks;
})().catch((error) => {
  globalThis.readeroViewChecks = { error: `${error} ${error?.stack ?? ""}` };
});
void 0;

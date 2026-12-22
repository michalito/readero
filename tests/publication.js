// Damaged and unusual publications, opened through the reader's own layers in
// real WebKit frames and under the page's real content policy.
(async () => {
  const { Publication, sanitize } = await import(
    "readero://app/publication.js"
  );
  const { adaptStyles, readingStyles } = await import(
    "readero://app/styles.js"
  );
  const { locatorFor, resolveLocator, textRoot } = await import(
    "readero://app/anchors.js"
  );
  const { Passages, UnresolvedPassage } = await import(
    "readero://app/passages.js"
  );
  const { searchBook } = await import("readero://app/search.js");
  const { Continuous } = await import("readero://app/continuous.js");
  const CFI = await import("readero://app/foliate/epubcfi.js");
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const checks = {};
  const XHTML = "http://www.w3.org/1999/xhtml";
  const page = (body, head = "") =>
    `<html xmlns="${XHTML}"><head><title>t</title>${head}</head><body>${body}</body></html>`;
  const chapter = (name) =>
    page(`<h1>${name}</h1>${`<p>The words of ${name}.</p>`.repeat(30)}`);
  /** A publication held in memory. `chapters` are [href, file, content]. */
  const files = ({ chapters, spine, extra = {}, items = "", at = "" }) => ({
    "META-INF/container.xml": `<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="${at}package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>`,
    [`${at}package.opf`]: `<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">x</dc:identifier><dc:title>A title</dc:title></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>${items}${chapters.map(([href, , , type = "application/xhtml+xml"], i) => `<item id="c${i}" href="${href}" media-type="${type}"/>`).join("")}</manifest><spine>${(spine ?? chapters.map((_, i) => `c${i}`)).map((id) => `<itemref idref="${id}"/>`).join("")}</spine></package>`,
    [`${at}nav.xhtml`]: `<html xmlns="${XHTML}" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>n</title></head><body><nav epub:type="toc"><ol>${chapters.map(([href], i) => `<li><a href="${href}">Entry ${i}</a></li>`).join("")}</ol></nav></body></html>`,
    ...Object.fromEntries(
      chapters
        .filter(([, , content]) => content !== null)
        .map(([, file, content]) => [at + file, content]),
    ),
    ...extra,
  });
  const reads = [];
  const open = (contents) =>
    Publication.open(async (name) => {
      reads.push(name);
      return Object.hasOwn(contents, name)
        ? new Response(contents[name])
        : null;
    });
  const plain = (n) => [`c${n}.xhtml`, `c${n}.xhtml`, chapter(`chapter ${n}`)];
  const leads = async (book, entry) => {
    const target = book.resolveHref(book.contents[entry].href);
    if (!target) return null;
    const doc = await book.sections[target.index].createDocument();
    return doc.querySelector("h1").textContent;
  };

  // A spine entry that names nothing must not shift what follows it.
  const chapters = [0, 1, 2].map(plain);
  const ghost = await open(
    files({ chapters, spine: ["c0", "nothing", "c1", "c2"] }),
  );
  checks.links_reach_their_chapter_past_a_broken_spine_entry =
    ghost.sections.length === 3 &&
    (await leads(ghost, 1)) === "chapter 1" &&
    (await leads(ghost, 2)) === "chapter 2";
  const last = await ghost.sections[2].createDocument();
  const range = last.createRange();
  range.setStart(last.querySelectorAll("p")[4].firstChild, 4);
  const place = locatorFor(ghost, 2, range);
  checks.positions_resolve_past_a_broken_spine_entry =
    ghost.resolveCFI(place.cfi)?.index === 2 &&
    resolveLocator(ghost, place).anchor(last).startContainer ===
      range.startContainer;
  checks.link_outside_the_reading_order_leads_nowhere =
    ghost.resolveHref("nav.xhtml") === null &&
    ghost.resolveHref("absent.xhtml") === null &&
    ghost.resolveHref("") === null;

  // Names are decoded once, whatever characters they hold.
  const odd = await open(
    files({
      at: "100% books/",
      chapters: [
        plain(0),
        ["100%25%20real.xhtml", "100% real.xhtml", chapter("percent")],
        ["Q%26A%2C%20one.xhtml", "Q&A, one.xhtml", chapter("reserved")],
        ["a%2520b.xhtml", "a%20b.xhtml", chapter("literal escape")],
        ["%CE%BB.xhtml", "λ.xhtml", chapter("greek")],
      ],
    }),
  );
  checks.contents_survive_a_literal_percent = odd.contents.length === 5;
  const names = [];
  for (let entry = 0; entry < 5; entry++)
    names.push(await leads(odd, entry).catch(String));
  checks.unusual_names_are_found =
    names.join() === "chapter 0,percent,reserved,literal escape,greek";

  // An unreadable chapter is shown as such and tried again later.
  const damaged = files({ chapters: [plain(0), plain(1), plain(2)] });
  const missing = damaged["c1.xhtml"];
  delete damaged["c1.xhtml"];
  const book = await open(damaged);
  const url = await book.sections[1].load();
  const standIn = new DOMParser().parseFromString(
    await (await fetch(url)).text(),
    "application/xhtml+xml",
  );
  checks.unreadable_chapter_has_a_page =
    book.sections[1].unreadable &&
    /couldn’t be read/.test(standIn.body.textContent);
  const within = standIn.createRange();
  within.setStart(standIn.querySelector("p").firstChild, 5);
  const somewhere = locatorFor(book, 1, within, 0.7);
  checks.unreadable_chapter_is_saved_without_its_notice =
    somewhere.href === "c1.xhtml" &&
    !somewhere.quote &&
    !somewhere.cfi &&
    somewhere.fraction === 0;
  book.sections[1].unload();
  await wait(0);
  damaged["c1.xhtml"] = missing;
  await book.sections[1].load();
  checks.unreadable_chapter_is_tried_again = !book.sections[1].unreadable;
  const restored = await book.sections[1].createDocument();
  const back = resolveLocator(book, somewhere);
  checks.saved_section_opens_at_its_start_without_a_notice =
    back.index === 1 &&
    back.anchor(restored) === 0 &&
    back.recovery !== "approximate";
  book.sections[1].unload();
  delete damaged["c1.xhtml"];
  const passages = new Passages(book, "r", () => {});
  const quoted = {
    kind: "reflow",
    quote: "The words",
    revision: "r",
    href: "c1.xhtml",
    cfi: place.cfi,
    start: 0,
    end: 9,
    prefix: "",
    suffix: "",
  };
  checks.passage_in_an_unreadable_chapter_can_be_retried = await passages
    .resolve(quoted, [])
    .then(
      () => false,
      (error) => !(error instanceof UnresolvedPassage),
    );
  const found = [];
  let failures = 0;
  await searchBook(
    book,
    "words",
    (update) => found.push(update),
    () => false,
    () => failures++,
  );
  checks.search_passes_an_unreadable_chapter =
    failures === 1 &&
    found.at(-1).complete &&
    found.at(-1).items.length === 60 &&
    found.at(-1).items.every(({ locator }) => locator.section !== 1);

  // Two views can overlap on a chapter while one replaces the other.
  reads.length = 0;
  const [first, second] = await Promise.all([
    book.sections[2].load(),
    book.sections[2].load(),
  ]);
  book.sections[2].unload();
  await wait(0);
  const alive = await fetch(second).then(
    () => true,
    () => false,
  );
  book.sections[2].unload();
  const again = await book.sections[2].load();
  checks.overlapping_loads_share_one_page =
    first === second &&
    alive &&
    reads.filter((name) => name === "c2.xhtml").length === 1 &&
    again === first;
  book.sections[2].unload();
  await wait(0);
  const reloaded = await book.sections[2].load();
  checks.released_chapter_loads_afresh = reloaded !== first;
  book.sections[2].unload();

  // Markup is recognised by the manifest, not only by its file name.
  const typed = await open(
    files({
      chapters: [
        [
          "part.xml",
          "part.xml",
          page('<h1>typed</h1><script>1</script><p onclick="1">x</p>'),
        ],
        [
          "old.html",
          "old.html",
          page("<h1>old</h1><p>x</p>"),
          "text/x-oeb1-document",
        ],
      ],
    }),
  );
  const part = await typed.sections[0].createDocument();
  checks.markup_is_sanitized_whatever_its_extension =
    !part.querySelector("script,[onclick]") &&
    !!part.querySelector("meta[http-equiv]");
  await typed.sections[1].load();
  checks.unknown_type_falls_back_to_the_name = !typed.sections[1].unreadable;
  typed.sections[1].unload();

  // Chapters that share a style sheet do not take it from each other.
  const live = new Set();
  const { createObjectURL, revokeObjectURL } = URL;
  URL.createObjectURL = (blob) => {
    const url = createObjectURL.call(URL, blob);
    live.add(url);
    return url;
  };
  URL.revokeObjectURL = (url) => {
    live.delete(url);
    revokeObjectURL.call(URL, url);
  };
  try {
    const linked = page(
      "<p>x</p>",
      '<link rel="stylesheet" type="text/css" href="s.css"/>',
    );
    const shared = await open(
      files({
        items: '<item id="s" href="s.css" media-type="text/css"/>',
        chapters: [
          ["a.xhtml", "a.xhtml", linked],
          ["b.xhtml", "b.xhtml", linked],
        ],
        extra: { "s.css": "p{color:red}" },
      }),
    );
    const [, kept] = await Promise.all(
      shared.sections.map((section) => section.load()),
    );
    shared.sections[0].unload();
    await wait(0);
    const sheet = (await (await fetch(kept)).text()).match(
      /blob:readero[^"]*/,
    )[0];
    checks.shared_stylesheet_outlives_one_of_its_chapters = live.has(sheet);
    shared.sections[1].unload();
    await wait(0);
    checks.released_chapters_leave_nothing_behind = live.size === 0;
    shared.destroy();
  } finally {
    Object.assign(URL, { createObjectURL, revokeObjectURL });
  }

  // Old markup without a namespace has one structure, loaded or not.
  const old = await open(
    files({
      chapters: [
        [
          "old.xhtml",
          "old.xhtml",
          "<html><head><title>t</title></head><body><table><tr><td>Cell</td></tr></table></body></html>",
        ],
      ],
    }),
  );
  const cell = async () =>
    CFI.fromRange(
      ((doc) => {
        const range = doc.createRange();
        range.selectNodeContents(doc.querySelector("td").firstChild);
        return range;
      })(await old.sections[0].createDocument()),
    );
  const unloaded = await cell();
  const displayed = new DOMParser().parseFromString(
    await (await fetch(await old.sections[0].load())).text(),
    "application/xhtml+xml",
  );
  checks.markup_without_a_namespace_keeps_one_structure =
    unloaded === (await cell()) &&
    CFI.toRange(displayed, CFI.parse(unloaded)).toString() === "Cell";
  old.sections[0].unload();

  // Styles.
  const adapt = (css) =>
    adaptStyles(css, { viewport: { innerWidth: 1000, innerHeight: 500 } });
  const scaled = (size) => `calc(${size} * var(--reader-text-scale,1))`;
  checks.viewport_units_become_pixels =
    adapt(
      "a{height:100vh;margin:-10vh 5.5vw .5vmin 1dvh;--x:calc(1e1VH + 2px)}",
    ) === "a{height:500px;margin:-50px 55px 2.5px 5px;--x:calc(50px + 2px)}";
  checks.type_sizes_can_be_scaled =
    adapt("p{font-size:12px;width:12px}q{ FONT:bold 1e1pt/24px x}") ===
    `p{font-size:${scaled("12px")};width:12px}q{ FONT:bold ${scaled("1e1pt")}/${scaled("24px")} x}`;
  checks.column_breaks_replace_page_breaks =
    adapt(
      "a{page-break-before:always;break-after:avoid-page;-epub-hyphens:none}",
    ) ===
    "a{-webkit-column-break-before:always;break-after:avoid-column;hyphens:none}";
  checks.unclosed_strings_end_with_their_line = ["\n", "\r", "\f"].every(
    (end) =>
      adapt(`a{--x:"oops${end};height:20vh}b{content:"ok"}`) ===
      `a{--x:"oops${end};height:100px}b{content:"ok"}`,
  );
  checks.comments_do_not_hide_declarations =
    adapt("a{/**/height/**/:/* 9vh */100vh;font-size:/*x*/9px}/* end") ===
    `a{/**/height/**/:/* 9vh */500px;font-size:/*x*/${scaled("9px")}}/* end`;
  checks.only_declarations_are_rewritten = [
    '[data-x="page-break-before:always;font:1px"]{color:red}',
    ".w-50vw,.x5vh,.font:hover,.page-break-after:hover{color:red}",
    "@media (min-width:9px){font:not(.a 1px){color:red}}",
    'a{content:"font-size:16px;5vh \\" 5vh";background:url(a;font:1px.png)}',
    "a{color:red/* it's; font-size:16px; height:5vh */}",
    "@font-face{font-family:x;src:url(data:font/woff;base64,AA5vh)}",
  ].every((css) => adapt(css) === css);
  checks.inline_styles_do_not_insist =
    sanitize(
      page(
        '<p style="color:#000 !important;height:10vh! /* so */ IMPORTANT">a</p>',
      ),
      "application/xhtml+xml",
    ).match(/style="([^"]*)"/)[1] ===
    `color:#000 ;height:${innerHeight / 10}px`;

  const host = document.createElement("div");
  host.style.cssText =
    "position:fixed;left:-1000px;top:0;width:800px;height:600px";
  document.body.append(host);
  const show = async (contents, settings, inspect) => {
    const shown = await open(contents);
    const view = new Continuous(
      shown,
      {
        css: readingStyles({
          mode: "scroll",
          font: "serif",
          font_size: 24,
          line_height: 1.5,
          palette: "light",
          ...settings,
        }),
        width: 740,
      },
      () => {},
    );
    host.append(view.element);
    try {
      await view.goTo({ index: 0, anchor: () => 0 });
      await wait(150);
      return await inspect(view, view.contents()[0].doc);
    } finally {
      view.destroy();
      shown.destroy();
    }
  };
  const height = (doc) => doc.defaultView.frameElement.offsetHeight;
  const styled = (css, body, inline = false) =>
    files({
      items: '<item id="s" href="s.css" media-type="text/css"/>',
      chapters: [
        [
          "a.xhtml",
          "a.xhtml",
          page(
            body,
            inline
              ? `<style>${css}</style>`
              : '<link rel="stylesheet" type="text/css" href="s.css"/>',
          ),
        ],
      ],
      extra: { "s.css": css },
    });
  const css = `html{max-width:300px;margin:9px;padding:40px 0} body{font-family:monospace;font-size:10px;max-width:50px;height:100%}
    .a{font-variant:small-caps;color:#000!important;background:#fff!important;font-size:8px;font-family:monospace!important}
    .a p{line-height:1!important} html{font-size:32px} text{font-size:8px}`;
  const body = `<div class="a"><p>Some <i>words</i> to read. <a href="#x">A link</a></p></div><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><text>Label</text></svg>`;
  for (const [name, inline] of [
    ["linked", false],
    ["inline", true],
  ])
    checks[`${name}_viewport_height_does_not_grow`] = await show(
      styled(".t{height:100vh;margin:20px 0}", '<p class="t">T</p>', inline),
      {},
      async (_, doc) => {
        const before = height(doc);
        await wait(400);
        return before >= innerHeight && height(doc) === before;
      },
    );
  const look = (doc, selector) =>
    doc.defaultView.getComputedStyle(doc.querySelector(selector));
  await show(styled(css, body), {}, (_, doc) => {
    checks.publisher_stylesheet_applies =
      look(doc, ".a").fontVariantCaps === "small-caps";
    checks.reader_chooses_family_and_size =
      look(doc, "p").fontFamily.includes("Charter") &&
      look(doc, "body").fontSize === "24px" &&
      look(doc, "p").fontSize === "12px" &&
      look(doc, "p").lineHeight === "18px";
    checks.artwork_keeps_its_type_size = look(doc, "text").fontSize === "8px";
    checks.publisher_cannot_narrow_the_page =
      doc.body.getBoundingClientRect().width > 700;
    checks.chapter_is_shown_to_its_last_line =
      doc.body.getBoundingClientRect().bottom <= height(doc);
  });
  await show(styled(css, body), { font: "publisher" }, (_, doc) => {
    checks.publisher_style_keeps_family_and_size =
      look(doc, "p").fontFamily === "monospace" &&
      look(doc, "p").fontSize === "8px" &&
      look(doc, "p").lineHeight === "8px";
  });
  // Whatever the publisher combines, its text stays readable.
  const designs = {
    inverse: "body{background:#000}.i{color:#fff}",
    pair: "html{background:#000;color:#fff}body{color:#fff}",
    layered:
      "@layer book{p{color:#202520!important;background:#fffefa!important;font-family:monospace!important}}",
  };
  const illegible = [];
  const light = (color) =>
    color
      .match(/\d+/g)
      .slice(0, 3)
      .map(Number)
      .reduce((a, b) => a + b) /
      3 >
    127;
  const paperOf = (doc, element) => {
    for (; element; element = element.parentElement) {
      const { backgroundColor } = doc.defaultView.getComputedStyle(element);
      if (backgroundColor !== "rgba(0, 0, 0, 0)") return backgroundColor;
    }
  };
  for (const [name, css] of Object.entries(designs))
    for (const font of ["serif", "publisher"])
      for (const palette of ["light", "warm", "dark"])
        await show(
          styled(css, '<p class="i">x</p>'),
          { font, palette },
          (_, doc) => {
            const text = doc.querySelector("p");
            if (light(look(doc, "p").color) === light(paperOf(doc, text)))
              illegible.push(`${name} ${font} ${palette}`);
            if (font === "serif" && palette === "warm")
              checks[`reader_prevails_over_${name}_design`] =
                look(doc, "p").fontFamily.includes("Charter") &&
                paperOf(doc, text) === "rgb(245, 239, 223)";
          },
        );
  checks.text_is_legible_everywhere = illegible.join() === "";
  await show(
    styled(
      "h1{font-size:50px;color:#123456;line-height:2}p{text-indent:9px;margin:0}",
      "<h1>H</h1><p>x</p>",
    ),
    { font: "publisher" },
    (_, doc) => {
      checks.publisher_rules_outrank_defaults =
        look(doc, "h1").fontSize === "50px" &&
        look(doc, "h1").color === "rgb(18, 52, 86)" &&
        look(doc, "h1").lineHeight === "100px" &&
        look(doc, "p").marginBottom === "0px";
    },
  );
  await show(styled(css, body), { palette: "dark" }, (_, doc) => {
    checks.publisher_colors_stay_legible_on_dark_paper =
      look(doc, "p").color === look(doc, "body").color &&
      look(doc, ".a").backgroundColor === "rgba(0, 0, 0, 0)" &&
      look(doc, "a").color !== look(doc, "p").color;
  });
  await show(
    styled(
      "html,body{height:100%} p{height:900px;margin:0} body.s p{height:100px}",
      "<p>x</p>",
    ),
    {},
    async (_, doc) => {
      doc.body.className = "s";
      await wait(150);
      checks.chapter_shrinks_with_its_content = height(doc) < 200;
    },
  );
  await show(damaged, {}, async (view) => {
    const seen = view
      .contents()
      .map(({ doc }) => textRoot(doc).textContent.slice(0, 12));
    checks.scroll_continues_past_an_unreadable_chapter =
      seen[1]?.startsWith("This chapter") && seen[2]?.startsWith("chapter 2");
  });
  host.remove();
  // Picture pages have a height to return to, though no words.
  const picture = new DOMParser().parseFromString(
    page('<div><img src="a.png"/></div>'),
    "application/xhtml+xml",
  );
  const point = resolveLocator(book, locatorFor(book, 0, null, 0.6));
  checks.picture_page_keeps_its_height =
    point.anchor(picture) === 0.6 && point.recovery === "fraction";
  globalThis.readeroPublicationChecks = checks;
})().catch((error) => {
  globalThis.readeroPublicationChecks = {
    error: `${error} ${error?.stack ?? ""}`,
  };
});
void 0;

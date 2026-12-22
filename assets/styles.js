// How a publication's own styles and the reader's appearance combine.
//
// The publisher keeps the design of the page. The reader decides what the
// appearance controls promise: the palette, the width of the text and, unless
// Publisher style is chosen, its family, size and spacing.

const palettes = {
  light: {
    paper: "#fffefa",
    ink: "#292b29",
    border: "#eaece5",
    accent: "#40684b",
  },
  warm: {
    paper: "#f5efdf",
    ink: "#3d372d",
    border: "#e5ddcc",
    accent: "#536944",
  },
  dark: {
    paper: "#202520",
    ink: "#e2e6dc",
    border: "#343d33",
    accent: "#acc6a4",
  },
};
const families = {
  serif: 'Charter,"Noto Serif",Georgia,serif',
  sans: "system-ui,sans-serif",
};

/** Text no rewriting may touch: comments, strings and addresses. While the rest
 * is rewritten, each is represented by a mark that CSS itself cannot contain. */
const literals =
  /\/\*[^]*?(?:\*\/|$)|"(?:\\[^]|[^"\\\n\r\f])*"|'(?:\\[^]|[^'\\\n\r\f])*'|url\((?:\\[^]|[^)\\])*\)/gi;
const mark = "\uFFFE\\d+\uFFFF";
/** A property and its value, as opposed to a selector such as `a:hover {`. The
 * first test spares looking back from every character of a long gap. */
const declarations = new RegExp(
  `(?<![-\\w])(?=[-\\w])(?<=(?:^|[{;])(?:\\s|${mark})*)([-\\w]+)((?:\\s|${mark})*:)([^;{}]*)(?=[;}]|$)`,
  "g",
);
const measure = (units) =>
  new RegExp(
    `(?<![-\\w.#])([-+]?(?:\\d+\\.?\\d*|\\.\\d+)(?:e[-+]?\\d+)?)(${units})\\b`,
    "gi",
  );
const absolute = measure("px|pt");
const viewportRelative = measure("[dsl]?v(?:w|h|min|max)");
const importance = new RegExp(`!(?:\\s|${mark})*important`, "gi");

/** Rewrites publisher CSS that cannot work inside a chapter frame.
 *
 * A frame is as tall as its content, so a height taken from the viewport would
 * grow with it without end: viewport units become the pixels they stand for.
 * Absolute type sizes are given a scale, or the reader could not change them;
 * without one they remain what the publisher asked for.
 *
 * A style attribute outranks every style sheet, so an `inline` declaration may
 * not insist: nothing could prevail over it. */
export function adaptStyles(css, { inline = false, viewport = window } = {}) {
  const { innerWidth: width, innerHeight: height } = viewport;
  const extent = {
    w: width,
    h: height,
    min: Math.min(width, height),
    max: Math.max(width, height),
  };
  const adapt = (_, property, colon, value) => {
    const name = property.toLowerCase();
    if (name === "font" || name === "font-size")
      value = value.replace(absolute, "calc($& * var(--reader-text-scale,1))");
    value = value.replace(viewportRelative, (_, amount, unit) => {
      const side = unit.toLowerCase().replace(/^[dsl]?v/, "");
      return `${(amount * extent[side]) / 100}px`;
    });
    if (inline) value = value.replace(importance, "");
    // Pages are columns, which WebKit breaks only by these names.
    const breaking = /^(page-)?break-(after|before|inside)$/.exec(name);
    if (breaking?.[1]) property = `-webkit-column-break-${breaking[2]}`;
    else if (breaking) value = value.replace(/\bpage\b/i, "column");
    return property.replace(/^-epub-/i, "") + colon + value;
  };
  const kept = [];
  return css
    .replace(literals, (text) => `\uFFFE${kept.push(text) - 1}\uFFFF`)
    .replace(declarations, adapt)
    .replace(/\uFFFE(\d+)\uFFFF/g, (_, index) => kept[index]);
}

/** The reader's appearance, to be placed before the publisher's styles.
 *
 * Everything is in one cascade layer, which has to be the first. Its ordinary
 * declarations then yield to whatever the publisher says: they are defaults.
 * Its important ones prevail over whatever the publisher says, however specific
 * or important: they are what the appearance controls promise. */
export function readingStyles(settings) {
  const { paper, ink, border, accent } =
    palettes[settings.palette] ?? palettes.light;
  const dark = settings.palette === "dark";
  const publisher = settings.font === "publisher";
  const rules = [
    `html { background:${paper}; color:${ink}; color-scheme:${dark ? "dark" : "light"} !important; }
    body { overflow-wrap:break-word; padding:0 !important; }
    h1,h2,h3,h4,h5,h6 { line-height:1.25; text-wrap:pretty; break-after:avoid; }
    h1 { font-size:1.85em; } h2 { font-size:1.4em; } h3 { font-size:1.15em; }
    a { color:${accent}; text-underline-offset:.18em; }
    img,svg { height:auto; max-width:100% !important; object-fit:contain; }
    svg { --reader-text-scale:1 !important; }
    img { cursor:zoom-in; } figure { max-width:100%; margin-inline:0; }
    pre { padding:16px; border:1px solid ${border}; border-radius:6px; background:${paper}; color:${ink}; font:.78em/1.55 "DejaVu Sans Mono",monospace !important; white-space:pre !important; }
    pre code { white-space:inherit !important; } code { font-family:"DejaVu Sans Mono",monospace; font-size:.85em; }
    table { border-collapse:collapse; font-size:.9em; }
    th,td { border:1px solid ${border}; padding:8px 12px; } blockquote { border-inline-start:3px solid ${border}; padding-inline-start:20px; margin-inline:0; }
    ::selection { background:${accent}44; } :focus-visible { outline:2px solid ${accent}; outline-offset:3px; }
    * { animation:none !important; transition:none !important; }`,
    // Wide code and tables scroll by themselves, so that all of them is reached.
    `table { display:block !important; }
    pre,table { max-width:100% !important; overflow-x:auto !important; }`,
  ];
  if (!publisher)
    rules.push(`html { font-size:${settings.font_size}px !important; --reader-text-scale:${settings.font_size / 16} !important; }
    body { font-family:${families[settings.font] ?? families.serif} !important; font-size:1rem !important; line-height:${settings.line_height} !important; }
    :where(body *:not(pre,pre *,code,code *,kbd,samp,tt,math,math *,svg,svg *)) { font-family:inherit !important; }
    p,div,li,dd,dt,blockquote { line-height:${settings.line_height} !important; }
    p { margin-block:0 1em; }`);
  // Colors work in pairs. Publisher style keeps the publisher's, unless they
  // were chosen for light paper and the page is dark; otherwise the palette's
  // replace them all, so that no text is left on paper meant for other ink.
  if (!publisher || dark)
    rules.push(`html,body { background:${paper} !important; color:${ink} !important; }
    :where(body *:not(svg,svg *)) { color:inherit !important; background-color:transparent !important; background-image:none !important; border-color:${border} !important; }
    a:any-link { color:${accent} !important; }`);
  if (settings.mode === "pages")
    rules.push(
      "pre,table { max-height:75vh !important; overflow-y:auto !important; break-inside:avoid !important; }",
    );
  // One frame holds a whole chapter and grows with it: nothing in the page may
  // take its height from the frame, scroll sideways or escape the measurement.
  else
    rules.push(`html,body { box-sizing:border-box !important; width:auto !important; height:auto !important; min-width:0 !important; min-height:0 !important; max-width:none !important; max-height:none !important; margin:0 !important; padding:0 !important; border:0 !important; columns:auto !important; writing-mode:horizontal-tb !important; }
    html { overflow:hidden !important; } body { display:flow-root !important; }`);
  return `@layer reader {\n${rules.join("\n")}\n}`;
}
